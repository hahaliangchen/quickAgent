#!/usr/bin/env python3
"""QuickAgent Stdio MCP Server.

Exposes the locally running QuickAgent desktop instance's HTTP control API as
standard MCP (Model Context Protocol) JSON-RPC 2.0 tools over stdio so
Antigravity (or any MCP client) can discover QuickAgent's configured models,
dispatch coding/chat/studio tasks to a QuickAgent-selected model, monitor
progress, steer mid-turn, approve tool calls, and collect final results.

Zero third-party dependencies (Python 3.9+ stdlib only); works on Linux,
Windows, and macOS.
"""

from __future__ import annotations

import http.client
import json
import os
import platform
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

SERVER_NAME = "quickagent"
SERVER_VERSION = "0.1.0"
DEFAULT_PROTOCOL_VERSION = "2024-11-05"
TERMINAL_STATUSES = {"completed", "failed", "cancelled", "max_steps", "interrupted"}
INITIAL_EVENTS_LIMIT = 240

# Bypass system HTTP(S) proxies for local loopback calls.
_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
_KEEPALIVE_LOCK = threading.Lock()
_KEEPALIVE_CONNS: Dict[Tuple[str, int], http.client.HTTPConnection] = {}


# ---------------------------------------------------------------------------
# Cross-platform QuickAgent endpoint discovery
# ---------------------------------------------------------------------------

def _default_data_dir() -> Path:
    system = platform.system().lower()
    if system == "windows":
        appdata = os.environ.get("APPDATA", "").strip()
        if appdata:
            return Path(appdata) / "com.grow.agent"
        profile = os.environ.get("USERPROFILE", "").strip()
        if profile:
            return Path(profile) / "AppData" / "Roaming" / "com.grow.agent"
    elif system == "darwin":
        home = os.environ.get("HOME", "").strip()
        if home:
            return Path(home) / "Library" / "Application Support" / "com.grow.agent"
    else:
        xdg = os.environ.get("XDG_DATA_HOME", "").strip()
        if xdg:
            return Path(xdg) / "com.grow.agent"
        home = os.environ.get("HOME", "").strip()
        if home:
            return Path(home) / ".local" / "share" / "com.grow.agent"
    return Path.home() / ".local" / "share" / "com.grow.agent"


def _candidate_port_files() -> List[Path]:
    candidates: List[Path] = []
    env_dir = os.environ.get("QUICKAGENT_DATA_DIR", "").strip()
    if env_dir:
        candidates.append(Path(env_dir) / "runtime-port.json")

    default_dir = _default_data_dir()
    pointer = default_dir / "storage-root.json"
    if pointer.is_file():
        try:
            raw = json.loads(pointer.read_text(encoding="utf-8"))
            custom = str(raw.get("data_dir") or "").strip()
            if custom:
                candidates.append(Path(custom) / "runtime-port.json")
        except Exception:
            pass

    candidates.append(default_dir / "runtime-port.json")

    # Deduplicate preserving order
    unique: List[Path] = []
    seen = set()
    for path in candidates:
        key = str(path)
        if key not in seen:
            seen.add(key)
            unique.append(path)
    return unique


def _http_json_keepalive(
    parsed: urllib.parse.ParseResult,
    method: str,
    path: str,
    data: Optional[bytes],
    headers: Dict[str, str],
    timeout: float,
) -> Optional[Tuple[int, Any]]:
    """Reuse a persistent HTTP/1.1 connection for loopback http:// calls to avoid socket/handle churn."""
    if parsed.scheme != "http" or not parsed.hostname:
        return None
    key = (parsed.hostname, parsed.port or 80)
    full_path = (parsed.path.rstrip("/") + path) if parsed.path else path
    req_headers = dict(headers)
    req_headers.setdefault("Connection", "keep-alive")
    with _KEEPALIVE_LOCK:
        for attempt in range(2):
            conn = _KEEPALIVE_CONNS.get(key)
            if conn is None:
                conn = http.client.HTTPConnection(key[0], key[1], timeout=timeout)
                _KEEPALIVE_CONNS[key] = conn
            else:
                conn.timeout = timeout
            try:
                conn.request(method, full_path, body=data, headers=req_headers)
                resp = conn.getresponse()
                raw_bytes = resp.read()
                status = resp.status
                raw = raw_bytes.decode("utf-8", errors="replace")
                try:
                    body = json.loads(raw) if raw.strip() else {}
                except Exception:
                    body = {"error": raw} if status >= 400 else {}
                return status, body
            except (http.client.HTTPException, OSError):
                try:
                    conn.close()
                except Exception:
                    pass
                _KEEPALIVE_CONNS.pop(key, None)
                if attempt == 1:
                    raise
    return None


def _http_json(
    base_url: str,
    method: str,
    path: str,
    payload: Optional[Dict[str, Any]] = None,
    timeout: float = 10.0,
) -> Tuple[int, Any]:
    url = base_url.rstrip("/") + path
    data = None
    headers = {"Accept": "application/json"}
    if payload is not None:
        data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        headers["Content-Type"] = "application/json"
    parsed = urllib.parse.urlparse(base_url.rstrip("/"))
    if parsed.scheme == "http" and parsed.hostname in ("127.0.0.1", "localhost", "::1"):
        res = _http_json_keepalive(parsed, method, path, data, headers, timeout)
        if res is not None:
            return res
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            return resp.status, json.loads(raw) if raw.strip() else {}
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        try:
            body = json.loads(raw) if raw.strip() else {"error": str(exc)}
        except Exception:
            body = {"error": raw or str(exc)}
        return exc.code, body


def _probe_agent_info(base_url: str) -> Optional[Dict[str, Any]]:
    try:
        status, body = _http_json(base_url, "GET", "/agent/info", timeout=1.5)
        if status == 200 and isinstance(body, dict) and body.get("ready") is not None:
            return body
    except Exception:
        return None
    return None


def _upload_attachment_binary(base_url: str, task_id: str, file_path: str, timeout: float = 30.0) -> str:
    p = Path(file_path).expanduser()
    if not p.is_file():
        raise FileNotFoundError(f"attachment file not found: {file_path}")
    data = p.read_bytes()
    q_id = urllib.parse.quote(task_id, safe="")
    q_name = urllib.parse.quote(p.name or "attachment", safe="")
    url = f"{base_url.rstrip('/')}/api/session/uploadFileBinary?sessionId={q_id}&name={q_name}"
    req = urllib.request.Request(
        url,
        data=data,
        headers={
            "Accept": "application/json",
            "Content-Type": "application/octet-stream",
        },
        method="POST",
    )
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            body = json.loads(raw) if raw.strip() else {}
            status = resp.status
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"uploadFileBinary HTTP {exc.code}: {raw or exc}") from exc
    if status < 200 or status >= 300 or body.get("ok") is not True:
        err = body.get("error")
        msg = err.get("message") if isinstance(err, dict) else (err or f"HTTP {status}")
        raise RuntimeError(f"failed to upload attachment {p.name}: {msg}")
    receipt_id = ((body.get("value") or {}).get("receiptId") or "").strip()
    if not receipt_id:
        raise RuntimeError(f"uploadFileBinary missing receiptId for {p.name}")
    return receipt_id


def _prepare_attachment_content(base_url: str, task_id: str, raw_paths: Any) -> List[Dict[str, Any]]:
    if not raw_paths:
        return []
    if not isinstance(raw_paths, list):
        raise ValueError("attachments must be an array of local file paths")
    if len(raw_paths) > 20:
        raise ValueError("at most 20 attachments are supported per message")
    content: List[Dict[str, Any]] = []
    for item in raw_paths:
        path_str = str(item or "").strip()
        if not path_str:
            continue
        receipt = _upload_attachment_binary(base_url, task_id, path_str)
        content.append({"type": "file", "receiptId": receipt})
    return content


def _linux_proc_fallback_urls() -> List[str]:
    """Best-effort Linux fallback for QuickAgent instances started before runtime-port.json existed."""
    if platform.system().lower() != "linux":
        return []
    proc = Path("/proc")
    if not proc.is_dir():
        return []

    # Step 1: Collect socket inodes owned by running quickagent-iced GUI processes.
    target_inodes = set()
    for entry in proc.iterdir():
        if not entry.name.isdigit():
            continue
        try:
            cmdline = (entry / "cmdline").read_bytes().decode("utf-8", errors="ignore")
        except Exception:
            continue
        if "quickagent-iced" not in cmdline or "--headless" in cmdline:
            continue
        fd_dir = entry / "fd"
        try:
            for fd in fd_dir.iterdir():
                try:
                    link = os.readlink(fd)
                    if link.startswith("socket:[") and link.endswith("]"):
                        target_inodes.add(link[8:-1])
                except Exception:
                    continue
        except Exception:
            continue

    if not target_inodes:
        return []

    # Step 2: Match LISTEN loopback sockets in /proc/net/tcp.
    ports: List[int] = []
    tcp_path = proc / "net" / "tcp"
    try:
        lines = tcp_path.read_text(encoding="utf-8", errors="ignore").splitlines()[1:]
        for line in lines:
            parts = line.split()
            if len(parts) < 10:
                continue
            local_addr, state, inode = parts[1], parts[3], parts[9]
            if state != "0A" or inode not in target_inodes:
                continue
            ip_hex, port_hex = local_addr.split(":", 1)
            if ip_hex.upper() in ("0100007F", "00000000"):
                port = int(port_hex, 16)
                if port > 0 and port not in ports:
                    ports.append(port)
    except Exception:
        return []

    return [f"http://127.0.0.1:{p}" for p in ports]


def discover_quickagent() -> Tuple[str, Dict[str, Any]]:
    """Locate a running QuickAgent desktop instance and return (base_url, info)."""
    tried: List[str] = []

    env_url = os.environ.get("QUICKAGENT_URL", "").strip().rstrip("/")
    if env_url:
        tried.append(f"QUICKAGENT_URL={env_url}")
        info = _probe_agent_info(env_url)
        if info is not None:
            return env_url, info

    for port_file in _candidate_port_files():
        if not port_file.is_file():
            continue
        try:
            data = json.loads(port_file.read_text(encoding="utf-8"))
            url = str(data.get("base_url") or "").strip().rstrip("/")
            if not url and data.get("port"):
                url = f"http://127.0.0.1:{int(data['port'])}"
            if url:
                tried.append(f"{port_file}->{url}")
                info = _probe_agent_info(url)
                if info is not None:
                    return url, info
        except Exception:
            continue

    for url in _linux_proc_fallback_urls():
        tried.append(f"proc->{url}")
        info = _probe_agent_info(url)
        if info is not None:
            return url, info

    hint = "; ".join(tried) if tried else "no runtime-port.json or running quickagent-iced found"
    raise RuntimeError(
        "未发现正在运行的 QuickAgent 桌面端实例。"
        "请先启动 QuickAgent 桌面端（或设置 QUICKAGENT_URL 环境变量）。"
        f" [probed: {hint}]"
    )


def _api(
    base_url: str,
    method: str,
    path: str,
    payload: Optional[Dict[str, Any]] = None,
    timeout: float = 15.0,
) -> Any:
    status, body = _http_json(base_url, method, path, payload=payload, timeout=timeout)
    if status >= 400:
        err = body.get("error") if isinstance(body, dict) else str(body)
        raise RuntimeError(f"QuickAgent HTTP {status} ({method} {path}): {err}")
    return body


# ---------------------------------------------------------------------------
# Event parsing & task summarization
# ---------------------------------------------------------------------------

def _extract_message_text(data: Dict[str, Any]) -> str:
    msg = data.get("message")
    if isinstance(msg, dict):
        content = msg.get("content")
        if isinstance(content, str) and content.strip():
            return content
        if isinstance(content, list):
            chunks: List[str] = []
            for part in content:
                if not isinstance(part, dict):
                    continue
                if part.get("type") in ("text", "output_text", None):
                    t = part.get("text")
                    if isinstance(t, str) and t:
                        chunks.append(t)
            if chunks:
                return "\n".join(chunks)
    for key in ("text", "content"):
        val = data.get(key)
        if isinstance(val, str) and val.strip():
            return val
    return ""


def _extract_error_text(data: Dict[str, Any]) -> str:
    reason = data.get("reason")
    if isinstance(reason, dict):
        err = reason.get("error")
        if isinstance(err, dict) and isinstance(err.get("message"), str):
            return err["message"].strip()
        if isinstance(err, str) and err.strip():
            return err.strip()
        if isinstance(reason.get("message"), str) and reason["message"].strip():
            return reason["message"].strip()
    err = data.get("error")
    if isinstance(err, dict) and isinstance(err.get("message"), str):
        return err["message"].strip()
    if isinstance(err, str) and err.strip():
        return err.strip()
    msg = data.get("message")
    if isinstance(msg, str) and msg.strip():
        return msg.strip()
    return ""


class _TaskEventAccumulator:
    """Incrementally folds task events using `after_seq` so polling never re-scans SQLite."""

    def __init__(self) -> None:
        self.reset()

    def reset(self) -> None:
        self.high_water: Optional[int] = None
        self.decided_calls: set[str] = set()
        self.pending_approvals_by_id: Dict[str, Dict[str, Any]] = {}
        self.pending_approval_order: List[str] = []
        self.latest_turn: int = 0
        self.latest_plan: List[Dict[str, Any]] = []
        self.recent_tools: List[Dict[str, Any]] = []
        self.tool_call_count: int = 0
        self.assistant_messages: List[Tuple[int, str]] = []
        self.streaming_chunks: List[str] = []
        self.latest_error: str = ""
        self.pending_question: Optional[Dict[str, Any]] = None

    def apply_page(self, events_page: Any) -> None:
        if not isinstance(events_page, dict):
            return
        if events_page.get("reset"):
            self.reset()
        events: List[Dict[str, Any]] = events_page.get("events", []) or []
        hw = events_page.get("high_water")
        if isinstance(hw, int) and (self.high_water is None or hw > self.high_water):
            self.high_water = hw

        for ev in events:
            if not isinstance(ev, dict):
                continue
            seq = ev.get("seq")
            if isinstance(seq, int):
                if self.high_water is None or seq > self.high_water:
                    self.high_water = seq
            etype = str(ev.get("type") or "")
            data = ev.get("data")
            if not isinstance(data, dict):
                data = {}
            turn = data.get("turn")
            if isinstance(turn, int) and turn > self.latest_turn:
                self.latest_turn = turn

            if etype == "approval/decision":
                cid = data.get("call_id")
                if isinstance(cid, str) and cid:
                    self.decided_calls.add(cid)
                    self.pending_approvals_by_id.pop(cid, None)
            elif etype == "turn/start":
                self.latest_plan = []
                self.streaming_chunks = []
                self.pending_question = None
                self.latest_error = ""
            elif etype in ("plan/updated", "task/plan"):
                steps = data.get("steps")
                if not isinstance(steps, list) and isinstance(data.get("plan"), dict):
                    steps = data["plan"].get("steps")
                if isinstance(steps, list):
                    self.latest_plan = [
                        {
                            "title": s.get("title") or s.get("step") or s.get("label") or "",
                            "status": s.get("status") or "pending",
                            **({"note": s["note"]} if s.get("note") else {}),
                        }
                        for s in steps
                        if isinstance(s, dict)
                    ]
            elif etype == "approval/request":
                cid = data.get("call_id")
                if isinstance(cid, str) and cid and cid not in self.decided_calls:
                    raw_args = data.get("arguments") or ""
                    summary = raw_args[:240] if isinstance(raw_args, str) else str(raw_args)[:240]
                    if isinstance(raw_args, str) and raw_args.strip().startswith("{"):
                        try:
                            parsed = json.loads(raw_args)
                            for k in ("cmd", "command", "program", "path", "url"):
                                if isinstance(parsed.get(k), str) and parsed[k].strip():
                                    summary = parsed[k].strip()
                                    break
                        except Exception:
                            pass
                    if cid not in self.pending_approvals_by_id:
                        self.pending_approval_order.append(cid)
                    self.pending_approvals_by_id[cid] = {
                        "call_id": cid,
                        "tool": data.get("tool") or "tool",
                        "summary": summary,
                        "review_reason": data.get("review_reason") or "",
                        "outside_paths": data.get("outside_paths") or [],
                        "outside_write": bool(data.get("outside_write")),
                        "allow_project": isinstance(data.get("project"), str),
                    }
            elif etype in ("tool/call", "tool_call", "call/start"):
                name = data.get("tool") or data.get("name") or (data.get("call") or {}).get("name") or "tool"
                self.tool_call_count += 1
                self.recent_tools.append({"seq": seq, "turn": self.latest_turn, "tool": name})
                if len(self.recent_tools) > 30:
                    self.recent_tools = self.recent_tools[-15:]
            elif etype == "assistant/delta":
                if data.get("reset"):
                    self.streaming_chunks = []
                delta_text = data.get("text") or data.get("content") or data.get("delta")
                if isinstance(delta_text, str) and delta_text:
                    self.streaming_chunks.append(delta_text)
            elif etype in ("assistant", "assistant/message"):
                text = _extract_message_text(data)
                if text.strip():
                    self.assistant_messages.append((self.latest_turn, text))
                    if len(self.assistant_messages) > 20:
                        self.assistant_messages = self.assistant_messages[-10:]
                    self.streaming_chunks = []
                uq = data.get("user_question")
                if isinstance(uq, dict) and uq.get("options"):
                    self.pending_question = uq
            elif etype in ("turn/end", "task/error", "error"):
                err = _extract_error_text(data)
                if err:
                    self.latest_error = err

    def pending_approvals(self) -> List[Dict[str, Any]]:
        return [
            self.pending_approvals_by_id[cid]
            for cid in self.pending_approval_order
            if cid in self.pending_approvals_by_id and cid not in self.decided_calls
        ]


def _summarize_task(
    base_url: str,
    task_id: str,
    include_changes: bool = True,
    max_reply_chars: int = 12000,
    acc: Optional[_TaskEventAccumulator] = None,
) -> Dict[str, Any]:
    encoded_id = urllib.parse.quote(task_id, safe="")
    task = _api(base_url, "GET", f"/agent/tasks/{encoded_id}")
    if acc is None:
        acc = _TaskEventAccumulator()
    if acc.high_water is not None:
        events_path = f"/agent/tasks/{encoded_id}/events?after_seq={acc.high_water}"
    else:
        events_path = f"/agent/tasks/{encoded_id}/events?limit={INITIAL_EVENTS_LIMIT}"
    events_page = _api(base_url, "GET", events_path)
    acc.apply_page(events_page)

    pending_approvals = acc.pending_approvals()
    latest_turn = acc.latest_turn
    status = str(task.get("status") or "unknown")
    effective_state = status
    if status == "running" and pending_approvals:
        effective_state = "awaiting_approval"

    # Latest assistant text (for current turn, or latest overall).
    latest_reply = ""
    if acc.assistant_messages:
        turn_msgs = [txt for t, txt in acc.assistant_messages if t == latest_turn]
        latest_reply = "\n\n".join(turn_msgs) if turn_msgs else acc.assistant_messages[-1][1]
    elif acc.streaming_chunks:
        latest_reply = "".join(acc.streaming_chunks)

    truncated = False
    if len(latest_reply) > max_reply_chars:
        latest_reply = latest_reply[:max_reply_chars] + "\n...[truncated]"
        truncated = True

    changes_summary: Optional[Any] = None
    if include_changes and latest_turn > 0 and status in TERMINAL_STATUSES:
        try:
            changes = _api(base_url, "GET", f"/agent/tasks/{encoded_id}/changes/{latest_turn}", timeout=5.0)
            if isinstance(changes, dict):
                files = changes.get("files") or []
                changes_summary = {
                    "turn": latest_turn,
                    "file_count": len(files) if isinstance(files, list) else 0,
                    "files": [
                        {
                            "path": f.get("path"),
                            "status": f.get("status") or f.get("kind"),
                            "added": f.get("added") or f.get("insertions"),
                            "deleted": f.get("deleted") or f.get("deletions"),
                        }
                        for f in (files[:40] if isinstance(files, list) else [])
                        if isinstance(f, dict)
                    ],
                }
        except Exception:
            changes_summary = None

    return {
        "task_id": task_id,
        "status": status,
        "effective_state": effective_state,
        "turn": latest_turn,
        "model": task.get("model"),
        "provider": task.get("provider_name") or task.get("provider"),
        "reasoning_effort": task.get("reasoning_effort"),
        "permission_mode": task.get("permission_mode"),
        "workspace": task.get("workspace"),
        "prompt": task.get("prompt"),
        "plan": acc.latest_plan,
        "recent_tools": acc.recent_tools[-15:],
        "tool_call_count": acc.tool_call_count,
        "pending_approvals": pending_approvals,
        "pending_question": acc.pending_question,
        "error": acc.latest_error or None,
        "latest_reply": latest_reply,
        "reply_truncated": truncated,
        "changes": changes_summary,
    }


def _wait_for_task(
    base_url: str,
    task_id: str,
    timeout_seconds: float,
    poll_interval: float = 1.5,
) -> Dict[str, Any]:
    deadline = time.monotonic() + max(0.0, timeout_seconds)
    acc = _TaskEventAccumulator()
    while True:
        summary = _summarize_task(base_url, task_id, include_changes=True, acc=acc)
        if summary["status"] in TERMINAL_STATUSES:
            return summary
        if summary["pending_approvals"] or summary["pending_question"]:
            return summary
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            summary["wait_timed_out"] = True
            return summary
        time.sleep(min(poll_interval, remaining))


# ---------------------------------------------------------------------------
# Tool definitions & handlers
# ---------------------------------------------------------------------------

TOOLS: List[Dict[str, Any]] = [
    {
        "name": "qa_status",
        "description": (
            "Check connectivity to the locally running QuickAgent desktop app and inspect its "
            "default model, registered workspaces, and recent/running tasks."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_limit": {
                    "type": "integer",
                    "description": "Maximum number of recent tasks to return (default 15, max 50).",
                    "default": 15,
                }
            },
        },
    },
    {
        "name": "qa_list_models",
        "description": (
            "List all AI providers and models configured in QuickAgent, including the current "
            "default provider/model/reasoning_effort and each model's supported reasoning_efforts "
            "and pricing metadata."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {},
        },
    },
    {
        "name": "qa_start_task",
        "description": (
            "Create a new session in QuickAgent and start a task using QuickAgent's configured AI "
            "model (visible live inside the QuickAgent desktop window). Supports specifying "
            "workspace, provider, model, reasoning_effort, permission_mode, and optional wait."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": {
                    "type": "string",
                    "description": "The instruction / task prompt to send to QuickAgent.",
                },
                "attachments": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": (
                        "Optional list of absolute local image/file paths to upload natively as "
                        "multimodal attachments to QuickAgent (up to 20 files, e.g. PNG/JPG/PDF)."
                    ),
                },
                "workspace": {
                    "type": "string",
                    "description": (
                        "Absolute path to the target project directory. Optional; defaults to "
                        "QuickAgent's current workspace."
                    ),
                },
                "kind": {
                    "type": "string",
                    "enum": ["code", "chat"],
                    "description": "Session kind: 'code' (project workspace) or 'chat' (general chat). Default 'code'.",
                    "default": "code",
                },
                "provider": {
                    "type": "string",
                    "description": "Optional QuickAgent provider name (from qa_list_models). Omit to use QuickAgent default.",
                },
                "model": {
                    "type": "string",
                    "description": "Optional QuickAgent model ID/alias (from qa_list_models). Omit to use QuickAgent default.",
                },
                "reasoning_effort": {
                    "type": "string",
                    "description": "Optional reasoning effort level supported by the model (e.g. 'low', 'medium', 'high', 'xhigh', 'max').",
                },
                "permission_mode": {
                    "type": "string",
                    "enum": ["ask", "auto_review", "full_access"],
                    "description": (
                        "Permission level for QuickAgent tool execution: 'ask' (执行前询问), "
                        "'auto_review' (自动审批, default), or 'full_access' (完全权限)."
                    ),
                    "default": "auto_review",
                },
                "wait": {
                    "type": "boolean",
                    "description": "If true, block until the task finishes, fails, or needs approval (up to timeout_seconds). Default false.",
                    "default": False,
                },
                "timeout_seconds": {
                    "type": "number",
                    "description": "Max seconds to wait when wait=true (default 120, max 600).",
                    "default": 120,
                },
            },
            "required": ["prompt"],
        },
    },
    {
        "name": "qa_get_task",
        "description": (
            "Inspect a QuickAgent task's status, plan, recent tool calls, pending approvals, "
            "latest assistant reply, and workspace file changes. Optionally long-poll with wait_seconds."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "The QuickAgent task_id (e.g. 'task_...').",
                },
                "wait_seconds": {
                    "type": "number",
                    "description": "Optional seconds to wait for completion or pending approval (0-300, default 0).",
                    "default": 0,
                },
                "max_reply_chars": {
                    "type": "integer",
                    "description": "Maximum characters of latest_reply to return (default 12000).",
                    "default": 12000,
                },
            },
            "required": ["task_id"],
        },
    },
    {
        "name": "qa_followup",
        "description": (
            "Send a follow-up message to an existing idle QuickAgent session (after a turn finished), "
            "optionally overriding provider/model/reasoning_effort/permission_mode."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "Existing QuickAgent task_id.",
                },
                "prompt": {
                    "type": "string",
                    "description": "Follow-up prompt to send.",
                },
                "attachments": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Optional list of absolute local image/file paths to attach.",
                },
                "provider": {"type": "string"},
                "model": {"type": "string"},
                "reasoning_effort": {"type": "string"},
                "permission_mode": {
                    "type": "string",
                    "enum": ["ask", "auto_review", "full_access"],
                },
                "wait": {
                    "type": "boolean",
                    "default": False,
                },
                "timeout_seconds": {
                    "type": "number",
                    "default": 120,
                },
            },
            "required": ["task_id", "prompt"],
        },
    },
    {
        "name": "qa_interject",
        "description": (
            "Send a mid-turn interjection to steer a currently running QuickAgent task without "
            "cancelling it."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "Running QuickAgent task_id.",
                },
                "text": {
                    "type": "string",
                    "description": "Guidance / correction text to inject into the active turn.",
                },
                "attachments": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Optional list of absolute local image/file paths to attach.",
                },
            },
            "required": ["task_id", "text"],
        },
    },
    {
        "name": "qa_approve",
        "description": (
            "Approve or deny a pending tool call in a QuickAgent task that is awaiting_approval."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "QuickAgent task_id.",
                },
                "call_id": {
                    "type": "string",
                    "description": "Pending approval call_id from qa_get_task.",
                },
                "decision": {
                    "type": "string",
                    "enum": ["allow", "allow_project", "deny"],
                    "description": "'allow' (once), 'allow_project' (trust for workspace), or 'deny'.",
                    "default": "allow",
                },
            },
            "required": ["task_id", "call_id"],
        },
    },
    {
        "name": "qa_cancel",
        "description": "Stop / cancel a currently running QuickAgent task.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "QuickAgent task_id to cancel.",
                }
            },
            "required": ["task_id"],
        },
    },
    {
        "name": "qa_list_studio_tools",
        "description": (
            "List QuickAgent's native built-in Studio tools (design, studio3d, word, excel, pdf, ppt) "
            "available for direct zero-LLM-quota execution via qa_call_studio_tool, along with the "
            "default chat-assets workspace path. Pass 'tool' (substring filter, e.g. 'design__model3d') "
            "or compact=false to inspect full parameter schemas."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "plugin": {
                    "type": "string",
                    "enum": ["design", "studio3d", "word", "excel", "pdf", "ppt"],
                    "description": "Optional studio plugin filter. Omit to list all enabled studio plugins.",
                },
                "tool": {
                    "type": "string",
                    "description": "Optional substring filter on tool name (e.g. 'design__model3d' or 'paint').",
                },
                "compact": {
                    "type": "boolean",
                    "description": (
                        "If true, omit full inputSchema for compact browsing. Defaults to true when 'tool' "
                        "is omitted, and false when 'tool' is specified."
                    ),
                },
            },
        },
    },
    {
        "name": "qa_call_studio_tool",
        "description": (
            "Directly invoke a native QuickAgent Studio tool (design__*, studio3d__* live 建模工厂 "
            "scene editor studio3d__get_scene/edit/measure/capture_viewport/save_project/open_project, "
            "plus word__*, excel__*, pdf__*, ppt__*) on the locally running QuickAgent desktop app "
            "with live UI canvas sync and ZERO QuickAgent LLM quota usage. Omit 'workspace' to save into QuickAgent's chat-assets "
            "folder; call design__focus_view once after init/create_document to open and live-track the canvas."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "tool": {
                    "type": "string",
                    "description": "Exact native studio tool name (e.g. 'design__model3d_init', 'design__focus_view').",
                },
                "arguments": {
                    "type": "object",
                    "description": "JSON argument object matching the tool's inputSchema (from qa_list_studio_tools).",
                    "default": {},
                },
                "workspace": {
                    "type": "string",
                    "description": (
                        "Optional absolute workspace directory path. Omit to default to QuickAgent's "
                        "chat-assets folder (automatically listed in Design/Office Studios)."
                    ),
                },
            },
            "required": ["tool"],
        },
    },
    {
        "name": "qa_ext_open_session",
        "description": (
            "Mount an external AI agent (e.g. Antigravity) as a live sidebar session inside "
            "QuickAgent (`provider='external'`) with ZERO QuickAgent main-LLM quota usage. "
            "Initializes turn 1 with QuickAgent's persistent Rust JS VM (`io`, `code_index`, "
            "`blueprint`, `BP.*`, `studio3d`, `headless_ui`, `git`, `process`, ...) and optionally "
            "arms the Blueprint Observer Goal loop so Observer (e.g. DeepSeek) can review each turn "
            "and autonomously dispatch the next turn back to the external agent."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "workspace": {
                    "type": "string",
                    "description": "Absolute project directory path for code sessions. Optional for chat sessions.",
                },
                "prompt": {
                    "type": "string",
                    "description": "Initial user task prompt for turn 1. Omit or leave empty to create an idle external session waiting for inbox input.",
                    "default": "",
                },
                "title": {
                    "type": "string",
                    "description": "Optional display title in QuickAgent's sidebar.",
                },
                "kind": {
                    "type": "string",
                    "enum": ["code", "chat"],
                    "default": "code",
                    "description": "Session kind: 'code' or 'chat'.",
                },
                "model": {
                    "type": "string",
                    "default": "Antigravity",
                    "description": "Display label for the external brain shown in QuickAgent UI (e.g. 'Antigravity').",
                },
                "permission_mode": {
                    "type": "string",
                    "enum": ["read_only", "workspace_write", "ask", "auto_review", "full_access"],
                    "default": "auto_review",
                    "description": "Permission mode enforced when executing host library calls inside the JS VM.",
                },
                "observer_goal": {
                    "type": "string",
                    "description": "Optional autonomous Observer Goal description to immediately arm the Observer review -> auto-continue loop.",
                },
                "observer_max_auto_turns": {
                    "type": "integer",
                    "description": "Optional max autonomous turns for Observer Goal (default 8).",
                },
            },
        },
    },
    {
        "name": "qa_ext_contracts",
        "description": (
            "Inspect QuickAgent's native host library `.d.ts` declarations and method schemas "
            "available inside `qa_ext_run_js` (e.g. `io`, `code_index`, `blueprint`, `studio3d`, "
            "`headless_ui`, `git`, `process`, `plan`, `db`, `ssh`). ZERO QuickAgent LLM quota usage."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "External session task_id returned by qa_ext_open_session.",
                },
                "libraries": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Optional list of library names (e.g. ['io', 'code_index', 'blueprint', 'studio3d']).",
                },
                "methods": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Optional list of qualified method names (e.g. ['io.read', 'blueprint.search']).",
                },
                "overview": {
                    "type": "boolean",
                    "default": False,
                    "description": "If true, return compact library/method overview instead of full .d.ts declarations.",
                },
            },
            "required": ["task_id"],
        },
    },
    {
        "name": "qa_ext_run_js",
        "description": (
            "Execute incremental JavaScript statements inside an external session's persistent "
            "per-turn QuickAgent Rust JS VM (Context-as-Code v2). Calls pre-bound host libraries "
            "(`io`, `git`, `code_index`, `blueprint`, `BP.*`, `studio3d`, `headless_ui`, `process`, ...) "
            "natively, streams tool calls into QuickAgent's sidebar & Flow graph, preserves live VM "
            "variables and `ResourceHandle`s across steps, and returns real output plus any live "
            "mid-turn user/observer interjections. ZERO QuickAgent LLM quota usage."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "External session task_id.",
                },
                "code": {
                    "type": "string",
                    "description": "Pure JavaScript statements to execute inside the live per-turn VM (no markdown fences).",
                },
                "buffers": {
                    "type": "object",
                    "additionalProperties": {"type": "string"},
                    "description": "Optional raw string buffers mounted into `buf.read(id)` for large edits/writes.",
                },
                "progress_note": {
                    "type": "string",
                    "description": "Optional concise 1-sentence progress note displayed above this step.",
                },
            },
            "required": ["task_id", "code"],
        },
    },
    {
        "name": "qa_ext_finish_turn",
        "description": (
            "Seal the active turn of an external session with the final Markdown assistant reply, "
            "destroying the per-turn VM and automatically triggering QuickAgent's Blueprint Archivist "
            "and Blueprint Observer post-turn hooks. Optionally waits for Observer feedback or the "
            "next autonomous/user turn."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "External session task_id.",
                },
                "reply": {
                    "type": "string",
                    "description": "Final Markdown reply for this turn.",
                },
                "force": {
                    "type": "boolean",
                    "default": False,
                    "description": "If false (default), aborts seal and returns pending mid-turn interjections if any arrived.",
                },
                "trigger_archivist": {
                    "type": "boolean",
                    "default": True,
                    "description": "Whether to trigger background Blueprint Archivist after this turn (default true).",
                },
                "trigger_observer": {
                    "type": "boolean",
                    "default": True,
                    "description": "Whether to trigger Blueprint Observer inspection / Goal auto-continue after this turn (default true).",
                },
            },
            "required": ["task_id", "reply"],
        },
    },
    {
        "name": "qa_ext_wait_input",
        "description": (
            "Long-poll an external session's bidirectional inbox for: (1) a new turn dispatched by "
            "the QuickAgent desktop user or by Blueprint Observer's autonomous Goal loop "
            "(`source='observer_goal'`), (2) mid-turn interjections, or (3) a fresh Observer "
            "review/suggestion (`after_observer_seq`). Enables closed-loop Antigravity <-> Observer autonomy."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "External session task_id.",
                },
                "wait_seconds": {
                    "type": "integer",
                    "default": 60,
                    "description": "Max seconds to long-poll (0-120, default 60).",
                },
                "consume": {
                    "type": "boolean",
                    "default": True,
                    "description": "Mark returned inbox turn items as consumed (default true).",
                },
                "after_observer_seq": {
                    "type": "integer",
                    "description": "Optional observer_latest_seq watermark; wakes immediately when Observer publishes a newer review even if Goal auto-continue is off.",
                },
            },
            "required": ["task_id"],
        },
    },
]


def _handle_tool_call(name: str, args: Dict[str, Any]) -> Dict[str, Any]:
    base_url, info = discover_quickagent()

    if name == "qa_status":
        limit = max(1, min(50, int(args.get("task_limit") or 15)))
        workspaces = _api(base_url, "GET", "/agent/workspaces")
        tasks_resp = _api(base_url, "GET", f"/agent/tasks?limit={limit}")
        tasks = tasks_resp.get("tasks", []) if isinstance(tasks_resp, dict) else []
        compact_tasks = [
            {
                "id": t.get("id"),
                "status": t.get("status"),
                "model": t.get("model"),
                "provider": t.get("provider_name") or t.get("provider"),
                "workspace": t.get("workspace"),
                "prompt": (t.get("prompt") or "")[:120],
                "updated_at": t.get("updated_at"),
            }
            for t in tasks
            if isinstance(t, dict)
        ]
        return {
            "connected": True,
            "base_url": base_url,
            "info": info,
            "workspaces": workspaces.get("projects", []) if isinstance(workspaces, dict) else [],
            "recent_tasks": compact_tasks,
        }

    if name == "qa_list_models":
        # Prefer /agent/settings/data for rich provider + reasoning_efforts + pricing info.
        try:
            data = _api(base_url, "GET", "/agent/settings/data")
            providers_out = []
            for p in data.get("providers", []):
                if not isinstance(p, dict):
                    continue
                models_out = []
                caps_map = p.get("model_capabilities") or {}
                efforts_map = p.get("reasoning_efforts") or p.get("reasoningEfforts") or {}
                pricing_map = p.get("model_pricing") or p.get("modelPricing") or {}
                raw_models = p.get("models") or []
                if isinstance(raw_models, dict):
                    raw_items = list(raw_models.items())
                elif isinstance(raw_models, list):
                    raw_items = [
                        (m.get("alias") or m.get("id") or m.get("model"), m)
                        if isinstance(m, dict)
                        else (str(m), m)
                        for m in raw_models
                    ]
                else:
                    raw_items = []
                for alias, m_entry in raw_items:
                    if not alias:
                        continue
                    target = m_entry.get("target") or m_entry.get("model") if isinstance(m_entry, dict) else str(m_entry)
                    cap = (
                        (caps_map.get(alias) if isinstance(caps_map, dict) else None)
                        or (caps_map.get(target) if isinstance(caps_map, dict) else None)
                        or {}
                    )
                    efforts = (
                        (cap.get("reasoning_efforts") if isinstance(cap, dict) else None)
                        or (m_entry.get("reasoning_efforts") if isinstance(m_entry, dict) else None)
                        or (efforts_map.get(alias) if isinstance(efforts_map, dict) else None)
                        or (efforts_map.get(target) if isinstance(efforts_map, dict) else None)
                    )
                    pricing = (
                        (m_entry.get("pricing") if isinstance(m_entry, dict) else None)
                        or (pricing_map.get(alias) if isinstance(pricing_map, dict) else None)
                        or (pricing_map.get(target) if isinstance(pricing_map, dict) else None)
                    )
                    item: Dict[str, Any] = {"id": alias}
                    if target and target != alias:
                        item["target"] = target
                    if efforts:
                        item["reasoning_efforts"] = efforts
                    if isinstance(cap, dict):
                        if cap.get("default_effort"):
                            item["default_effort"] = cap["default_effort"]
                        if cap.get("context_window"):
                            item["context_window"] = cap["context_window"]
                        if cap.get("max_output_tokens"):
                            item["max_output_tokens"] = cap["max_output_tokens"]
                    if pricing:
                        item["pricing"] = pricing
                    models_out.append(item)
                providers_out.append({
                    "id": p.get("id") or p.get("name"),
                    "display_name": p.get("display_name") or p.get("name") or p.get("id"),
                    "api_type": p.get("api_type") or p.get("protocol") or p.get("kind"),
                    "base_url": p.get("base_url") or p.get("url"),
                    "models": models_out,
                })
            return {
                "default_provider": data.get("orchestrator_provider") or data.get("default_provider"),
                "default_model": data.get("orchestrator_model") or data.get("default_model"),
                "default_reasoning_effort": data.get("reasoning_effort") or data.get("orchestrator_reasoning_effort"),
                "fast_mode": bool(data.get("fast_mode")),
                "providers": providers_out,
            }
        except Exception:
            return _api(base_url, "GET", "/agent/models")

    if name == "qa_start_task":
        prompt = str(args.get("prompt") or "").strip()
        if not prompt:
            raise ValueError("prompt must not be empty")
        session_body: Dict[str, Any] = {"kind": str(args.get("kind") or "code")}
        workspace = str(args.get("workspace") or "").strip()
        if workspace:
            session_body["workspace"] = workspace
        created = _api(base_url, "POST", "/agent/sessions", payload=session_body)
        task_id = created.get("task_id")
        if not task_id:
            raise RuntimeError(f"POST /agent/sessions did not return task_id: {created}")

        raw_perm = str(args.get("permission_mode") or "auto_review").strip()
        if raw_perm == "workspace_write":
            raw_perm = "auto_review"
        msg_body: Dict[str, Any] = {
            "prompt": prompt,
            "permission_mode": raw_perm,
        }
        content = _prepare_attachment_content(base_url, task_id, args.get("attachments"))
        if content:
            msg_body["content"] = content
        for key in ("provider", "model", "reasoning_effort"):
            val = str(args.get(key) or "").strip()
            if val:
                msg_body[key] = val

        encoded_id = urllib.parse.quote(task_id, safe="")
        dispatched = _api(base_url, "POST", f"/agent/tasks/{encoded_id}/messages", payload=msg_body)

        if bool(args.get("wait", False)):
            timeout_s = max(1.0, min(600.0, float(args.get("timeout_seconds") or 120.0)))
            return _wait_for_task(base_url, task_id, timeout_seconds=timeout_s)

        return {
            "task_id": task_id,
            "status": dispatched.get("status", "running"),
            "turn": dispatched.get("turn", 1),
            "workspace": workspace or info.get("workspace"),
            "provider": msg_body.get("provider"),
            "model": msg_body.get("model"),
            "reasoning_effort": msg_body.get("reasoning_effort"),
            "permission_mode": msg_body["permission_mode"],
            "hint": "Call qa_get_task(task_id=..., wait_seconds=60) to poll or wait for completion.",
        }

    if name == "qa_get_task":
        task_id = str(args.get("task_id") or "").strip()
        if not task_id:
            raise ValueError("task_id is required")
        wait_s = max(0.0, min(300.0, float(args.get("wait_seconds") or 0.0)))
        max_chars = max(500, min(60000, int(args.get("max_reply_chars") or 12000)))
        if wait_s > 0:
            summary = _wait_for_task(base_url, task_id, timeout_seconds=wait_s)
            if len(summary.get("latest_reply") or "") > max_chars:
                summary["latest_reply"] = summary["latest_reply"][:max_chars] + "\n...[truncated]"
                summary["reply_truncated"] = True
            return summary
        return _summarize_task(base_url, task_id, include_changes=True, max_reply_chars=max_chars)

    if name == "qa_followup":
        task_id = str(args.get("task_id") or "").strip()
        prompt = str(args.get("prompt") or "").strip()
        if not task_id or not prompt:
            raise ValueError("task_id and prompt are required")
        msg_body: Dict[str, Any] = {"prompt": prompt}
        content = _prepare_attachment_content(base_url, task_id, args.get("attachments"))
        if content:
            msg_body["content"] = content
        for key in ("provider", "model", "reasoning_effort", "permission_mode"):
            val = str(args.get(key) or "").strip()
            if val:
                msg_body[key] = val
        encoded_id = urllib.parse.quote(task_id, safe="")
        dispatched = _api(base_url, "POST", f"/agent/tasks/{encoded_id}/messages", payload=msg_body)
        if bool(args.get("wait", False)):
            timeout_s = max(1.0, min(600.0, float(args.get("timeout_seconds") or 120.0)))
            return _wait_for_task(base_url, task_id, timeout_seconds=timeout_s)
        return dispatched

    if name == "qa_interject":
        task_id = str(args.get("task_id") or "").strip()
        text = str(args.get("text") or "").strip()
        if not task_id or not text:
            raise ValueError("task_id and text are required")
        encoded_id = urllib.parse.quote(task_id, safe="")
        interject_body: Dict[str, Any] = {"text": text}
        content = _prepare_attachment_content(base_url, task_id, args.get("attachments"))
        if content:
            interject_body["content"] = content
        return _api(base_url, "POST", f"/agent/tasks/{encoded_id}/interjections", payload=interject_body)

    if name == "qa_approve":
        task_id = str(args.get("task_id") or "").strip()
        call_id = str(args.get("call_id") or "").strip()
        raw_decision = str(args.get("decision") or "once").strip()
        decision_map = {
            "allow": "once",
            "once": "once",
            "allow_session": "session",
            "session": "session",
            "allow_project": "project",
            "project": "project",
            "deny": "deny",
        }
        decision = decision_map.get(raw_decision, raw_decision)
        if not task_id or not call_id:
            raise ValueError("task_id and call_id are required")
        encoded_id = urllib.parse.quote(task_id, safe="")
        return _api(
            base_url,
            "POST",
            f"/agent/tasks/{encoded_id}/approvals",
            payload={"call_id": call_id, "decision": decision},
        )

    if name == "qa_cancel":
        task_id = str(args.get("task_id") or "").strip()
        if not task_id:
            raise ValueError("task_id is required")
        encoded_id = urllib.parse.quote(task_id, safe="")
        return _api(base_url, "DELETE", f"/agent/tasks/{encoded_id}")

    if name == "qa_list_studio_tools":
        query_params: List[Tuple[str, str]] = []
        plugin = str(args.get("plugin") or "").strip()
        if plugin:
            query_params.append(("plugin", plugin))
        tool_filter = str(args.get("tool") or "").strip()
        if tool_filter:
            query_params.append(("tool", tool_filter))
        if "compact" in args and args["compact"] is not None:
            compact = bool(args["compact"])
        else:
            compact = not bool(tool_filter)
        query_params.append(("compact", "true" if compact else "false"))
        qs = urllib.parse.urlencode(query_params)
        return _api(base_url, "GET", f"/api/studio/tools?{qs}", timeout=20.0)

    if name == "qa_call_studio_tool":
        tool_name = str(args.get("tool") or "").strip()
        if not tool_name:
            raise ValueError("tool is required")
        tool_args = args.get("arguments")
        if tool_args is None:
            tool_args = {}
        if not isinstance(tool_args, dict):
            raise ValueError("arguments must be a JSON object")
        body: Dict[str, Any] = {"tool": tool_name, "arguments": tool_args}
        workspace = str(args.get("workspace") or "").strip()
        if workspace:
            body["workspace"] = workspace
        return _api(base_url, "POST", "/api/studio/tools/call", payload=body, timeout=120.0)

    if name == "qa_ext_open_session":
        body: Dict[str, Any] = {
            "prompt": str(args.get("prompt") or ""),
            "kind": str(args.get("kind") or "code"),
            "model": str(args.get("model") or "Antigravity"),
            "permission_mode": str(args.get("permission_mode") or "auto_review"),
        }
        workspace = str(args.get("workspace") or "").strip()
        if workspace:
            body["workspace"] = workspace
        title = str(args.get("title") or "").strip()
        if title:
            body["title"] = title
        observer_goal = str(args.get("observer_goal") or "").strip()
        if observer_goal:
            body["observer_goal"] = observer_goal
        if args.get("observer_max_auto_turns") is not None:
            body["observer_max_auto_turns"] = int(args["observer_max_auto_turns"])
        return _api(base_url, "POST", "/agent/external/sessions", payload=body, timeout=60.0)

    if name == "qa_ext_contracts":
        task_id = str(args.get("task_id") or "").strip()
        if not task_id:
            raise ValueError("task_id is required")
        encoded_id = urllib.parse.quote(task_id, safe="")
        qp: List[Tuple[str, str]] = []
        libs = args.get("libraries")
        if isinstance(libs, list) and libs:
            qp.append(("libraries", ",".join(str(x).strip() for x in libs if str(x).strip())))
        methods = args.get("methods")
        if isinstance(methods, list) and methods:
            qp.append(("methods", ",".join(str(x).strip() for x in methods if str(x).strip())))
        if args.get("overview") is not None:
            qp.append(("overview", "true" if bool(args["overview"]) else "false"))
        qs = f"?{urllib.parse.urlencode(qp)}" if qp else ""
        return _api(base_url, "GET", f"/agent/external/sessions/{encoded_id}/contracts{qs}", timeout=30.0)

    if name == "qa_ext_run_js":
        task_id = str(args.get("task_id") or "").strip()
        code = str(args.get("code") or "")
        if not task_id or not code.strip():
            raise ValueError("task_id and code are required")
        encoded_id = urllib.parse.quote(task_id, safe="")
        body = {"code": code}
        buffers = args.get("buffers")
        if isinstance(buffers, dict) and buffers:
            body["buffers"] = {str(k): str(v) for k, v in buffers.items()}
        note = str(args.get("progress_note") or "").strip()
        if note:
            body["progress_note"] = note
        return _api(
            base_url,
            "POST",
            f"/agent/external/sessions/{encoded_id}/run_js",
            payload=body,
            timeout=150.0,
        )

    if name == "qa_ext_finish_turn":
        task_id = str(args.get("task_id") or "").strip()
        reply = str(args.get("reply") or "").strip()
        if not task_id or not reply:
            raise ValueError("task_id and reply are required")
        encoded_id = urllib.parse.quote(task_id, safe="")
        body = {
            "reply": reply,
            "force": bool(args.get("force") or False),
            "trigger_archivist": bool(args.get("trigger_archivist", True)),
            "trigger_observer": bool(args.get("trigger_observer", True)),
        }
        return _api(
            base_url,
            "POST",
            f"/agent/external/sessions/{encoded_id}/finish_turn",
            payload=body,
            timeout=60.0,
        )

    if name == "qa_ext_wait_input":
        task_id = str(args.get("task_id") or "").strip()
        if not task_id:
            raise ValueError("task_id is required")
        encoded_id = urllib.parse.quote(task_id, safe="")
        wait_sec = max(0, min(120, int(args.get("wait_seconds") if args.get("wait_seconds") is not None else 60)))
        qp = [
            ("wait_seconds", str(wait_sec)),
            ("consume", "true" if bool(args.get("consume", True)) else "false"),
        ]
        if args.get("after_observer_seq") is not None:
            qp.append(("after_observer_seq", str(int(args["after_observer_seq"]))))
        qs = urllib.parse.urlencode(qp)
        return _api(
            base_url,
            "GET",
            f"/agent/external/sessions/{encoded_id}/inbox?{qs}",
            timeout=float(wait_sec + 15),
        )

    raise KeyError(f"Unknown tool: {name}")


# ---------------------------------------------------------------------------
# MCP JSON-RPC 2.0 Stdio transport loop
# ---------------------------------------------------------------------------

def _write_message(msg: Dict[str, Any], use_content_length: bool = False) -> None:
    encoded = json.dumps(msg, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    out = sys.stdout.buffer
    if use_content_length:
        header = f"Content-Length: {len(encoded)}\r\n\r\n".encode("ascii")
        out.write(header)
        out.write(encoded)
    else:
        out.write(encoded + b"\n")
    out.flush()


def _read_message() -> Tuple[Optional[Dict[str, Any]], bool]:
    inp = sys.stdin.buffer
    while True:
        line = inp.readline()
        if not line:
            return None, False
        stripped = line.strip()
        if not stripped:
            continue
        # Support optional LSP-style Content-Length framing as well as standard NDJSON MCP.
        if stripped.lower().startswith(b"content-length:"):
            length = int(stripped.split(b":", 1)[1].strip())
            while True:
                hdr = inp.readline()
                if not hdr or hdr in (b"\r\n", b"\n"):
                    break
            body = inp.read(length)
            return json.loads(body.decode("utf-8")), True
        return json.loads(stripped.decode("utf-8")), False


def _handle_request(req: Dict[str, Any]) -> Optional[Dict[str, Any]]:
    method = req.get("method")
    req_id = req.get("id")
    params = req.get("params") or {}

    # Notifications (no id) must not receive a JSON-RPC response.
    if req_id is None and method in ("notifications/initialized", "notifications/cancelled"):
        return None

    if method == "initialize":
        client_ver = params.get("protocolVersion") if isinstance(params, dict) else None
        proto = client_ver if isinstance(client_ver, str) and client_ver else DEFAULT_PROTOCOL_VERSION
        return {
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "protocolVersion": proto,
                "capabilities": {"tools": {"listChanged": False}},
                "serverInfo": {"name": SERVER_NAME, "version": SERVER_VERSION},
            },
        }

    if method == "ping":
        return {"jsonrpc": "2.0", "id": req_id, "result": {}}

    if method == "tools/list":
        return {"jsonrpc": "2.0", "id": req_id, "result": {"tools": TOOLS}}

    if method == "tools/call":
        tool_name = params.get("name") if isinstance(params, dict) else None
        tool_args = params.get("arguments") if isinstance(params, dict) else {}
        if not isinstance(tool_args, dict):
            tool_args = {}
        try:
            result = _handle_tool_call(str(tool_name), tool_args)
            return {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "content": [
                        {
                            "type": "text",
                            "text": json.dumps(result, ensure_ascii=False, indent=2),
                        }
                    ],
                    "isError": False,
                },
            }
        except Exception as exc:
            return {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "content": [{"type": "text", "text": f"Error: {exc}"}],
                    "isError": True,
                },
            }

    if req_id is None:
        return None

    return {
        "jsonrpc": "2.0",
        "id": req_id,
        "error": {"code": -32601, "message": f"Method not found: {method}"},
    }


def main() -> int:
    while True:
        try:
            req, use_cl = _read_message()
        except EOFError:
            break
        except Exception as exc:
            sys.stderr.write(f"[quickagent-mcp] parse error: {exc}\n")
            sys.stderr.flush()
            continue
        if req is None:
            break
        resp = _handle_request(req)
        if resp is not None:
            _write_message(resp, use_content_length=use_cl)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
