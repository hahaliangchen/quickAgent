---
name: quickagent-control
description: >-
  Delegate coding, research, PPT/Design/Office Studio, DB, or SSH tasks to the user's
  locally running QuickAgent desktop app via the `quickagent` MCP server, using any AI
  model configured inside QuickAgent while streaming live progress in QuickAgent's UI.
---

# QuickAgent Control Workflow

Use the `quickagent` MCP server tools whenever the user asks Antigravity to delegate work
to **QuickAgent** (or to a model configured inside QuickAgent such as `gpt-6.3-astra`,
`gpt-6.2-sol`, `deepseek-flash`, etc., or to QuickAgent's built-in Office/PPT/Design/DB/SSH
studios).

## Available MCP Tools

- `qa_status` — Verify the local QuickAgent desktop app is running and see its default model,
  registered workspaces, and recent tasks.
- `qa_list_models` — List all providers, models, supported `reasoning_efforts`, and default
  model currently configured in QuickAgent.
- `qa_start_task` — Create a new session in QuickAgent (`kind`: `"code"` or `"chat"`) in the
  target `workspace` and send the task `prompt`. Supports `attachments` (local image/PDF/file
  paths uploaded natively as multimodal attachments), `provider`, `model`, `reasoning_effort`,
  `permission_mode` (`"ask"`, `"auto_review"`, `"full_access"`), and
  optional `wait=true`.
- `qa_get_task` — Poll or long-poll (`wait_seconds` up to 300) a task for status, plan,
  recent tool calls, `pending_approvals`, `pending_question`, `latest_reply`, and file
  `changes`.
- `qa_followup` — Continue an existing idle QuickAgent session with a follow-up turn (supports
  `attachments` for sending additional images/files).
- `qa_interject` — Steer a currently running QuickAgent task mid-turn without cancelling it
  (supports `attachments`).
- `qa_approve` — Approve (`"allow"` / `"allow_project"`) or `"deny"` a pending tool call
  identified by `call_id`.
- `qa_cancel` — Stop a currently running QuickAgent task.
- `qa_list_studio_tools` — List QuickAgent's native built-in Studio tools (`design`, `word`,
  `excel`, `pdf`, `ppt`) and inspect their parameter schemas without consuming any QuickAgent
  LLM quota.
- `qa_call_studio_tool` — Directly invoke any native QuickAgent Studio tool (`design__*`
  including Mini-Blender procedural 3D modeling `design__model3d_init/add/modify/scene/export_obj`,
  painting `design__paint_region/draw_structure/paint_stroke/record_step/focus_view/export_png`,
  plus `word__*`, `excel__*`, `pdf__*`, `ppt__*`) with live desktop canvas sync and ZERO
  QuickAgent LLM quota usage. Omit `workspace` to save into QuickAgent's `chat-assets` folder,
  and call `design__focus_view` once after `init`/`create_document` so QuickAgent's Design
  Studio opens and live-tracks every step!
- `qa_ext_open_session` / `qa_ext_contracts` / `qa_ext_run_js` / `qa_ext_finish_turn` / `qa_ext_wait_input` —
  **External-Brain Bidirectional Bridge (ZERO QuickAgent main-LLM quota)**: mount Antigravity
  itself as a live QuickAgent sidebar session (`provider="external"`), execute incremental
  Context-as-Code `run_js` programs directly inside QuickAgent's Rust JS VM (`io`, `code_index`,
  `blueprint`, `BP.*`, `studio3d`, `headless_ui`, `git`, `process`, ...), trigger QuickAgent's
  `Blueprint Archivist` and `Blueprint Observer` on `qa_ext_finish_turn`, and long-poll
  `qa_ext_wait_input` to receive user follow-ups, mid-turn interjections, or Observer Goal
  autonomous next-turn instructions (`source="observer_goal"`).

## Standard Delegation Procedure

1. **Confirm connectivity & model choice**:
   - Call `qa_list_models` when the user refers to a model informally (e.g. "用 Astra 深度思考"
     or "用我 QuickAgent 里选的模型") so you pass exact `provider` / `model` /
     `reasoning_effort` values — or omit them to use QuickAgent's active default model.
2. **Choose workspace & permission mode carefully**:
   - Always pass the exact absolute `workspace` path for coding tasks (`kind="code"`).
   - Default to `permission_mode="auto_review"` for normal coding tasks, `"ask"`
     when every command needs manual review, and `"full_access"` when the user explicitly requests it.
3. **Avoid concurrent edit conflicts**:
   - While QuickAgent is running a write task in a workspace, do **not** edit the same files
     from Antigravity until QuickAgent finishes or is cancelled.
4. **Wait & handle approvals cleanly**:
   - For short tasks, pass `wait=true` (`timeout_seconds=120`) on `qa_start_task`, or launch
     with `wait=false` and follow with `qa_get_task(task_id=..., wait_seconds=90)`.
   - If `effective_state == "awaiting_approval"`, inspect `pending_approvals` carefully:
     approve safe workspace operations if the user already authorized the task, or ask the
     user before approving destructive or out-of-workspace actions.
   - If `pending_question` is present, surface the question to the user (or answer it via
     `qa_followup` if the user already specified the preference).
5. **Review & report results**:
   - Summarize QuickAgent's `latest_reply`, `changes` (modified files), and `task_id` so the
     user can inspect the full transcript/flowchart directly in their QuickAgent window.
