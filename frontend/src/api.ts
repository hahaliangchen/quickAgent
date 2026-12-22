import type {AttachmentRef} from './components/Attachments.tsx'
export interface SkillPackage {
  remote?: boolean
  mcp?: boolean
  toggleable?: boolean
  origin: 'builtin' | 'external'; inject: string[]
  id: string; name: string; title: string; description: string; enabled: boolean; scope: number | null; tools: string[]
  pages: { id: string; title: string; entry: string; renderer: string }[]
}

export type PermissionMode = 'read_only' | 'workspace_write' | 'ask' | 'auto_review' | 'full_access'

export interface RequestContextMeta {
  readonly id: number
  readonly actor: string
  readonly stage: string
  readonly turn: number
  readonly step: number
  readonly nodeId: string
  readonly task_node_id?: string
  readonly workId?: string
  readonly request_id?: number
  readonly revision?: number
  readonly plan_revision?: number
  readonly review_id?: string
  readonly source_event_id?: string
  readonly model: string
  readonly created_at: number
  readonly status: string
  readonly elapsed_ms?: number
  readonly request_bytes: number
  readonly message_count: number
  readonly tools: readonly string[]
  readonly compaction?: {
    readonly raw_message_count: number
    readonly retained_raw_message_count: number
    readonly omitted_raw_message_count: number
    readonly omitted_raw_steps: readonly number[]
    readonly shortened_messages: readonly Record<string, unknown>[]
    readonly limits: Record<string, number>
    readonly request_sizes?: { readonly message_chars: number; readonly system_chars: number; readonly tool_schema_chars: number; readonly work_state_chars: number; readonly tool_count: number }
    readonly work_projection?: { readonly scope: string; readonly matched_records: number; readonly all_records_available_with: string }
  }
  readonly work?: { readonly tool_calls: number; readonly successful_file_writes: number; readonly repeated_read_calls: number }
  readonly permission_mode?: PermissionMode
  readonly final_step?: boolean
  readonly outcome?: Record<string, unknown>
}
export interface RequestContext {
  readonly metadata: RequestContextMeta
  readonly body: { readonly messages: readonly Record<string, unknown>[]; readonly tools?: readonly unknown[]; readonly [key: string]: unknown }
}
export interface ChangedFile {
  readonly path: string
  readonly added: number
  readonly deleted: number
  readonly binary: boolean
  readonly coarse: boolean
  readonly unavailable: boolean
  readonly conflicted: boolean
  readonly reverted: boolean
  readonly created: boolean
  readonly removed: boolean
}
export interface ChangesSummary {
  readonly turn: number
  readonly total: number
  readonly added: number
  readonly deleted: number
  readonly files: readonly ChangedFile[]
  readonly reverted: boolean
  readonly undo_available: boolean
  readonly complete: boolean
}
export interface FileDiff {
  readonly path: string
  readonly oldText: string | null
  readonly newText: string | null
  readonly binary: boolean
  readonly unavailable: boolean
}

export type TaskStatus =
  | 'draft' | 'running' | 'completed' | 'failed' | 'cancelled' | 'cancelling' | 'max_steps' | 'interrupted'

export interface Task {
  readonly task_id: string
  readonly prompt: string
  readonly kind?: 'chat' | 'code'
  readonly title?: string | null
  readonly pinned?: boolean
  readonly archived?: boolean
  readonly workspace?: string | null
  readonly model: string
  readonly provider_name?: string | null
  readonly reasoning_effort?: string | null
  readonly fast_mode?: boolean
  /** This chat's permission level, stored with its model and thinking level. */
  readonly permission_mode?: PermissionMode | null
  readonly status: TaskStatus
  readonly created_at: number
  readonly updated_at: number
  readonly parent_task_id: string | null
  /** Set for plugin page chats: pure conversations with no working directory. */
  readonly plugin_id?: string | null
  /** Paused on an "ask before running" card. */
  readonly awaiting_approval?: boolean | undefined
}

export interface Project { readonly path: string; readonly title: string }

export interface AgentInfo {
  readonly ready: boolean
  readonly workspace: string
  readonly model: string
}

export type ProviderApiType = 'openai-completions' | 'openai-responses' | 'anthropic-messages'

export const REASONING_LEVELS = ['none', 'low', 'medium', 'high', 'xhigh', 'max'] as const

export interface ModelCapabilities {
  readonly tool_calling?: boolean | null
  readonly image_input?: 'supported' | 'unsupported' | 'unknown'
  readonly image_probe?: {
    readonly status: string
    readonly capability: string
    readonly elapsed_ms: number
    readonly checked_at: number
    readonly response_body: string | null
    readonly error: string | null
  }
  readonly reasoning_efforts: readonly string[]
  readonly default_effort: string | null
  readonly fast_mode: boolean
  readonly context_window?: number | null
  readonly max_output_tokens?: number | null
}

export interface ProviderConfig {
  readonly prefix_system_messages?: boolean
  readonly id: string
  readonly display_name?: string | null
  readonly url: string
  readonly api_type: ProviderApiType
  readonly models: readonly string[]
  readonly model_capabilities: Readonly<Record<string, ModelCapabilities>>
  readonly has_api_key?: boolean
  readonly api_key_env?: string | null
}

export interface ModelUseSettings {
  readonly provider?: string | null
  readonly model?: string | null
  readonly reasoning_effort?: string | null
  readonly context_window?: number | null
}
export interface ModelRef { readonly provider:string; readonly model:string }

export interface CatalogModel {
  readonly provider: string
  readonly id: string
  readonly name: string
  readonly provider_name: string
  readonly enabled: boolean
  readonly available_for_agent: boolean
  readonly api_type: ProviderApiType
  readonly context_window: number | null
  readonly max_output_tokens: number | null
  readonly capabilities: Omit<ModelCapabilities, 'image_probe'> & { readonly tool_calling: boolean | null }
  readonly verification: { readonly image_input: string; readonly checked_at: number | null }
}
export interface ModelCatalog {
  readonly version: number
  readonly models: readonly CatalogModel[]
  readonly defaults: Readonly<Record<'agent' | 'visual_tool' | 'delegate_agent', ModelUseSettings>>
}

export interface ModelPresetSpec {
  readonly context_window: number
  readonly max_output_tokens: number
  readonly reasoning_efforts: readonly string[]
  readonly default_effort: string | null
  readonly fast_mode: boolean
  readonly long_context_threshold?: number | null
}

export interface VendorPreset {
  readonly id: string
  readonly name: string
  readonly default_base_url: string
  readonly default_api_type: ProviderApiType
  readonly models: Readonly<Record<string, ModelPresetSpec>>
}

export interface ModelPresetsCatalog {
  readonly vendors: readonly VendorPreset[]
  readonly models: Readonly<Record<string, ModelPresetSpec>>
}

export interface SettingsData {
  readonly web_search_provider?: string | null
  readonly bash_path?: string | null
  readonly pwsh_path?: string | null
  readonly shell_environment?: import('./shellSetup.ts').ShellStatus
  readonly plugin_models?: Readonly<Record<string,readonly ModelRef[]>>
  readonly visual_tool?: ModelUseSettings
  readonly delegate_agent?: ModelUseSettings
  readonly model_presets?: ModelPresetsCatalog
  readonly revision: string
  readonly providers: readonly ProviderConfig[]
  readonly orchestrator_provider: string | null
  readonly orchestrator_model: string | null
  readonly reasoning_effort: string | null
  readonly fast_mode: boolean
}

export interface SaveProviderInput {
  readonly prefix_system_messages?: boolean
  readonly id: string
  readonly display_name?: string | null
  readonly url: string
  readonly api_type: ProviderApiType
  readonly models: readonly string[]
  readonly model_capabilities: Readonly<Record<string, ModelCapabilities>>
  readonly api_key?: string
  readonly clear_api_key?: boolean
}

export interface SaveSettingsInput {
  readonly web_search_provider?: string
  readonly bash_path?: string
  readonly pwsh_path?: string
  readonly plugin_models?: Readonly<Record<string,readonly ModelRef[]>>
  readonly visual_tool?: ModelUseSettings
  readonly delegate_agent?: ModelUseSettings
  readonly revision: string
  readonly providers: readonly SaveProviderInput[]
  readonly orchestrator_provider: string | null
  readonly orchestrator_model: string | null
  readonly reasoning_effort: string
  readonly fast_mode: boolean
}

export interface PluginNode {
  readonly scope: number
  readonly parent: number | null
  readonly id: string
  readonly status: string
  readonly provides: readonly string[]
  readonly requires: readonly { readonly service: string; readonly provider_scope: number }[]
}

export interface PluginEvent {
  readonly event: string
  readonly data?: { readonly id?: string }
}

export interface McpServerStatus {
  readonly id: string
  readonly name: string
  readonly library: string
  readonly enabled: boolean
  readonly status: 'connecting' | 'connected' | 'disconnected'
  readonly transport: 'stdio' | 'streamable_http' | 'invalid'
  readonly tool_count: number
  readonly last_error: string | null
}

export interface PluginsSnapshot {
  readonly mcp_servers?: readonly McpServerStatus[]
  readonly plugins: readonly PluginNode[]
  readonly events: readonly PluginEvent[]
}

/** Persisted DSH-shaped SessionEvent as stored by the Rust task service. */
export interface AgentEvent {
  readonly seq: number
  readonly time: number
  readonly type: string
  readonly data: Record<string, unknown>
  readonly surfaceOp?: string
}

/** A function frame as the agent keeps it: one per user request, one per call a program made. */
export interface FrameSummary {
  readonly id: string
  readonly parent_id: string | null
  /** The frame waiting for this one's return; a paused program's calls return to it. */
  readonly caller_id: string | null
  readonly kind: 'conversation' | 'request' | 'virtual' | 'module' | 'function' | 'paused_program' | (string & {})
  readonly turn: number | null
  readonly title: string
  readonly function: string | null
  readonly description: string | null
  readonly status: string
  readonly call_site: { readonly line: number; readonly column: number } | null
  readonly concurrent: boolean
  readonly started_at: number | null
  readonly ended_at: number | null
  readonly last_seq: number | null
  readonly error: string | null
  /** Tools its AI called itself; a frame that opened no calls did its work this way. */
  readonly tool_calls?: number
  /** A running frame's latest reasoning summary, and a tool it called after it. */
  readonly activity?: {
    readonly reasoning: string
    readonly tool: { readonly name: string; readonly arguments: Readonly<Record<string, string>> } | null
    readonly at: number
  } | null
}

export interface FrameDetail {
  readonly frame: FrameSummary & {
    readonly goal: string
    readonly arguments: unknown
    readonly parameters: unknown
    readonly captured: unknown
    readonly result: unknown
  }
  /** The frame's own record: its AI's replies and tools, its program's runs. */
  readonly events: readonly AgentEvent[]
  /** The program that made the call, as its caller was running it. */
  readonly caller_program: { readonly frame: string; readonly source: string; readonly call_site: { readonly line: number; readonly column: number } } | null
}

const TERMINAL: ReadonlySet<TaskStatus> = new Set(['completed', 'failed', 'cancelled', 'max_steps', 'interrupted'])

export function isTerminal(status: TaskStatus): boolean {
  return TERMINAL.has(status)
}

/** A task accepts a prompt when it has not started yet or its last turn has ended. */
export function acceptsPrompt(task: Task): boolean {
  return task.parent_task_id === null && (task.status === 'draft' || isTerminal(task.status))
}

export type MemoryKind = 'work' | 'architecture'
/** What the agent recalls by search: work lessons and its picture of the code. */
export interface Memories {
  readonly work: readonly { id: number; time: number; kind: string; summary: string; implementation: string; tests: string; risks: string; files: string[]; applies_to: string }[]
  readonly architecture: readonly { id: number; time: number; area: string; summary: string; boundaries: string; risks: string; files: string[] }[]
}

/** Selected task-flow steps sent to be distilled into a project skill. */
export interface SkillDraftInput {
  readonly goal: string
  readonly steps: readonly {
    readonly title: string
    readonly status: string
    readonly description: string
    readonly tools: readonly { readonly name: string; readonly input: string; readonly output: string; readonly failed: boolean }[]
  }[]
}

/** An editable SKILL.md draft; saved under the project's .agents/skills. */
export interface SkillDraft {
  readonly name: string
  readonly description: string
  readonly body: string
}

/** How the host recorded a main program's end: finished, failed and handed back to its author, stopped, or none recorded. */
export type ProgramStatus = 'completed' | 'rewritten' | 'failed' | 'waiting' | 'paused' | 'running' | 'unknown'
/** A hand-over that did not compile, so nothing of it ran. */
export interface RejectedProgram {
  readonly seq: number
  readonly time: number
  readonly turn: number
  readonly source: string | null
  readonly diagnostics: readonly { readonly line: number | null; readonly column: number | null; readonly message: string }[]
}
/** One run of a main program, as the session recorded it. */
export interface SessionProgram {
  readonly seq: number
  readonly turn: number
  readonly time: number
  readonly ended_at: number | null
  readonly source: string
  readonly path: string | null
  /** What its author said in the reply that handed it over. */
  readonly note: string | null
  readonly status: ProgramStatus
  readonly output: string | null
  readonly output_chars: number
  readonly returned: string | null
  readonly error: { readonly message: string; readonly line: number | null; readonly code: string | null } | null
  readonly rewrite_of: number | null
  readonly rewritten_by: number | null
  readonly calls: readonly { readonly name: string; readonly kind: 'tool' | 'virtual' | 'module' | 'function'; readonly count: number }[]
  readonly rejected: readonly RejectedProgram[]
}
export interface SessionTurn {
  readonly turn: number
  readonly request: {
    readonly seq: number
    readonly time: number
    readonly text: string
    /** What a plugin page appended about its selection; not the user's words. */
    readonly page_selection: string | null
    readonly attachments: readonly { readonly name: string; readonly bytes?: number | null }[]
  } | null
  /** What the AI told the user after the turn's last program. */
  readonly reply: { readonly seq: number; readonly time: number; readonly text: string } | null
  readonly ended: string | null
  readonly programs: readonly SessionProgram[]
  readonly rejected: readonly RejectedProgram[]
}
export interface WorkflowDraft {
  readonly id: string
  readonly source_task: string
  readonly plugin_id: string | null
  readonly workspace: string
  readonly created_at: number | null
  /** The draft's own Agent conversation, working in its folder. */
  readonly chat_task: string | null
  readonly programs: readonly { readonly seq: number; readonly turn: number; readonly file: string; readonly status?: ProgramStatus }[]
  readonly modules: readonly { readonly name: string; readonly file: string; readonly version: number }[]
}
/** A draft file as it is on disk beside the snapshot it started from. */
export interface WorkflowDraftFile {
  readonly path: string
  readonly status: 'unchanged' | 'modified' | 'added' | 'deleted'
  readonly binary: boolean
  readonly current: string | null
  readonly original: string | null
}
export interface WorkflowDraftView {
  readonly draft: WorkflowDraft
  readonly files: readonly WorkflowDraftFile[]
}
export interface WorkflowDraftSummary {
  readonly id: string
  readonly source_task: string
  readonly plugin_id: string | null
  readonly created_at: number | null
  readonly programs: number
  readonly chat_task: string | null
}

/** The project's AGENTS.md, injected into every request of its code sessions. */
export interface ProjectNotes {
  readonly path: string
  readonly content: string
}

export class ApiError extends Error {
  readonly status: number
  readonly body: unknown
  constructor(message: string, status: number, body: unknown) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.body = body
  }
}

export interface WorkspaceDocSnapshot {
  readonly path: string
  readonly version: string
  readonly bytes: number
  readonly line_ending: 'crlf' | 'lf'
  readonly truncated: boolean
  readonly binary: boolean
  readonly editable: boolean
  readonly readonly_reason: string | null
  readonly text: string
}

export interface WorkspaceLineEdit {
  readonly start_line: number
  readonly end_line: number
  readonly lines: readonly string[]
}

export interface PatchWorkspaceDocResponse {
  readonly ok: boolean
  readonly path: string
  readonly version: string
  readonly bytes: number
  readonly changed: boolean
  readonly line_ending: 'crlf' | 'lf'
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, init)
  const text = await response.text()
  let body: unknown = {}
  if (text !== '') {
    try {
      body = JSON.parse(text)
    } catch {
      if (!response.ok) {
        throw new ApiError(text.trim() || `HTTP ${response.status} ${response.statusText}`.trim(), response.status, text)
      }
      throw new Error(`Invalid JSON response (HTTP ${response.status})`)
    }
  }
  if (!response.ok) {
    const message = typeof body === 'object' && body !== null && 'error' in body
      ? String((body as { error: unknown }).error)
      : (response.statusText || `HTTP ${response.status}`)
    throw new ApiError(message, response.status, body)
  }
  return body as T
}

function post<T>(path: string, body?: unknown): Promise<T> {
  return request<T>(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  })
}

function put<T>(path: string, body?: unknown): Promise<T> {
  return request<T>(path, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  })
}

function patch<T>(path: string, body?: unknown): Promise<T> {
  return request<T>(path, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  })
}

const task = (id: string): string => `/agent/tasks/${encodeURIComponent(id)}`

/** One chat message as the history dialog lists it. */
export interface HistoryMessage {
  readonly task_id: string
  readonly task_title: string
  /** Transcript key of the row, so the dialog can name the message it reveals. */
  readonly key: string
  readonly seq: number
  readonly turn: number
  readonly role: 'user' | 'assistant'
  readonly timestamp: number
  readonly snippet: string
  readonly text: string
  readonly attachments: readonly string[]
}

/** A picture in the history dialog: an upload or a visual product. */
export interface HistoryImage {
  readonly source: 'upload' | 'artifact'
  readonly url: string
  readonly thumb_url: string
  readonly label: string
  readonly artifact_id?: string
  readonly bytes?: number | null
  readonly width?: number | null
  readonly height?: number | null
  readonly timestamp: number
  readonly turn: number
  readonly seq: number
  readonly task_id: string
  readonly task_title: string
}

/** A file in the history dialog: an attachment or a tracked workspace change. */
export interface HistoryFile {
  readonly source: 'upload' | 'workspace_change'
  readonly name: string
  readonly path: string
  readonly media_type?: string
  readonly added?: number
  readonly deleted?: number
  readonly removed?: boolean
  readonly binary?: boolean
  readonly bytes?: number | null
  readonly download_url: string
  readonly timestamp: number
  readonly turn: number
  readonly seq: number
  readonly task_id: string
  readonly task_title: string
}

/** The calendar behind the date tab. */
export interface HistoryDates {
  readonly month: string
  readonly days: readonly { readonly date: string; readonly count: number }[]
  readonly months: readonly string[]
}

/** A recently modified office document discovered in workspace or chat-assets. */
export interface OfficeRecentDoc {
  readonly path: string
  readonly filename: string
  readonly dir: string
  readonly ext: string
  readonly modified_ms: number
  readonly source: 'workspace' | 'chat-assets'
}

/** Query string without empty values, so the server sees only real filters. */
function historyQuery(params: Readonly<Record<string, string | number | undefined>>): string {
  const query = new URLSearchParams()
  for (const [key, value] of Object.entries(params)) {
    if (value === undefined || value === '') continue
    query.set(key, String(value))
  }
  const search = query.toString()
  return search === '' ? '' : '?' + search
}

export const api = {
  models: () => request<ModelCatalog>('/agent/models'),
  upload: (id:string,file:File,signal:AbortSignal,onProgress:(percent:number)=>void) => new Promise<{receiptId:string;file:AttachmentRef}>((resolve,reject)=>{
    const xhr=new XMLHttpRequest();xhr.open('POST',`/api/session/uploadFileBinary?sessionId=${encodeURIComponent(id)}&name=${encodeURIComponent(file.name)}`);xhr.setRequestHeader('Content-Type','application/octet-stream');
    const abort=()=>xhr.abort();signal.addEventListener('abort',abort,{once:true});
    xhr.upload.onprogress=e=>{if(e.lengthComputable)onProgress(Math.round(e.loaded/e.total*100))};
    xhr.onload=()=>{signal.removeEventListener('abort',abort);try{const r=JSON.parse(xhr.responseText);if(xhr.status>=400||!r.ok)throw Error(r.error?.message||'上传失败');resolve(r.value)}catch(e){reject(e)}};
    xhr.onerror=()=>{signal.removeEventListener('abort',abort);reject(Error('附件上传失败'))};xhr.onabort=()=>{signal.removeEventListener('abort',abort);reject(Error('上传已取消'))};
    if(signal.aborted){signal.removeEventListener('abort',abort);reject(Error('上传已取消'));return}xhr.send(file)
  }),
  memories: (workspace: string) => request<Memories>(`/agent/memories?workspace=${encodeURIComponent(workspace)}`),
  updateMemory: (workspace: string, kind: MemoryKind, id: number, summary: string) => patch<Memories>(`/agent/memories/${kind}/${id}`, { workspace, summary }),
  forgetMemory: (workspace: string, kind: MemoryKind, id: number) => request<Memories>(`/agent/memories/${kind}/${id}?workspace=${encodeURIComponent(workspace)}`, { method: 'DELETE' }),
  searchSessions: (q: string) => request<{ matches: { task_id: string; snippet: string }[] }>(`/agent/sessions/search?q=${encodeURIComponent(q)}`),
  /** Chat history for the find dialog: one conversation, or every one. */
  historyMessages: (params: { task_id?: string | undefined; q?: string | undefined; date?: string | undefined; limit?: number | undefined; offset?: number | undefined }) =>
    request<{ total: number; items: readonly HistoryMessage[] }>(`/agent/history/messages${historyQuery(params)}`, { cache: 'no-store' }),
  historyMedia: (params: { task_id?: string | undefined; kind: 'images' | 'files'; q?: string | undefined; date?: string | undefined; limit?: number | undefined; offset?: number | undefined }) =>
    request<{ total: number; items: readonly (HistoryImage & HistoryFile)[] }>(`/agent/history/media${historyQuery(params)}`, { cache: 'no-store' }),
  historyDates: (params: { task_id?: string | undefined; month?: string | undefined }) =>
    request<HistoryDates>(`/agent/history/dates${historyQuery(params)}`, { cache: 'no-store' }),
  rewind: (taskId: string, turn: number) => post<{ turn: number; prompt: string; undone_turns: number[] }>(`${task(taskId)}/rewind`, { turn }),
  interject: (taskId: string, text: string) => post<{ seq: number }>(`${task(taskId)}/interjections`, { text }),
  skillDraft: (taskId: string, input: SkillDraftInput) => post<SkillDraft>(`${task(taskId)}/skill-draft`, input),
  sessionPrograms: (taskId: string) => request<{ status: string; turns: SessionTurn[] }>(`${task(taskId)}/programs`, { cache: 'no-store' }),
  createWorkflowDraft: (taskId: string) => post<WorkflowDraft>(`${task(taskId)}/workflow-drafts`, {}),
  workflowDrafts: async () => (await request<{ drafts: WorkflowDraftSummary[] }>('/agent/workflow-drafts', { cache: 'no-store' })).drafts,
  workflowDraft: (id: string) => request<WorkflowDraftView>(`/agent/workflow-drafts/${encodeURIComponent(id)}`, { cache: 'no-store' }),
  workflowDraftChat: async (id: string) => (await post<{ task_id: string }>(`/agent/workflow-drafts/${encodeURIComponent(id)}/chat`, {})).task_id,
  saveSkill: (taskId: string, draft: SkillDraft, overwrite = false) => post<{ name: string; path: string }>(`${task(taskId)}/skills`, { ...draft, overwrite }),
  notes: (workspace: string) => request<ProjectNotes>(`/agent/notes?workspace=${encodeURIComponent(workspace)}`),
  saveNotes: (workspace: string, content: string) => put<ProjectNotes>('/agent/notes', { workspace, content }),
  addNote: (workspace: string, note: string) => post<ProjectNotes>('/agent/notes', { workspace, note }),
  skillPackages: () => request<{ packages: SkillPackage[] }>('/agent/skill-packages'),
  installPackage: (path: string) => post<{ packages: SkillPackage[] }>('/agent/skill-packages', { path }),
  connectRemotePackage: (url: string, token: string) => post<{ packages: SkillPackage[] }>('/agent/skill-packages/remote', { url, token }),
  pluginSession: <T>(id: string, payload: unknown) => post<T>(`/agent/skill-packages/${encodeURIComponent(id)}/session`, payload),
  pluginService: <T>(id: string, payload: unknown) => post<T>(`/agent/skill-packages/${encodeURIComponent(id)}/service`, payload),
  reloadPackage: (id: string) => post<{ packages: SkillPackage[] }>(`/agent/skill-packages/${encodeURIComponent(id)}/reload`, {}),
  removePackage: (id: string) => request<{ packages: SkillPackage[] }>(`/agent/skill-packages/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  setPackageEnabled: (id: string, enabled: boolean) => post<{ packages: SkillPackage[] }>(`/agent/skill-packages/${encodeURIComponent(id)}/enabled`, { enabled }),
  skillTool: <T>(id: string, name: string, payload: unknown) => post<T>(`/agent/skill-packages/${encodeURIComponent(id)}/tools/${encodeURIComponent(name)}`, payload),
  info: () => request<AgentInfo>('/agent/info'),
  listTasks: async (limit = 50) => (await request<{ tasks: Task[] }>(`/agent/tasks?limit=${limit}`)).tasks,
  projects: async () => (await request<{projects: Project[]}>('/agent/workspaces')).projects,
  addProject: (path: string, title?: string) => post<Project>('/agent/workspaces', {path, title}),
  renameProject: (path: string, title: string) => patch('/agent/workspaces', {path, title}),
  removeProject: (path: string) => request('/agent/workspaces', {method: 'DELETE', headers: {'Content-Type':'application/json'}, body: JSON.stringify({path})}),
  updateSession: (id: string, payload: {title?: string; pinned?: boolean; archived?: boolean}) => patch(`/agent/sessions/${encodeURIComponent(id)}`, payload),
  deleteSession: (id: string) => request<{deleted: string[]}>(`/agent/sessions/${encodeURIComponent(id)}`, {method: 'DELETE'}),
  getTask: (id: string) => request<Task>(task(id)),
  updateTask: (id: string, payload: { model?: string | undefined; provider?: string | undefined; reasoning_effort?: string | null | undefined; fast_mode?: boolean | undefined; permission_mode?: PermissionMode | undefined }) =>
    patch<Task>(task(id), payload),
  events: async (id: string) => (await request<{ events: AgentEvent[] }>(`${task(id)}/events`)).events,
  event: (id: string, seq: number) => request<AgentEvent>(`${task(id)}/events/${seq}`, { cache: 'no-store' }),
  contextDebug: (id: string) => request<{ enabled: boolean }>(`${task(id)}/context-debug`, { cache: 'no-store' }),
  setContextDebug: (id: string, enabled: boolean) => put<{ enabled: boolean }>(`${task(id)}/context-debug`, { enabled }),
  requestContexts: (id: string, before?: number, frame?: string) => {
    const query = new URLSearchParams()
    if (before !== undefined) query.set('before', String(before))
    if (frame !== undefined) query.set('frame', frame)
    const search = query.toString()
    return request<{ items: readonly RequestContextMeta[]; has_more: boolean }>(`${task(id)}/request-contexts${search === '' ? '' : `?${search}`}`, { cache: 'no-store' })
  },
  requestContext: (id: string, requestId: number) => request<RequestContext>(`${task(id)}/request-contexts/${requestId}`, { cache: 'no-store' }),
  changes: (id: string, turn: number) => request<ChangesSummary>(`${task(id)}/changes/${turn}`),
  changeDiff: (id: string, turn: number, index: number, path?: string) => request<FileDiff>(`${task(id)}/changes/${turn}/files/${index}${path === undefined ? '' : `?path=${encodeURIComponent(path)}`}`, { cache: 'no-store' }),
  undoChanges: (id: string, turn: number) => post<ChangesSummary>(`${task(id)}/changes/${turn}/undo`, {}),
  saveWorkspaceFile: (id: string, path: string, content: string) =>
    put<{ ok: boolean; path: string; bytes: number; changed: boolean }>(`${task(id)}/workspace-file`, { path, content }),
  readWorkspaceDoc: (id: string, path: string, signal?: AbortSignal) =>
    request<WorkspaceDocSnapshot>(
      `${task(id)}/workspace-doc?${new URLSearchParams({ path })}`,
      { cache: 'no-store', ...(signal ? { signal } : {}) },
    ),
  patchWorkspaceDoc: (
    id: string,
    payload: {
      path: string
      base_version?: string | undefined
      edits?: readonly WorkspaceLineEdit[] | undefined
      content?: string | undefined
      force?: boolean | undefined
    },
  ) => patch<PatchWorkspaceDocResponse>(`${task(id)}/workspace-doc`, payload),
  createSession: async (workspace?: string, kind: 'chat' | 'code' | 'observer' | 'blueprint' = 'code', watchedTaskId?: string) => (
    await post<{ task_id: string }>('/agent/sessions', {
      workspace,
      kind,
      ...(watchedTaskId ? { watched_task_id: watchedTaskId } : {}),
    })
  ).task_id,
  prompt: (id: string, prompt: string, options?: { permission_mode?: PermissionMode | undefined; model?: string | undefined; provider?: string | undefined; reasoning_effort?: string | undefined; fast_mode?: boolean | undefined; content?: readonly unknown[]; requestId?: string }) =>
    post<{ task_id: string }>(`${task(id)}/messages`, { prompt, ...options }),
  cancel: (id: string) => request<unknown>(task(id), { method: 'DELETE' }),
  frames: (id: string) => request<{ frames: readonly FrameSummary[] }>(`${task(id)}/frames`, { cache: 'no-store' }),
  frame: (id: string, frameId: string) => request<FrameDetail>(`${task(id)}/frames/${encodeURIComponent(frameId)}`, { cache: 'no-store' }),
  getSettings: () => request<SettingsData>('/agent/settings/data'),
  saveSettings: (payload: SaveSettingsInput) => put<SettingsData>('/agent/settings/data', payload),
  probeImage: (payload: { revision: string; provider: string; model: string }) => post<{ probe: Record<string, unknown>; settings: SettingsData }>('/agent/settings/probe-image', payload),
  discoverModels: (input: { id: string; url: string; api_key?: string }) =>
    post<{ models: string[] }>('/agent/settings/discover', input),
  getPlugins: () => request<PluginsSnapshot>('/agent/plugins'),
  files: (query: string) => request<{ files: readonly { path: string; kind: 'file' | 'dir' }[] }>(`/agent/workspace/files?q=${encodeURIComponent(query)}`),
  revealOfficeFolder: (path: string) => post<{ ok: boolean; dir: string }>('/agent/office/reveal-folder', { path }),
  uploadAndPrepareOfficeFile: async (file: File): Promise<{
    fileUrl: string
    filename: string
    targetExt: string
    convertedFrom?: string | null
  }> => {
    const res = await fetch(`/agent/office/convert-upload?name=${encodeURIComponent(file.name)}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/octet-stream' },
      body: file,
    })
    const body = await res.json().catch(() => ({}))
    if (!res.ok) {
      const msg = typeof body?.error === 'string' && body.error ? body.error : `转换失败（HTTP ${res.status}）`
      throw new ApiError(msg, res.status, body)
    }
    return body
  },
  recentOfficeDocs: (workspace?: string) =>
    request<{ items: readonly OfficeRecentDoc[] }>(
      `/agent/office/recent-docs${workspace ? `?workspace=${encodeURIComponent(workspace)}` : ''}`,
      { cache: 'no-store' },
    ),
  commands: () => request<{ commands: readonly { name: string; description: string }[] }>('/agent/commands'),
  /** Subscribe to events after `since`; the server replays anything newer first. */
  follow(id: string, since: number, handlers: {
    onEvent: (event: AgentEvent) => void
    onOpen: () => void
    onError: () => void
  }): () => void {
    const source = new EventSource(`${task(id)}/stream?since=${since}`)
    source.addEventListener('session/event', (message) => {
      handlers.onEvent(JSON.parse((message as MessageEvent<string>).data) as AgentEvent)
    })
    source.onopen = handlers.onOpen
    source.onerror = handlers.onError
    return () => { source.close() }
  },
}
