import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import clsx from 'clsx'
import { renderPreviewDiagram } from './PreviewDiagram.tsx'
import { FileTypeIcon, MarkdownText, writeClipboard } from '@deepseek-ai/dsh-client-ui-primitives'
import { ApiError, type AgentEvent, type SkillPackage, type WorkspaceDocSnapshot, type WorkspaceLineEdit } from '../api.ts'
import { useAgentApi } from '../host/runtime.tsx'
import { markdownLabels } from '../dsh/markdown-labels.ts'
import { languageForPath, useCodeHighlighter } from '../dsh/ui-primitives/code-highlighting.ts'
import { t } from '../i18n.ts'
import {
  TEXT_PREVIEW_LIMIT,
  previewKind,
  previewModule,
  previewRevision,
  readPreviewText,
  studioUrl,
  type PreviewFile,
  type PreviewTheme,
} from '../filePreview.ts'
import { convertedOfficeFilename, isLegacyOfficeFile, officeLocalFileUrl } from '../officeRecentFiles.ts'
import { buildInlineCodeDiff, findSessionFileChange, type InlineDiffResult } from '../filePreviewDiff.ts'
import { usePluginPagesSnapshot } from '../host/runtime.tsx'
import { VirtualizedDiffView } from './VirtualizedDiffView.tsx'
import css from './FilePreviewPane.module.css'

const CodeFileEditor = lazy(() => import('./CodeFileEditor.tsx'))

const labels = markdownLabels(t)
const DIFF_HIGHLIGHT_LIMIT = 300 * 1024

interface DiffBaseline {
  readonly status: 'idle' | 'loading' | 'ready' | 'none'
  readonly oldText: string | null
  readonly source?: 'session' | 'git' | undefined
}

interface TextPreviewMeta {
  readonly diffStatus: DiffBaseline['status']
  readonly hasChanges: boolean
  readonly added: number
  readonly deleted: number
  readonly hunkCount: number
  readonly source?: 'session' | 'git' | undefined
  readonly editable: boolean
  readonly dirty: boolean
  readonly saveStatus: 'idle' | 'saving' | 'saved' | 'error'
  readonly saveError?: string | undefined
}

interface EditorDraft {
  readonly text: string
  readonly baseText: string
}

function normalizeLf(value: string): string {
  return value.replace(/\r\n/gu, '\n').replace(/\r/gu, '\n')
}

/**
 * Compute a single minimal O(N) line-range edit transforming `baseLf` -> `nextLf`.
 * Editing 1 line in a 2 MiB file sends only the changed line(s) to the Rust kernel.
 */
function computeLineEdits(baseLf: string, nextLf: string): WorkspaceLineEdit[] {
  if (baseLf === nextLf) return []
  const oldLines = baseLf.split('\n')
  const newLines = nextLf.split('\n')
  let prefix = 0
  const minLen = Math.min(oldLines.length, newLines.length)
  while (prefix < minLen && oldLines[prefix] === newLines[prefix]) {
    prefix += 1
  }
  let suffix = 0
  while (
    suffix < minLen - prefix
    && oldLines[oldLines.length - 1 - suffix] === newLines[newLines.length - 1 - suffix]
  ) {
    suffix += 1
  }
  return [{
    start_line: prefix,
    end_line: oldLines.length - suffix,
    lines: newLines.slice(prefix, newLines.length - suffix),
  }]
}

function computeChangedLines(diffResult: InlineDiffResult | undefined): ReadonlyMap<number, 'add' | 'mod'> | undefined {
  if (!diffResult || !diffResult.hasChanges) return undefined
  const map = new Map<number, 'add' | 'mod'>()
  const rows = diffResult.rows
  let i = 0
  while (i < rows.length) {
    const row = rows[i]!
    if (row.kind === 'context') {
      i += 1
      continue
    }
    let hasDel = false
    const addedLines: number[] = []
    while (i < rows.length && rows[i]!.kind !== 'context') {
      const current = rows[i]!
      if (current.kind === 'del') hasDel = true
      else if (current.kind === 'add' && current.newLine !== null) addedLines.push(current.newLine)
      i += 1
    }
    const kind = hasDel ? 'mod' : 'add'
    for (const lineNo of addedLines) map.set(lineNo, kind)
  }
  return map.size > 0 ? map : undefined
}

function TextPreview({
  taskId,
  file,
  theme,
  revision,
  markdown,
  markdownSourceMode,
  events,
  root,
  packages,
  diffEnabled,
  hunkCursor,
  draft,
  saveTriggerSeq,
  revertTriggerSeq,
  onDraftChange,
  onMeta,
}: {
  taskId?: string | undefined
  file: PreviewFile
  theme: PreviewTheme
  revision: string
  markdown: boolean
  markdownSourceMode: boolean
  events: readonly AgentEvent[]
  root: string
  packages: readonly SkillPackage[]
  diffEnabled: boolean
  hunkCursor: { index: number; seq: number }
  draft?: EditorDraft | undefined
  saveTriggerSeq: number
  revertTriggerSeq: number
  onDraftChange: (url: string, next: EditorDraft | undefined) => void
  onMeta: (url: string, meta: TextPreviewMeta) => void
}) {
  const api = useAgentApi()
  const [doc, setDoc] = useState<WorkspaceDocSnapshot>()
  const [error, setError] = useState('')
  const [baseline, setBaseline] = useState<DiffBaseline>({ status: 'idle', oldText: null })
  const [saveStatus, setSaveStatus] = useState<'idle' | 'saving' | 'saved' | 'error'>('idle')
  const [saveError, setSaveError] = useState('')
  const [saveConflict, setSaveConflict] = useState(false)
  const [diskUpdatePending, setDiskUpdatePending] = useState<WorkspaceDocSnapshot | null>(null)
  const [baselineBump, setBaselineBump] = useState(0)
  const savedTimerRef = useRef<number | undefined>(undefined)

  const sessionChange = useMemo(
    () => (file.attachment ? undefined : findSessionFileChange(events, file.path, root)),
    [file.attachment, events, file.path, root],
  )
  const hasGitTool = useMemo(
    () => packages.some(pkg => pkg.id === 'git' && pkg.enabled && pkg.tools.includes('read_git')),
    [packages],
  )

  const diskNormalized = doc?.text ?? (error && baseline.status === 'ready' && sessionChange?.removed ? '' : undefined)

  const editable = Boolean(
    !file.attachment
    && taskId
    && doc?.editable
    && typeof api.patchWorkspaceDoc === 'function',
  )

  const editorText = draft ? draft.text : diskNormalized
  const dirty = Boolean(editable && draft && diskNormalized !== undefined && draft.text !== draft.baseText)

  // Track latest editor text & dirty status via refs so async saves/reloads never clobber concurrent typing.
  const dirtyRef = useRef(dirty)
  dirtyRef.current = dirty
  const latestEditorTextRef = useRef(editorText)
  latestEditorTextRef.current = editorText
  const diskDocRef = useRef(doc)
  diskDocRef.current = doc

  useEffect(() => {
    const controller = new AbortController()
    const loadDoc = async (): Promise<WorkspaceDocSnapshot> => {
      if (!file.attachment && taskId && typeof api.readWorkspaceDoc === 'function') {
        return api.readWorkspaceDoc(taskId, file.path, controller.signal)
      }
      const raw = await readPreviewText(file.url, controller.signal)
      return {
        path: file.path,
        version: '',
        bytes: raw.text.length,
        line_ending: /\r\n/u.test(raw.text) ? 'crlf' : 'lf',
        truncated: raw.truncated,
        binary: false,
        editable: false,
        readonly_reason: file.attachment ? 'attachment' : null,
        text: normalizeLf(raw.text),
      }
    }
    void loadDoc().then(value => {
      if (controller.signal.aborted) return
      if (dirtyRef.current) {
        const cur = diskDocRef.current
        const changedOnDisk = cur && (
          (value.version && cur.version && value.version !== cur.version)
          || value.text !== cur.text
        )
        if (changedOnDisk) {
          setDiskUpdatePending(value)
        }
        return
      }
      setDiskUpdatePending(null)
      setSaveConflict(false)
      setDoc(value)
      setError('')
    }, reason => {
      if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : String(reason))
    })
    return () => controller.abort()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, file.attachment, file.path, file.url, revision, taskId])

  // Fetch diff baseline: prefer session workspace/changes snapshot, then fall back to Git HEAD.
  useEffect(() => {
    if (file.attachment) {
      setBaseline({ status: 'none', oldText: null })
      return
    }
    let cancelled = false
    setBaseline({ status: 'loading', oldText: null })

    const loadBaseline = async () => {
      if (sessionChange && taskId && typeof api.changeDiff === 'function') {
        try {
          const diff = await api.changeDiff(taskId, sessionChange.earliestTurn, 0, sessionChange.entryPath)
          if (cancelled) return
          if (!diff.binary && !diff.unavailable) {
            setBaseline({ status: 'ready', oldText: diff.oldText, source: 'session' })
            return
          }
        } catch {
          // Fall through to Git HEAD fallback if snapshot lookup fails.
        }
      }

      if (hasGitTool && root && typeof api.skillTool === 'function') {
        try {
          const gitFile = await api.skillTool<{ content?: string | null; binary?: boolean; too_large?: boolean }>(
            'git',
            'read_git',
            { workspace_root: root, view: 'file', path: file.path, commit: 'HEAD' },
          )
          if (cancelled) return
          if (!gitFile.binary && !gitFile.too_large && typeof gitFile.content === 'string') {
            setBaseline({ status: 'ready', oldText: gitFile.content, source: 'git' })
            return
          }
        } catch {
          // Not a git repo or file untracked at HEAD.
        }
      }

      if (!cancelled) setBaseline({ status: 'none', oldText: null })
    }

    void loadBaseline()
    return () => { cancelled = true }
  }, [api, baselineBump, file.attachment, file.path, hasGitTool, revision, root, sessionChange, taskId])

  // Debounce diff recomputation while typing so editing large files stays instant.
  const [debouncedDiffText, setDebouncedDiffText] = useState<string | undefined>(editorText)
  useEffect(() => {
    if (editorText === undefined) {
      setDebouncedDiffText(undefined)
      return
    }
    if (!dirty) {
      setDebouncedDiffText(editorText)
      return
    }
    const timer = window.setTimeout(() => setDebouncedDiffText(editorText), 320)
    return () => window.clearTimeout(timer)
  }, [dirty, editorText])

  const diffResult = useMemo<InlineDiffResult | undefined>(() => {
    if (debouncedDiffText === undefined || baseline.status !== 'ready') return undefined
    return buildInlineCodeDiff(baseline.oldText, debouncedDiffText)
  }, [baseline.oldText, baseline.status, debouncedDiffText])

  const showingDiff = diffEnabled && Boolean(diffResult?.hasChanges)
  const changedLines = useMemo(() => computeChangedLines(diffResult), [diffResult])

  const handleSave = useCallback(async (force = false) => {
    if (!editable || !taskId || !doc || editorText === undefined || typeof api.patchWorkspaceDoc !== 'function') return
    if (!dirty && saveStatus !== 'error' && !force) return
    setSaveStatus('saving')
    setSaveError('')
    setSaveConflict(false)
    const submittedText = editorText
    const edits = force ? undefined : computeLineEdits(doc.text, submittedText)
    try {
      const saved = await api.patchWorkspaceDoc(taskId, {
        path: file.path,
        base_version: doc.version || undefined,
        ...(force ? { content: submittedText, force: true } : { edits }),
      })
      const nextDoc: WorkspaceDocSnapshot = {
        ...doc,
        version: saved.version,
        bytes: saved.bytes,
        line_ending: saved.line_ending,
        text: submittedText,
      }
      setDoc(nextDoc)
      setDiskUpdatePending(null)
      setSaveConflict(false)
      // Preserve any keystrokes typed while the save request was in flight!
      const liveText = latestEditorTextRef.current
      if (liveText !== undefined && liveText !== submittedText) {
        onDraftChange(file.url, { text: liveText, baseText: submittedText })
      } else {
        onDraftChange(file.url, undefined)
      }
      setSaveStatus('saved')
      setBaselineBump(n => n + 1)
      if (savedTimerRef.current) window.clearTimeout(savedTimerRef.current)
      savedTimerRef.current = window.setTimeout(() => setSaveStatus('idle'), 2200)
    } catch (err) {
      setSaveStatus('error')
      if (err instanceof ApiError && err.status === 409) {
        setSaveConflict(true)
        setSaveError('磁盘文件在你打开后已被外部修改（版本冲突），请重新加载或确认强制覆盖。')
      } else {
        setSaveError(err instanceof Error ? err.message : String(err))
      }
    }
  }, [api, dirty, doc, editable, editorText, file.path, file.url, onDraftChange, saveStatus, taskId])

  useEffect(() => () => {
    if (savedTimerRef.current) window.clearTimeout(savedTimerRef.current)
  }, [])

  // Handle Save / Revert triggers from parent toolbar.
  const lastSaveSeqRef = useRef(saveTriggerSeq)
  useEffect(() => {
    if (saveTriggerSeq !== lastSaveSeqRef.current) {
      lastSaveSeqRef.current = saveTriggerSeq
      void handleSave(false)
    }
  }, [handleSave, saveTriggerSeq])

  const lastRevertSeqRef = useRef(revertTriggerSeq)
  useEffect(() => {
    if (revertTriggerSeq !== lastRevertSeqRef.current) {
      lastRevertSeqRef.current = revertTriggerSeq
      onDraftChange(file.url, undefined)
      setSaveStatus('idle')
      setSaveError('')
      setSaveConflict(false)
      if (diskUpdatePending) {
        setDoc(diskUpdatePending)
        setDiskUpdatePending(null)
      }
    }
  }, [diskUpdatePending, file.url, onDraftChange, revertTriggerSeq])

  const handleEditorChange = useCallback((nextText: string) => {
    if (!editable || diskNormalized === undefined) return
    if (saveStatus === 'saved' || saveStatus === 'error') {
      setSaveStatus('idle')
      setSaveError('')
      setSaveConflict(false)
    }
    if (nextText === diskNormalized) {
      onDraftChange(file.url, undefined)
      return
    }
    onDraftChange(file.url, { text: nextText, baseText: diskNormalized })
  }, [diskNormalized, editable, file.url, onDraftChange, saveStatus])

  useEffect(() => {
    onMeta(file.url, {
      diffStatus: baseline.status,
      hasChanges: Boolean(diffResult?.hasChanges),
      added: diffResult?.added ?? 0,
      deleted: diffResult?.deleted ?? 0,
      hunkCount: diffResult?.hunkIndices.length ?? 0,
      source: baseline.source,
      editable,
      dirty,
      saveStatus,
      saveError: saveError || undefined,
    })
  }, [baseline.source, baseline.status, diffResult, dirty, editable, file.url, onMeta, saveError, saveStatus])

  // Only invoke Shiki when the virtualized Diff view is actually displayed.
  // Normal/edit code view uses CodeMirror 6's incremental Lezer syntax highlighter.
  const highlight = useCodeHighlighter(showingDiff ? languageForPath(file.name) : undefined)
  const newHighlighted = useMemo(() => {
    if (!showingDiff || !debouncedDiffText || debouncedDiffText.length > DIFF_HIGHLIGHT_LIMIT) return undefined
    return highlight(debouncedDiffText)
  }, [debouncedDiffText, highlight, showingDiff])

  const oldHighlighted = useMemo(() => {
    if (!showingDiff || !baseline.oldText || baseline.oldText.length > DIFF_HIGHLIGHT_LIMIT) return undefined
    return highlight(normalizeLf(baseline.oldText))
  }, [baseline.oldText, highlight, showingDiff])

  if (error && editorText === undefined) return <p className={css.notice} role="alert">无法读取文件 · {error}</p>
  if (editorText === undefined) return <p className={css.notice} role="status">正在读取…</p>

  const limitMiB = Math.round(TEXT_PREVIEW_LIMIT / (1024 * 1024))
  const truncatedNotice = doc?.binary
    ? '该文件为二进制或非 UTF-8 内容，当前仅只读展示'
    : doc?.truncated
      ? `文件超过 ${limitMiB} MiB，当前仅只读显示前 ${limitMiB} MiB`
      : undefined

  if (showingDiff && diffResult) {
    return (
      <VirtualizedDiffView
        diffResult={diffResult}
        highlightLine={file.line}
        hunkCursor={hunkCursor}
        autoScrollKey={`${file.url}:${revision}:diff`}
        newHighlighted={newHighlighted}
        oldHighlighted={oldHighlighted}
        truncatedNotice={truncatedNotice}
      />
    )
  }

  if (markdown && !markdownSourceMode) {
    return (
      <div className={css.scroller}>
        {truncatedNotice && <p className={css.notice}>{truncatedNotice}</p>}
        <div className={css.markdown}>
          <MarkdownText text={editorText} labels={labels} renderDiagram={renderPreviewDiagram} />
        </div>
      </div>
    )
  }

  return (
    <div className={css.editorWrap}>
      {truncatedNotice && <p className={css.noticeBanner}>{truncatedNotice}</p>}
      {diskUpdatePending && (
        <div className={css.conflictBanner} role="status">
          <span>磁盘文件已更新，当前保留你的未保存修改</span>
          <div className={css.bannerActions}>
            <button
              type="button"
              onClick={() => {
                setDoc(diskUpdatePending)
                setDiskUpdatePending(null)
                setSaveConflict(false)
                onDraftChange(file.url, undefined)
                setSaveStatus('idle')
                setSaveError('')
              }}
            >
              重新加载
            </button>
            <button type="button" onClick={() => setDiskUpdatePending(null)}>忽略</button>
          </div>
        </div>
      )}
      {saveStatus === 'error' && saveError && (
        <div className={css.errorBanner} role="alert">
          <span>保存失败：{saveError}</span>
          <div className={css.bannerActions}>
            {saveConflict && taskId && (
              <>
                <button
                  type="button"
                  onClick={() => {
                    void api.readWorkspaceDoc(taskId, file.path).then(latest => {
                      setDoc(latest)
                      setDiskUpdatePending(null)
                      setSaveConflict(false)
                      setSaveStatus('idle')
                      setSaveError('')
                      onDraftChange(file.url, undefined)
                    }, () => {})
                  }}
                >
                  重新加载磁盘版本
                </button>
                <button type="button" onClick={() => { void handleSave(true) }}>强制覆盖保存</button>
              </>
            )}
            <button type="button" onClick={() => { setSaveStatus('idle'); setSaveError(''); setSaveConflict(false) }}>关闭</button>
          </div>
        </div>
      )}
      <Suspense fallback={<p className={css.notice} role="status">正在加载代码编辑器…</p>}>
        <CodeFileEditor
          key={file.url}
          value={editorText}
          filename={file.name}
          theme={theme}
          readOnly={!editable}
          highlightLine={file.line}
          changedLines={changedLines}
          dirty={dirty}
          saveStatus={saveStatus}
          onChange={handleEditorChange}
          onSave={() => void handleSave()}
        />
      </Suspense>
    </div>
  )
}

function convertedStudioTarget(file: PreviewFile): { url: string; name: string } {
  if (!isLegacyOfficeFile(file.name)) return { url: file.url, name: file.name }
  const convertedUrl = file.diskPath
    ? officeLocalFileUrl(file.diskPath, true)
    : `${file.url}${file.url.includes('?') ? '&' : '?'}convert=1`
  return { url: convertedUrl, name: convertedOfficeFilename(file.name) }
}

function OfficeFrame({ file, owner, page, theme, revision }: {
  file: PreviewFile; owner: string; page: string; theme: PreviewTheme; revision: string
}) {
  const frame = useRef<HTMLIFrameElement>(null)
  const target = useMemo(() => convertedStudioTarget(file), [file])
  const [src] = useState(() => studioUrl(owner, page, 'preview', target.url, target.name, theme))
  const loadedRevision = useRef(revision)
  const [ready, setReady] = useState(false)
  const [error, setError] = useState('')
  const [unsupported, setUnsupported] = useState(false)
  useEffect(() => {
    if (ready) return
    const timer = window.setTimeout(() => setUnsupported(true), isLegacyOfficeFile(file.name) ? 60_000 : 15_000)
    return () => window.clearTimeout(timer)
  }, [ready, file.name])
  useEffect(() => {
    const receive = (event: MessageEvent) => {
      if (event.origin !== location.origin || event.source !== frame.current?.contentWindow) return
      if (event.data?.type === 'quickagent:preview-ready') { setReady(true); setError('') }
      if (event.data?.type === 'quickagent:preview-error' && typeof event.data.message === 'string') { setReady(true); setError(event.data.message) }
    }
    window.addEventListener('message', receive)
    return () => window.removeEventListener('message', receive)
  }, [])
  useEffect(() => {
    if (ready) frame.current?.contentWindow?.postMessage({ type: 'quickagent:theme', theme }, location.origin)
  }, [ready, theme])
  useEffect(() => {
    if (!ready || revision === loadedRevision.current) return
    loadedRevision.current = revision
    frame.current?.contentWindow?.postMessage({ type: 'quickagent:reload-file', file: target.url, name: target.name }, location.origin)
  }, [ready, revision, target.url, target.name])
  return <>
    {error ? <p className={css.notice} role="alert">{error}</p> : !ready && <p className={css.notice} role="status">{unsupported ? '此版本的办公插件未响应只读预览' : '正在加载文档预览…'}</p>}
    <iframe ref={frame} className={css.frame} title={file.name} src={src} sandbox="allow-scripts allow-same-origin"
      aria-hidden={!ready || !!error} tabIndex={!ready || error ? -1 : undefined} style={!ready || error ? { position: 'absolute', width: 1, height: 1, visibility: 'hidden' } : undefined} />
  </>
}

function ImagePreview({ file, revision }: { file: PreviewFile; revision: string }) {
  const [zoom, setZoom] = useState(100)
  const [failed, setFailed] = useState(false)
  const src = file.url + (file.url.includes('?') ? '&' : '?') + 'v=' + revision
  return <div className={css.scroller}>
    <div className={css.zoom} aria-label="图片缩放">
      <button type="button" aria-label="缩小" disabled={zoom <= 25} onClick={() => setZoom(z => z - 25)}>−</button>
      <button type="button" aria-label="重置缩放" onClick={() => setZoom(100)}>{zoom}%</button>
      <button type="button" aria-label="放大" disabled={zoom >= 400} onClick={() => setZoom(z => z + 25)}>+</button>
    </div>
    {failed ? <p className={css.notice} role="alert">无法读取图片</p>
      : <div className={css.image}><img src={src} alt={file.name} style={{ width: zoom + '%' }} onError={() => setFailed(true)} /></div>}
  </div>
}

export function FilePreviewPane({ taskId, files, active, hidden, theme, events, root, onSelect, onClose, onEdit }: {
  taskId?: string | undefined
  files: readonly PreviewFile[]; active: string | undefined; hidden: boolean; theme: PreviewTheme
  events: readonly AgentEvent[]; root: string
  onSelect: (url: string) => void; onClose: (url: string) => void; onEdit: (slot: string, file: PreviewFile) => void
}) {
  const { packages } = usePluginPagesSnapshot()
  const [refresh, setRefresh] = useState<Record<string, number>>({})
  const [copied, setCopied] = useState('')
  // Open directly in the syntax-highlighted editable code editor; toggle Diff when inspecting line-by-line changes.
  const [diffEnabled, setDiffEnabled] = useState(false)
  const [markdownSourceByUrl, setMarkdownSourceByUrl] = useState<Record<string, boolean>>({})
  const [metaByUrl, setMetaByUrl] = useState<Record<string, TextPreviewMeta>>({})
  const [draftByUrl, setDraftByUrl] = useState<Record<string, EditorDraft>>({})
  const [saveSeqByUrl, setSaveSeqByUrl] = useState<Record<string, number>>({})
  const [revertSeqByUrl, setRevertSeqByUrl] = useState<Record<string, number>>({})
  const [hunkCursorByUrl, setHunkCursorByUrl] = useState<Record<string, { index: number; seq: number }>>({})

  const handleMeta = useCallback((url: string, next: TextPreviewMeta) => {
    setMetaByUrl(prev => {
      const cur = prev[url]
      if (cur
        && cur.diffStatus === next.diffStatus
        && cur.hasChanges === next.hasChanges
        && cur.added === next.added
        && cur.deleted === next.deleted
        && cur.hunkCount === next.hunkCount
        && cur.source === next.source
        && cur.editable === next.editable
        && cur.dirty === next.dirty
        && cur.saveStatus === next.saveStatus
        && cur.saveError === next.saveError) return prev
      return { ...prev, [url]: next }
    })
  }, [])

  const handleDraftChange = useCallback((url: string, next: EditorDraft | undefined) => {
    setDraftByUrl(prev => {
      if (next === undefined) {
        if (!(url in prev)) return prev
        const copy = { ...prev }
        delete copy[url]
        return copy
      }
      return { ...prev, [url]: next }
    })
  }, [])

  const handleClose = useCallback((url: string) => {
    handleDraftChange(url, undefined)
    onClose(url)
  }, [handleDraftChange, onClose])

  const jumpHunk = (url: string, hunkCount: number, delta: number) => {
    if (hunkCount <= 0) return
    setHunkCursorByUrl(state => {
      const current = state[url]
      const nextIndex = current
        ? (current.index + delta + hunkCount) % hunkCount
        : (delta < 0 ? hunkCount - 1 : 0)
      return { ...state, [url]: { index: nextIndex, seq: (current?.seq ?? 0) + 1 } }
    })
  }

  return <div className={css.root} hidden={hidden}>
    {!files.length && <p className={css.notice}>没有打开的文件</p>}
    {files.length > 0 && <div className={css.tabs} role="tablist" aria-label="打开的文件">
      {files.map(file => {
        const isDirty = Boolean(draftByUrl[file.url])
        return (
          <div key={file.url} className={css.tab} data-active={file.url === active || undefined}>
            <button type="button" role="tab" aria-selected={file.url === active} title={file.path} onClick={() => onSelect(file.url)}>
              <FileTypeIcon path={file.name} size={15} />
              <span>{file.name}</span>
              {isDirty && <span className={css.dirtyDot} title="有未保存的修改" aria-label="未保存" />}
            </button>
            <button type="button" title="关闭标签" aria-label={'关闭 ' + file.name} onClick={() => handleClose(file.url)}>×</button>
          </div>
        )
      })}
    </div>}
    {files.map(file => {
      const selected = file.url === active
      const kind = previewKind(file.name)
      const module = previewModule(file.name, packages)
      const revision = previewRevision(file, events, root) + '-' + (refresh[file.url] ?? 0)
      const isTextLike = kind === 'markdown' || kind === 'code'
      const meta = metaByUrl[file.url]
      const draft = draftByUrl[file.url]
      const isDirty = Boolean(draft)
      const markdownSource = Boolean(markdownSourceByUrl[file.url])
      const hunkCursor = hunkCursorByUrl[file.url] ?? { index: 0, seq: 0 }
      if (!selected && !(kind === 'plugin' && module)) return null
      return <section key={file.url} role="tabpanel" aria-label={file.name} className={css.viewer} hidden={!selected}>
        <div className={css.toolbar}>
          <span className={css.toolbarPath} title={file.path}>
            {file.path}{file.line ? ':' + file.line : ''}
          </span>
          <div className={css.actions}>
            {isTextLike && meta?.editable && (isDirty || meta.saveStatus === 'saving') && (
              <div className={css.editControls}>
                <button
                  type="button"
                  className={css.revertBtn}
                  disabled={meta.saveStatus === 'saving'}
                  title="放弃未保存的修改"
                  onClick={() => setRevertSeqByUrl(prev => ({ ...prev, [file.url]: (prev[file.url] ?? 0) + 1 }))}
                >
                  还原
                </button>
                <button
                  type="button"
                  className={css.saveBtn}
                  disabled={meta.saveStatus === 'saving'}
                  title="保存修改到磁盘 (Ctrl+S)"
                  onClick={() => setSaveSeqByUrl(prev => ({ ...prev, [file.url]: (prev[file.url] ?? 0) + 1 }))}
                >
                  {meta.saveStatus === 'saving' ? '保存中…' : '保存'}
                </button>
              </div>
            )}
            {kind === 'markdown' && !file.attachment && (
              <button
                type="button"
                className={clsx(css.modeBtn, markdownSource && css.modeBtnActive)}
                title={markdownSource ? '切换为 Markdown 渲染预览' : '切换为源码编辑'}
                onClick={() => setMarkdownSourceByUrl(prev => ({ ...prev, [file.url]: !prev[file.url] }))}
              >
                {markdownSource ? '预览' : '源码'}
              </button>
            )}
            {isTextLike && !file.attachment && (
              <div className={css.diffControls}>
                {meta?.hasChanges && (
                  <button
                    type="button"
                    className={css.diffStatsBtn}
                    title={meta.source === 'git' ? '点击切换 Git HEAD 变更对比' : '点击切换本会话变更对比'}
                    onClick={() => setDiffEnabled(v => !v)}
                  >
                    <span className={css.statAdd}>+{meta.added}</span>
                    <span className={css.statDel}>-{meta.deleted}</span>
                  </button>
                )}
                {diffEnabled && meta && meta.hunkCount > 1 && (
                  <span className={css.hunkNav}>
                    <button type="button" aria-label="上一处变更" title="上一处变更" onClick={() => jumpHunk(file.url, meta.hunkCount, -1)}>↑</button>
                    <button type="button" aria-label="下一处变更" title="下一处变更" onClick={() => jumpHunk(file.url, meta.hunkCount, 1)}>↓</button>
                  </span>
                )}
                <button
                  type="button"
                  role="switch"
                  aria-checked={diffEnabled}
                  className={clsx(css.diffSwitch, diffEnabled && css.diffSwitchOn)}
                  title={diffEnabled
                    ? (meta?.hasChanges ? '当前显示 Diff，点击切回代码编辑器' : '已开启 Diff（当前文件暂无变更），点击切回代码编辑器')
                    : '点击查看 Diff 变更对比'}
                  onClick={() => setDiffEnabled(v => !v)}
                >
                  <span className={css.switchTrack} aria-hidden="true"><span className={css.switchThumb} /></span>
                  <span>Diff</span>
                  {diffEnabled && meta && meta.diffStatus !== 'loading' && !meta.hasChanges && (
                    <span className={css.diffNoneTag}>无变更</span>
                  )}
                </button>
              </div>
            )}
            <button type="button" aria-label="刷新文件" title="刷新文件" onClick={() => setRefresh(state => ({ ...state, [file.url]: (state[file.url] ?? 0) + 1 }))}>↻</button>
            <button type="button" aria-label="复制路径" title="复制路径" onClick={() => void writeClipboard(file.path).then(ok => setCopied(ok ? file.url : ''))}>{copied === file.url ? '✓' : '⧉'}</button>
            <a download={file.name} href={file.url} aria-label="下载文件" title="下载文件">↓</a>
            {module && (
              <button
                type="button"
                title={isLegacyOfficeFile(file.name) ? '无损转换为新版格式并在办公创作台编辑' : '在办公创作台编辑'}
                onClick={() => {
                  const converted = convertedStudioTarget(file)
                  onEdit(module.slotId, { ...file, url: converted.url, name: converted.name })
                }}
              >
                工作台
              </button>
            )}
          </div>
        </div>
        {kind === 'image' ? <ImagePreview key={revision} file={file} revision={revision} />
          : isTextLike ? (
            <TextPreview
              taskId={taskId}
              file={file}
              theme={theme}
              revision={revision}
              markdown={kind === 'markdown'}
              markdownSourceMode={markdownSource}
              events={events}
              root={root}
              packages={packages}
              diffEnabled={diffEnabled}
              hunkCursor={hunkCursor}
              draft={draft}
              saveTriggerSeq={saveSeqByUrl[file.url] ?? 0}
              revertTriggerSeq={revertSeqByUrl[file.url] ?? 0}
              onDraftChange={handleDraftChange}
              onMeta={handleMeta}
            />
          )
          : kind === 'plugin' && module ? <OfficeFrame key={module.owner + ':' + module.page} file={file} owner={module.owner} page={module.page} theme={theme} revision={revision} />
          : <div className={css.notice}><FileTypeIcon path={file.name} size={28} /><p>{file.name}</p><p>{kind === 'plugin' ? '对应办公插件未启用' : '此文件类型不支持预览'}</p></div>}
      </section>
    })}
  </div>
}
