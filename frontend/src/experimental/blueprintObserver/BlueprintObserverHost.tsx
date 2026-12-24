/**
 * Thin UI shell for the Kernel-driven Blueprint Observer sidecar.
 *
 * Thick-kernel / thin-UI architecture:
 * - All durable state (enabled, auto_inspect, auto_apply_blueprint, model,
 *   watched_task_id <-> observer_task_id link, dedup seq, suggestions, dismissed IDs)
 *   lives in the Rust backend SQLite DB (`observer_daemon.rs`).
 * - Main-task turn completion -> Observer wake-up -> pure-JS `blueprint-js` parsing ->
 *   SWC validation & `.quickagent/blueprint/` persistence all run inside the Rust kernel,
 *   even when this UI is closed, switched away, or replaced by another desktop shell.
 * - This component ONLY renders the drawer/popup and forwards user actions to `/api/blueprint/observer/*`.
 */

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import clsx from 'clsx'
import type { AgentEvent, SettingsData, Task } from '../../api.ts'
import { useAgentApi } from '../../host/runtime.tsx'
import { ChatView } from '../../components/ChatView.tsx'
import { startHorizontalResize } from '../../components/dragResize.ts'
import { PREFILL_EVENT, type PrefillDetail } from '../../components/RewindControl.tsx'
import { clearComposerGhost, setComposerGhost } from '../../composerGhost.ts'
import { ScrollToBottom, transcriptScroller, useScrollToBottom } from '../../components/ScrollToBottom.tsx'
import { Icon } from '../../components/WorkbenchIcon.tsx'
import { ParchmentQuillIcon } from '../../components/ParchmentQuillIcon.tsx'
import { ModelSelect } from '../../dsh/model-selection/ModelSelect.tsx'
import { randomId } from '../../randomId.ts'
import { taskTitle } from '../../sidebarModel.ts'
import { useSession } from '../../useSession.ts'
import {
  OBSERVER_TITLE_PREFIX,
  sanitizeObserverEventsForDisplay,
  stripObserverUserPromptMeta,
  type ObserverSeverity,
} from './observerProtocol.ts'
import css from './BlueprintObserverHost.module.css'

export interface BlueprintObserverHostProps {
  readonly watchedTask: Task
  readonly watchedEvents: readonly AgentEvent[]
  readonly watchedRunning: boolean
  readonly workspaceRoot: string
  readonly onMainSessionUpdated: () => void
  readonly onOpenTask: (taskId: string) => void
  readonly onFilePreview?: ((taskId: string, path: string, options?: { line?: number; url?: string }, root?: string) => void) | undefined
}

interface KernelObserverConfig {
  readonly enabled: boolean
  readonly auto_inspect: boolean
  readonly auto_apply_blueprint: boolean
  readonly provider?: string | null
  readonly model?: string | null
  readonly reasoning_effort?: string | null
  readonly fast_mode: boolean
}

interface KernelObserverGoal {
  readonly enabled: boolean
  readonly text: string
  readonly status: 'idle' | 'active' | 'paused' | 'done' | 'need_user'
  readonly reason: string
  readonly max_auto_turns: number
  readonly auto_turns_used: number
  readonly stagnant_count: number
}

interface KernelObserverSuggestion {
  readonly id: string
  readonly should_interject: boolean
  readonly action: 'interject' | 'stop' | 'stop_and_continue' | 'draft_next' | 'auto_continue' | 'goal_done' | 'need_user'
  readonly severity: ObserverSeverity
  readonly title: string
  readonly reason: string
  readonly interject: string
  readonly source_seq: number
}

interface KernelObserverLink {
  readonly watched_task_id: string
  readonly observer_task_id: string | null
  readonly last_inspected_seq: number
  readonly last_applied_seq: number
  readonly last_apply_notice: string | null
  readonly latest_suggestion: KernelObserverSuggestion | null
  readonly dismissed_ids: readonly string[]
  readonly goal?: KernelObserverGoal
}

const DEFAULT_CONFIG: KernelObserverConfig = {
  enabled: false,
  auto_inspect: true,
  auto_apply_blueprint: true,
  provider: null,
  model: null,
  reasoning_effort: null,
  fast_mode: false,
}

const DRAWER_WIDTH_KEY = 'blueprint_observer_drawer_width_v1'

function loadDrawerWidth(): number {
  try {
    const raw = localStorage.getItem(DRAWER_WIDTH_KEY)
    const n = raw ? Number(raw) : NaN
    if (Number.isFinite(n)) return Math.min(720, Math.max(320, n))
  } catch {
    // Ignore storage read failures.
  }
  return 400
}

function saveDrawerWidth(width: number): void {
  try {
    localStorage.setItem(DRAWER_WIDTH_KEY, String(Math.round(width)))
  } catch {
    // Ignore storage write failures.
  }
}

async function kernelJson<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, {
    ...init,
    headers: {
      'Content-Type': 'application/json',
      ...(init?.headers ?? {}),
    },
  })
  const data = (await res.json().catch(() => ({}))) as T & { error?: string }
  if (!res.ok) {
    throw new Error(data.error || `HTTP ${res.status}`)
  }
  return data
}

function severityLabel(severity: ObserverSeverity): string {
  switch (severity) {
    case 'blocker': return '高危阻断'
    case 'warn': return '避坑提醒'
    default: return '蓝图建议'
  }
}

function actionLabel(action: KernelObserverSuggestion['action'], mainRunning: boolean): string {
  switch (action) {
    case 'stop': return '确认停止主会话'
    case 'stop_and_continue': return mainRunning ? '停止并发送纠偏指令' : '确认发送纠偏指令'
    case 'draft_next': return '填入输入框 (Tab)'
    default: return mainRunning ? '确认插嘴' : '确认发送给主会话'
  }
}

function goalStatusLabel(status: KernelObserverGoal['status']): string {
  switch (status) {
    case 'active': return '代理中'
    case 'paused': return '已暂停'
    case 'done': return '已完成'
    case 'need_user': return '等待你确认'
    default: return ''
  }
}

export function BlueprintObserverHost(props: BlueprintObserverHostProps) {
  // Never observe an observer session itself.
  if (props.watchedTask.title?.startsWith(OBSERVER_TITLE_PREFIX)) return null

  return <BlueprintObserverInner key={props.watchedTask.task_id} {...props} />
}

function BlueprintObserverInner({
  watchedTask,
  watchedRunning,
  workspaceRoot,
  onMainSessionUpdated,
  onOpenTask,
  onFilePreview,
}: BlueprintObserverHostProps) {
  const api = useAgentApi()
  const watchedTaskId = watchedTask.task_id
  const watchedTitle = taskTitle(watchedTask)

  const [config, setConfig] = useState<KernelObserverConfig>(DEFAULT_CONFIG)
  const [link, setLink] = useState<KernelObserverLink | null>(null)
  const [drawerOpen, setDrawerOpen] = useState(false)
  const [drawerWidth, setDrawerWidth] = useState<number>(() => loadDrawerWidth())
  const [settings, setSettings] = useState<SettingsData | undefined>(undefined)
  const [draft, setDraft] = useState('')
  const [sending, setSending] = useState(false)
  const [executing, setExecuting] = useState(false)
  const [error, setError] = useState('')
  const [actionToast, setActionToast] = useState<string | null>(null)
  const [popupDismissedId, setPopupDismissedId] = useState<string | null>(null)
  const [decisionText, setDecisionText] = useState('')
  const [lastTriggerLabel, setLastTriggerLabel] = useState<string>('')

  const observerTaskId = link?.observer_task_id ?? undefined
  const observerSession = useSession(observerTaskId, () => {})
  const observerTask = observerSession.task?.task_id === observerTaskId ? observerSession.task : undefined
  const observerRunning = observerTask?.status === 'running' || observerTask?.status === 'cancelling'

  const transcriptRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const { away: tailHidden, jump: jumpToTail, following } = useScrollToBottom(transcriptRef, drawerOpen)

  const toastTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const seenAppliedSeqRef = useRef<number>(0)
  const seenSuggestionIdRef = useRef<string | null>(null)
  const prevObserverRunningRef = useRef<boolean>(false)

  const showToast = useCallback((text: string) => {
    if (toastTimerRef.current !== null) clearTimeout(toastTimerRef.current)
    setActionToast(text)
    toastTimerRef.current = setTimeout(() => {
      setActionToast(null)
      toastTimerRef.current = null
    }, 3200)
  }, [])

  useEffect(() => () => {
    if (toastTimerRef.current !== null) clearTimeout(toastTimerRef.current)
  }, [])

  // Fetch durable observer config + per-session link state from Rust kernel.
  const refreshKernelState = useCallback(async (announceNewApply: boolean) => {
    try {
      const qs = new URLSearchParams({ watched_task_id: watchedTaskId })
      const data = await kernelJson<{ config: KernelObserverConfig; link: KernelObserverLink }>(
        `/api/blueprint/observer/state?${qs}`,
      )
      setConfig(data.config)
      setLink(data.link)
      const sug = data.link.latest_suggestion
      if (sug && sug.should_interject && sug.id !== seenSuggestionIdRef.current) {
        seenSuggestionIdRef.current = sug.id
        setDecisionText(sug.interject)
      }
      if (
        announceNewApply
        && data.link.last_applied_seq > seenAppliedSeqRef.current
        && data.link.last_apply_notice
      ) {
        showToast(data.link.last_apply_notice)
      }
      seenAppliedSeqRef.current = Math.max(seenAppliedSeqRef.current, data.link.last_applied_seq)
    } catch {
      // Non-fatal: kernel state will sync on next lifecycle change.
    }
  }, [showToast, watchedTaskId])

  // Sync on mount and whenever the watched main task changes status (e.g. running -> completed).
  useEffect(() => {
    void refreshKernelState(false)
  }, [refreshKernelState])

  useEffect(() => {
    if (watchedRunning) return
    // When main turn finishes, the Rust kernel may auto-wake the Observer; poll briefly to attach stream.
    const t1 = setTimeout(() => { void refreshKernelState(true) }, 600)
    const t2 = setTimeout(() => { void refreshKernelState(true) }, 2200)
    return () => {
      clearTimeout(t1)
      clearTimeout(t2)
    }
  }, [watchedRunning, watchedTask.status, refreshKernelState])

  // When Observer finishes a turn, re-sync kernel state to pick up auto-applied blueprint toast & suggestion card.
  useEffect(() => {
    if (prevObserverRunningRef.current && !observerRunning) {
      const t = setTimeout(() => { void refreshKernelState(true) }, 400)
      prevObserverRunningRef.current = observerRunning
      return () => clearTimeout(t)
    }
    prevObserverRunningRef.current = observerRunning
  }, [observerRunning, refreshKernelState])

  // Lazily fetch model catalog for the model picker when drawer opens.
  useEffect(() => {
    if ((!drawerOpen && !config.enabled) || settings !== undefined) return
    api.getSettings().then(setSettings, () => {})
  }, [api, drawerOpen, config.enabled, settings])

  const patchKernelConfig = useCallback(async (patch: Record<string, unknown>) => {
    setError('')
    try {
      const data = await kernelJson<{ config: KernelObserverConfig }>('/api/blueprint/observer/config', {
        method: 'PUT',
        body: JSON.stringify(patch),
      })
      setConfig(data.config)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    }
  }, [])

  // Capture rewinds from THIS observer session only, stripping internal prompt headers.
  useEffect(() => {
    if (!drawerOpen || !observerTaskId) return
    const onPrefill = (event: Event) => {
      const detail = (event as CustomEvent<PrefillDetail | string>).detail
      const targetTaskId = typeof detail === 'string' ? undefined : detail?.taskId
      if (!targetTaskId || targetTaskId !== observerTaskId) return
      const text = typeof detail === 'string' ? detail : detail.text
      if (!text) return
      setDraft(stripObserverUserPromptMeta(text))
      window.requestAnimationFrame(() => inputRef.current?.focus())
    }
    window.addEventListener(PREFILL_EVENT, onPrefill)
    return () => window.removeEventListener(PREFILL_EVENT, onPrefill)
  }, [drawerOpen, observerTaskId])

  useLayoutEffect(() => {
    if (!drawerOpen) return
    const host = transcriptRef.current
    if (host === null) return
    const box = transcriptScroller(host)
    following.current = true
    const pin = () => { if (following.current) box.scrollTop = box.scrollHeight }
    pin()
    const observer = new ResizeObserver(pin)
    observer.observe(box)
    for (const node of Array.from(box.children)) observer.observe(node)
    return () => observer.disconnect()
  }, [drawerOpen, observerTaskId, following])

  const displayObserverEvents = useMemo(
    () => sanitizeObserverEventsForDisplay(observerSession.events),
    [observerSession.events],
  )

  const providerId = config.provider || settings?.orchestrator_provider || ''
  const modelId = config.model || settings?.orchestrator_model || ''
  const shownEffort = config.reasoning_effort ?? observerTask?.reasoning_effort ?? null
  const shownFast = config.fast_mode

  const triggerKernelInspect = useCallback(async (triggerKind: 'manual' | 'blueprint_report', label: string) => {
    if (sending || observerRunning) return
    setSending(true)
    setError('')
    setLastTriggerLabel(label)
    try {
      if (!config.enabled) {
        await patchKernelConfig({ enabled: true })
      }
      const res = await kernelJson<{ observer_task_id: string }>('/api/blueprint/observer/inspect', {
        method: 'POST',
        body: JSON.stringify({
          watched_task_id: watchedTaskId,
          trigger_kind: triggerKind,
        }),
      })
      await refreshKernelState(false)
      if (res.observer_task_id === observerTaskId) observerSession.reload()
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err)
      setError(msg)
      if (msg.toLowerCase().includes('still running')) observerSession.reload()
    } finally {
      setSending(false)
    }
  }, [config.enabled, observerRunning, observerSession, observerTaskId, patchKernelConfig, refreshKernelState, sending, watchedTaskId])

  const sendObserverChat = useCallback(async () => {
    const text = draft.trim()
    if (!text || sending || observerRunning) return
    setSending(true)
    setError('')
    try {
      const res = await kernelJson<{ observer_task_id: string }>('/api/blueprint/observer/chat', {
        method: 'POST',
        body: JSON.stringify({
          watched_task_id: watchedTaskId,
          message: text,
        }),
      })
      setDraft('')
      await refreshKernelState(false)
      if (res.observer_task_id === observerTaskId) observerSession.reload()
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err)
      setError(msg)
      if (msg.toLowerCase().includes('still running')) observerSession.reload()
    } finally {
      setSending(false)
    }
  }, [draft, observerRunning, observerSession, observerTaskId, refreshKernelState, sending, watchedTaskId])

  const markSuggestionHandled = useCallback(async (id: string, dismissedTitle?: string) => {
    setPopupDismissedId(id)
    try {
      const res = await kernelJson<{ link: KernelObserverLink }>('/api/blueprint/observer/dismiss', {
        method: 'POST',
        body: JSON.stringify({
          watched_task_id: watchedTaskId,
          suggestion_id: id,
          ...(dismissedTitle?.trim() ? { title: dismissedTitle.trim() } : {}),
        }),
      })
      setLink(res.link)
    } catch {
      // Best effort; UI popup already dismissed.
    }
  }, [watchedTaskId])

  const activeSuggestion = link?.latest_suggestion ?? null
  const dismissedSet = useMemo(() => new Set(link?.dismissed_ids ?? []), [link?.dismissed_ids])

  const executeInterject = useCallback(async (textOverride?: string) => {
    const text = (textOverride ?? decisionText).trim()
    if (!text || executing) return
    setExecuting(true)
    setError('')
    try {
      if (watchedRunning) {
        await api.interject(watchedTaskId, text)
        showToast('已确认并插嘴到主会话')
      } else {
        await api.prompt(watchedTaskId, text, { requestId: randomId() })
        showToast('主会话当前未运行，已作为新指令发送给主会话')
      }
      if (activeSuggestion) await markSuggestionHandled(activeSuggestion.id)
      onMainSessionUpdated()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setExecuting(false)
    }
  }, [activeSuggestion, api, decisionText, executing, markSuggestionHandled, onMainSessionUpdated, showToast, watchedRunning, watchedTaskId])

  const executeStopMain = useCallback(async () => {
    if (!watchedRunning || executing) return
    setExecuting(true)
    setError('')
    try {
      await api.cancel(watchedTaskId)
      if (activeSuggestion) await markSuggestionHandled(activeSuggestion.id)
      onMainSessionUpdated()
      showToast('已向主会话发出停止指令')
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setExecuting(false)
    }
  }, [activeSuggestion, api, executing, markSuggestionHandled, onMainSessionUpdated, showToast, watchedRunning, watchedTaskId])

  const executeStopAndContinue = useCallback(async () => {
    const text = decisionText.trim()
    if (executing) return
    setExecuting(true)
    setError('')
    try {
      if (watchedRunning) {
        await api.cancel(watchedTaskId)
        for (let attempt = 0; attempt < 15; attempt++) {
          await new Promise(resolve => setTimeout(resolve, 300))
          const latest = await api.getTask(watchedTaskId).catch(() => null)
          if (latest && latest.status !== 'running' && latest.status !== 'cancelling') break
        }
      }
      if (text) {
        await api.prompt(watchedTaskId, text, { requestId: randomId() })
        showToast('已停止原轮次并发送纠偏方案')
      } else {
        showToast('已停止主会话运行')
      }
      if (activeSuggestion) await markSuggestionHandled(activeSuggestion.id)
      onMainSessionUpdated()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setExecuting(false)
    }
  }, [activeSuggestion, api, decisionText, executing, markSuggestionHandled, onMainSessionUpdated, showToast, watchedRunning, watchedTaskId])

  const resetObserverSession = useCallback(async () => {
    try {
      await kernelJson('/api/blueprint/observer/reset', {
        method: 'POST',
        body: JSON.stringify({ watched_task_id: watchedTaskId }),
      })
      setLink(null)
      setDecisionText('')
      setError('')
      seenSuggestionIdRef.current = null
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    }
  }, [watchedTaskId])

  const handleObserverFilePreview = useCallback((path: string, options?: { line?: number; url?: string }) => {
    if (!onFilePreview) return
    onFilePreview(watchedTaskId, path, options, workspaceRoot)
  }, [onFilePreview, watchedTaskId, workspaceRoot])

  const hasUnhandledSuggestion = Boolean(
    activeSuggestion && activeSuggestion.should_interject && !dismissedSet.has(activeSuggestion.id),
  )
  const isGhostDraftSuggestion = Boolean(
    !watchedRunning
    && hasUnhandledSuggestion
    && activeSuggestion
    && (activeSuggestion.action === 'draft_next' || activeSuggestion.action === 'need_user')
    && activeSuggestion.interject.trim().length > 0,
  )
  const goalState = link?.goal
  const showGoalBar = Boolean(goalState && goalState.status !== 'idle')
  const showFloatingPopup = Boolean(
    config.enabled
    && !drawerOpen
    && hasUnhandledSuggestion
    && activeSuggestion
    && !isGhostDraftSuggestion
    && popupDismissedId !== activeSuggestion.id,
  )

  const sendGoalOp = useCallback(async (op: 'pause' | 'resume' | 'clear') => {
    setExecuting(true)
    setError('')
    try {
      const res = await kernelJson<{ link: KernelObserverLink }>('/api/blueprint/observer/goal', {
        method: 'POST',
        body: JSON.stringify({ watched_task_id: watchedTaskId, op }),
      })
      setLink(res.link)
      showToast(op === 'pause' ? '已暂停目标代理' : op === 'resume' ? '已恢复目标代理' : '已清除代理目标')
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setExecuting(false)
    }
  }, [showToast, watchedTaskId])

  // Bridge draft_next / need_user ghost suggestion into the main Composer (Tab to accept, Esc to dismiss).
  useEffect(() => {
    if (!isGhostDraftSuggestion || !activeSuggestion) {
      clearComposerGhost(watchedTaskId)
      return
    }
    setComposerGhost({
      taskId: watchedTaskId,
      id: activeSuggestion.id,
      text: activeSuggestion.interject.trim(),
      reason: activeSuggestion.reason,
      onAccept: () => {
        void markSuggestionHandled(activeSuggestion.id)
      },
      onDismiss: () => {
        void markSuggestionHandled(activeSuggestion.id, activeSuggestion.title)
      },
    })
    return () => {
      clearComposerGhost(watchedTaskId, activeSuggestion.id)
    }
  }, [activeSuggestion, isGhostDraftSuggestion, markSuggestionHandled, watchedTaskId])

  const handleToggleEnabled = () => {
    const nextEnabled = !config.enabled
    void patchKernelConfig({ enabled: nextEnabled })
    if (nextEnabled) setDrawerOpen(true)
  }

  const startResize = (event: React.PointerEvent<HTMLDivElement>) => {
    startHorizontalResize({
      event,
      startWidth: drawerWidth,
      direction: -1,
      min: 320,
      max: () => Math.min(720, Math.max(360, window.innerWidth - 360)),
      onWidth: next => setDrawerWidth(next),
      onCommit: next => {
        setDrawerWidth(next)
        saveDrawerWidth(next)
      },
    })
  }

  return (
    <>
      {!drawerOpen && (
        <div className={css.launcherStack}>
          <button
            type="button"
            className={clsx(
              css.launcherPill,
              config.enabled && css.launcherPillOn,
              hasUnhandledSuggestion && css.launcherPillAlert,
            )}
            onClick={() => setDrawerOpen(true)}
            title={config.enabled ? '打开蓝图观察者（内核常驻已开启）' : '蓝图观察者（当前关闭，点击展开设置）'}
          >
            <span className={clsx(css.eyeDot, config.enabled && css.eyeDotLive, observerRunning && css.eyeDotPulse)} />
            <span>观察者</span>
            <span className={css.launcherState}>
              {goalState?.status === 'active'
                ? `代理 ${goalState.auto_turns_used}/${goalState.max_auto_turns}`
                : observerRunning
                  ? '巡检中…'
                  : config.enabled
                    ? (hasUnhandledSuggestion ? '有建议' : '开')
                    : '关'}
            </span>
          </button>
        </div>
      )}

      {showFloatingPopup && activeSuggestion && (
        <aside
          className={clsx(
            css.popupCard,
            activeSuggestion.severity === 'blocker' && css.popupBlocker,
            activeSuggestion.severity === 'warn' && css.popupWarn,
          )}
          role="dialog"
          aria-label="观察者建议弹窗"
        >
          <div
            className={css.popupClickableBody}
            onClick={() => setDrawerOpen(true)}
            title="点击展开专属观察者会话，和观察者讨论后再确认执行"
          >
            <div className={css.popupHeader}>
              <span className={clsx(css.severityBadge, css[`sev_${activeSuggestion.severity}`])}>
                {severityLabel(activeSuggestion.severity)}
              </span>
              <strong className={css.popupTitle}>{activeSuggestion.title}</strong>
              <button
                type="button"
                className={css.popupClose}
                aria-label="暂时收起建议弹窗"
                onClick={e => {
                  e.stopPropagation()
                  setPopupDismissedId(activeSuggestion.id)
                }}
              >
                <Icon name="close" size={14} />
              </button>
            </div>
            <p className={css.popupReason}>{activeSuggestion.reason}</p>
            {activeSuggestion.interject && (
              <div className={css.popupPreview}>
                <span className={css.popupPreviewTag}>拟插嘴</span>
                <span>{activeSuggestion.interject}</span>
              </div>
            )}
          </div>
          <div className={css.popupActions}>
            <button
              type="button"
              className={css.popupPrimaryBtn}
              onClick={() => setDrawerOpen(true)}
            >
              打开观察者会话讨论
            </button>
            {activeSuggestion.action === 'stop' ? (
              <button
                type="button"
                className={css.popupDangerBtn}
                disabled={executing || !watchedRunning}
                onClick={() => { void executeStopMain() }}
              >
                停止运行
              </button>
            ) : (
              <button
                type="button"
                className={css.popupConfirmBtn}
                disabled={executing || !activeSuggestion.interject}
                onClick={() => { void executeInterject(activeSuggestion.interject) }}
              >
                {watchedRunning ? '直接插嘴' : '直接发送'}
              </button>
            )}
            <button
              type="button"
              className={css.popupGhostBtn}
              onClick={() => { void markSuggestionHandled(activeSuggestion.id, activeSuggestion.title) }}
            >
              忽略
            </button>
          </div>
        </aside>
      )}

      {drawerOpen && (
        <section
          className={css.drawer}
          style={{ width: drawerWidth }}
          aria-label="蓝图观察者侧边栏"
        >
          <div className={css.resizer} title="拖动调整观察者宽度" onPointerDown={startResize} />

          <header className={css.drawerHeader}>
            <div className={css.headerTitle}>
              <ParchmentQuillIcon size={16} />
              <span className={clsx(css.eyeDot, config.enabled && css.eyeDotLive, observerRunning && css.eyeDotPulse)} />
              <strong>蓝图观察者</strong>
              <span className={css.readonlyTag}>内核驱动 · 只读</span>
            </div>
            <div className={css.headerControls}>
              <button
                type="button"
                role="switch"
                aria-checked={config.enabled}
                className={clsx(css.switchBtn, config.enabled && css.switchBtnOn)}
                onClick={handleToggleEnabled}
                title={config.enabled ? '关闭观察者（同步持久化到 Rust 内核）' : '开启观察者（内核自动巡检与沉淀蓝图）'}
              >
                <span className={css.switchThumb} />
                <span>{config.enabled ? '已开启' : '已关闭'}</span>
              </button>
              <button
                type="button"
                className={css.iconBtn}
                title="收起观察者侧边栏"
                aria-label="收起"
                onClick={() => setDrawerOpen(false)}
              >
                <Icon name="close" size={16} />
              </button>
            </div>
          </header>

          <div className={css.metaBar}>
            <div className={css.metaTarget} title={`正在观察：${watchedTitle} (${watchedTaskId})`}>
              <span className={css.metaLabel}>当前观察</span>
              <span className={css.metaValue}>{watchedTitle}</span>
              <span className={clsx(css.statusPill, watchedRunning && css.statusPillRunning)}>
                {watchedRunning ? '运行中' : watchedTask.status}
              </span>
            </div>
            <div className={css.metaButtons}>
              <button
                type="button"
                className={css.inspectBtn}
                disabled={sending || observerRunning}
                onClick={() => { void triggerKernelInspect('manual', '用户手动触发内核巡检') }}
                title="由 Rust 内核立刻唤醒只读观察者查库分析当前会话"
              >
                {observerRunning ? '正在查库分析…' : '立即巡检 DB'}
              </button>
              <button
                type="button"
                className={css.subtleBtn}
                disabled={sending || observerRunning || !workspaceRoot}
                onClick={() => { void triggerKernelInspect('blueprint_report', '由内核生成纯 JS 蓝图') }}
                title="让观察者把当前会话的模块边界与调用链提炼成纯 JS 蓝图并由内核自动落盘"
              >
                沉淀蓝图
              </button>
              <label className={css.autoCheck} title="由 Rust 后端在主会话完成或异常中断时自动唤醒观察者，关掉页面也会继续生效">
                <input
                  type="checkbox"
                  checked={config.auto_inspect}
                  disabled={!config.enabled}
                  onChange={e => { void patchKernelConfig({ auto_inspect: e.target.checked }) }}
                />
                <span>自动巡检</span>
              </label>
              <label className={css.autoCheck} title="观察者产出的纯 JS 蓝图直接由后端校验并自动落盘（蓝图工作台支持一键撤销）">
                <input
                  type="checkbox"
                  checked={config.auto_apply_blueprint}
                  disabled={!config.enabled}
                  onChange={e => { void patchKernelConfig({ auto_apply_blueprint: e.target.checked }) }}
                />
                <span>自动应用蓝图</span>
              </label>
              {observerTaskId && (
                <button
                  type="button"
                  className={css.subtleBtn}
                  disabled={sending || observerRunning}
                  onClick={() => { void resetObserverSession() }}
                  title="解除当前绑定并重新开启本任务的观察者会话"
                >
                  重置
                </button>
              )}
            </div>
            {lastTriggerLabel && (
              <div className={css.triggerNote}>最近触发：{lastTriggerLabel}</div>
            )}
            {showGoalBar && goalState && (
              <div className={css.goalBar} data-status={goalState.status} role="status">
                <div className={css.goalBarTop}>
                  <span className={css.goalBadge}>{goalStatusLabel(goalState.status)}</span>
                  <span className={css.goalTurns}>
                    {goalState.auto_turns_used}/{goalState.max_auto_turns} 轮
                  </span>
                  <div className={css.goalActions}>
                    {goalState.status === 'active' ? (
                      <button
                        type="button"
                        className={css.goalActionBtn}
                        disabled={executing}
                        onClick={() => { void sendGoalOp('pause') }}
                      >
                        暂停
                      </button>
                    ) : (goalState.status === 'paused' || goalState.status === 'need_user') && goalState.text ? (
                      <button
                        type="button"
                        className={css.goalActionBtn}
                        disabled={executing}
                        onClick={() => { void sendGoalOp('resume') }}
                      >
                        继续
                      </button>
                    ) : null}
                    <button
                      type="button"
                      className={css.goalActionBtn}
                      disabled={executing}
                      onClick={() => { void sendGoalOp('clear') }}
                    >
                      清除
                    </button>
                  </div>
                </div>
                {goalState.text && <div className={css.goalText}>目标：{goalState.text}</div>}
                {goalState.reason && <div className={css.goalReason}>{goalState.reason}</div>}
              </div>
            )}
            {link?.last_apply_notice && (
              <div className={css.triggerNote}>{link.last_apply_notice}</div>
            )}
          </div>

          <div className={css.transcriptWrap}>
            <div ref={transcriptRef} className={css.transcript}>
              {observerTaskId && observerTask && (observerSession.events.length > 0 || observerRunning) ? (
                <ChatView {...{
                  events: displayObserverEvents,
                  task: observerTask,
                  running: observerRunning,
                  onOpenTask,
                  onChangesUpdated: observerSession.reload,
                  onFilePreview: handleObserverFilePreview,
                }} />
              ) : (
                <div className={css.emptyState}>
                  <strong>内核驱动的只读观察者</strong>
                  <p>
                    观察者生命周期、自动巡检和纯 JS 蓝图落盘均由 Rust 后端实时操控（不依赖前端页面是否打开），绝不修改任何业务源码。
                  </p>
                  <p>
                    开启后，每次主会话完成都会在后端自动沉淀可执行蓝图；也可以随时点上方<strong>「立即巡检 DB」</strong>或在下方直接对话。
                  </p>
                </div>
              )}
            </div>
            {observerTaskId && observerTask && (observerSession.events.length > 0 || observerRunning) && (
              <ScrollToBottom show={tailHidden} onJump={jumpToTail} />
            )}
          </div>

          {hasUnhandledSuggestion && activeSuggestion && (
            <div className={css.confirmCard} role="region" aria-label="观察者待确认方案">
              <div className={css.confirmCardHeader}>
                <span className={clsx(css.confirmEyebrow, css[`eyebrow_${activeSuggestion.severity}`])}>
                  <span className={css.confirmEyebrowDot} aria-hidden="true" />
                  <span>{severityLabel(activeSuggestion.severity)}</span>
                </span>
                <button
                  type="button"
                  className={css.confirmDismissBtn}
                  title="忽略这条建议"
                  aria-label="忽略"
                  onClick={() => {
                    void markSuggestionHandled(activeSuggestion.id, activeSuggestion.title)
                    setDecisionText('')
                  }}
                >
                  <Icon name="close" size={13} />
                </button>
              </div>

              <div className={css.confirmTextBlock}>
                <strong className={css.confirmCardTitle}>{activeSuggestion.title}</strong>
                <p className={css.confirmCardReason}>{activeSuggestion.reason}</p>
              </div>

              {(activeSuggestion.action !== 'stop' || decisionText.trim()) && (
                <textarea
                  rows={3}
                  className={css.confirmEditInput}
                  value={decisionText}
                  placeholder="可在此直接微调发送给主会话的指令…"
                  onChange={e => setDecisionText(e.target.value)}
                />
              )}

              <div className={css.confirmCardFooter}>
                <div className={css.confirmFooterLeft}>
                  <button
                    type="button"
                    className={css.confirmGhostBtn}
                    onClick={() => {
                      void markSuggestionHandled(activeSuggestion.id, activeSuggestion.title)
                      setDecisionText('')
                    }}
                  >
                    忽略
                  </button>
                  {activeSuggestion.action !== 'stop' && watchedRunning && (
                    <button
                      type="button"
                      className={css.confirmDangerBtn}
                      disabled={executing}
                      onClick={() => { void executeStopMain() }}
                      title="直接停止当前主会话的运行"
                    >
                      仅停止
                    </button>
                  )}
                </div>

                {activeSuggestion.action === 'stop' ? (
                  <button
                    type="button"
                    className={css.confirmDangerSolidBtn}
                    disabled={executing || !watchedRunning}
                    onClick={() => { void executeStopMain() }}
                  >
                    {watchedRunning ? '确认停止' : '主会话已停止'}
                  </button>
                ) : activeSuggestion.action === 'stop_and_continue' ? (
                  <button
                    type="button"
                    className={activeSuggestion.severity === 'blocker' ? css.confirmDangerSolidBtn : css.confirmPrimaryBtn}
                    disabled={executing || (!decisionText.trim() && !watchedRunning)}
                    onClick={() => { void executeStopAndContinue() }}
                  >
                    {actionLabel('stop_and_continue', watchedRunning)}
                  </button>
                ) : activeSuggestion.action === 'draft_next' ? (
                  <button
                    type="button"
                    className={css.confirmPrimaryBtn}
                    disabled={!decisionText.trim()}
                    onClick={() => {
                      const text = decisionText.trim()
                      if (!text) return
                      window.dispatchEvent(new CustomEvent<PrefillDetail>(PREFILL_EVENT, {
                        detail: { text, taskId: watchedTaskId },
                      }))
                      void markSuggestionHandled(activeSuggestion.id)
                      showToast('已填入主输入框')
                    }}
                  >
                    填入输入框 (Tab)
                  </button>
                ) : (
                  <button
                    type="button"
                    className={css.confirmPrimaryBtn}
                    disabled={executing || !decisionText.trim()}
                    onClick={() => { void executeInterject() }}
                  >
                    {watchedRunning ? '确认插嘴' : '确认发送'}
                  </button>
                )}
              </div>
            </div>
          )}

          <footer className={css.composer}>
            <div className={css.inputCard}>
              <textarea
                ref={inputRef}
                rows={2}
                value={draft}
                disabled={sending || observerRunning}
                placeholder="和观察者聊聊：比如“看看它是不是走偏了，给个插嘴方案”…"
                onChange={e => setDraft(e.target.value)}
                onKeyDown={e => {
                  if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                    e.preventDefault()
                    void sendObserverChat()
                  }
                }}
              />
              <div className={css.composerBar}>
                <ModelSelect
                  className={css.modelSelect}
                  providers={settings?.providers ?? []}
                  providerId={providerId || undefined}
                  modelName={modelId}
                  reasoningEffort={shownEffort}
                  fastMode={shownFast}
                  disabled={sending || observerRunning}
                  onSelect={async (provider, id) => {
                    await patchKernelConfig({ provider, model: id })
                  }}
                  onSetGenerationOptions={(nextEffort, nextFast) => {
                    void patchKernelConfig({ reasoning_effort: nextEffort, fast_mode: nextFast })
                  }}
                />
                <span className={css.spacer} />
                {observerRunning ? (
                  <button
                    type="button"
                    className={css.stopObsBtn}
                    onClick={() => { if (observerTaskId) void api.cancel(observerTaskId).then(observerSession.reload, () => {}) }}
                  >
                    <Icon name="stop" size={13} />停止巡检
                  </button>
                ) : (
                  <button
                    type="button"
                    className={css.sendBtn}
                    disabled={!draft.trim() || sending}
                    onClick={() => { void sendObserverChat() }}
                    title="发送给观察者"
                  >
                    <Icon name="send" size={15} />
                  </button>
                )}
              </div>
            </div>
            {error && <p role="alert" className={css.errorText}>{error}</p>}
          </footer>
        </section>
      )}

      {actionToast && (
        <div role="status" className={css.toast}>
          {actionToast}
        </div>
      )}
    </>
  )
}
