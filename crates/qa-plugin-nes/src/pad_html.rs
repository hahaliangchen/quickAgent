//! Self-contained responsive Famicom / Retro Multi-Player (1P~4P + Spectator) Mobile & PC Browser
//! Virtual Gamepad + Live Screen HTML page.
//! Served on both the isolated netplay listener (`GET /pad`, `GET /`) and legacy `/agent/nes/pad`.

pub const MOBILE_PAD_HTML: &str = r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no,viewport-fit=cover" />
<title>QuickAgent 复古游戏机 · 联机手柄</title>
<style>
  :root {
    --cream: #f4ead5;
    --burgundy: #8b1e2b;
    --gold: #d4b06a;
    --ink: #1b1918;
    --bg: #111318;
  }
  * { box-sizing: border-box; user-select: none; -webkit-user-select: none; touch-action: none; }
  html, body { margin: 0; padding: 0; width: 100%; height: 100%; background: var(--bg); color: #f8fafc; font-family: system-ui, -apple-system, sans-serif; overflow: hidden; }
  .shell { display: flex; flex-direction: column; height: 100dvh; max-width: 1020px; margin: 0 auto; padding: 8px 12px 12px; gap: 8px; }
  .topbar { display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 13px; flex-wrap: wrap; }
  .title-wrap { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .badge { background: rgba(16,185,129,.18); color: #6ee7b7; padding: 3px 10px; border-radius: 999px; font-weight: 600; font-size: 12px; white-space: nowrap; }
  .badge.off { background: rgba(244,63,94,.2); color: #fda4af; }
  .badge.spec { background: rgba(99,102,241,.22); color: #c7d2fe; }
  .p-switch { display: flex; gap: 3px; background: #1e232d; padding: 3px; border-radius: 999px; flex-wrap: wrap; }
  .p-switch button { border: 0; background: transparent; color: #94a3b8; padding: 4px 10px; border-radius: 999px; font-weight: 700; font-size: 12px; cursor: pointer; }
  .p-switch button.active { background: var(--burgundy); color: #fff; }
  .p-switch button.hidden { display: none; }
  .pin-bar { display: none; align-items: center; gap: 8px; background: #1c2230; border: 1px solid #334155; border-radius: 12px; padding: 8px 12px; font-size: 12px; }
  .pin-bar.show { display: flex; }
  .pin-bar input { flex: 1; min-width: 100px; background: #0f172a; color: #f8fafc; border: 1px solid #475569; border-radius: 8px; padding: 6px 10px; font-size: 13px; user-select: text; -webkit-user-select: text; touch-action: auto; }
  .pin-bar button { background: #10b981; color: #052e16; border: 0; border-radius: 8px; padding: 6px 14px; font-weight: 700; cursor: pointer; }
  .err-msg { color: #fda4af; font-size: 12px; min-height: 0; }
  .screen-wrap { flex: 1; min-height: 0; display: flex; align-items: center; justify-content: center; background: #06090d; border-radius: 14px; border: 2px solid #262c36; overflow: hidden; position: relative; }
  #screen { max-width: 100%; max-height: 100%; object-fit: contain; image-rendering: pixelated; }
  .kb-hint { font-size: 11px; color: #94a3b8; text-align: center; letter-spacing: 0.01em; }
  .pad { background: linear-gradient(180deg, var(--cream), #e8d9bc); border: 4px solid var(--burgundy); border-radius: 18px; padding: 12px 16px; display: flex; align-items: center; justify-content: space-between; gap: 10px; box-shadow: 0 10px 30px rgba(0,0,0,.45); }
  .pad.spectator { opacity: 0.42; pointer-events: none; }
  .dpad { position: relative; width: 132px; height: 132px; flex-shrink: 0; }
  .dpad-btn { position: absolute; width: 44px; height: 44px; background: #262626; color: #d4d4d8; border: 2px solid #09090b; border-radius: 8px; display: flex; align-items: center; justify-content: center; font-weight: 800; font-size: 16px; }
  .dpad-btn.active { background: #10b981; color: #fff; transform: scale(0.95); }
  .d-up { left: 44px; top: 0; }
  .d-down { left: 44px; bottom: 0; }
  .d-left { left: 0; top: 44px; }
  .d-right { right: 0; top: 44px; }
  .d-center { position: absolute; left: 44px; top: 44px; width: 44px; height: 44px; background: #1f1f22; border-radius: 4px; pointer-events: none; }
  .mid-strip { display: flex; flex-direction: column; align-items: center; gap: 8px; background: var(--gold); padding: 10px 14px; border-radius: 12px; color: var(--ink); }
  .mid-title { font-size: 11px; font-weight: 800; letter-spacing: 0.06em; text-transform: uppercase; opacity: .82; }
  .sys-btns { display: flex; gap: 10px; }
  .sys-btn { background: #27272a; color: #f4f4f5; border: 0; border-radius: 999px; padding: 7px 14px; font-size: 11px; font-weight: 700; }
  .sys-btn.active { background: #10b981; }
  .ab-wrap { display: flex; gap: 10px; align-items: center; flex-shrink: 0; }
  .ab-col { display: flex; flex-direction: column; align-items: center; gap: 5px; }
  .ab-btn { width: 54px; height: 54px; border-radius: 50%; background: radial-gradient(circle at 35% 30%, #e11d48, var(--burgundy)); border: 3px solid #59111a; color: #fff; font-weight: 900; font-size: 17px; box-shadow: 0 4px 10px rgba(0,0,0,.35); }
  .ab-btn.arc { background: radial-gradient(circle at 35% 30%, #6366f1, #3730a3); border-color: #1e1b4b; }
  .ab-btn.active { transform: scale(0.92); filter: brightness(1.25); }
  .ab-lbl { font-size: 10px; font-weight: 800; color: var(--burgundy); }
  .arc-only { display: none; }
  .pad.arcade .arc-only { display: flex; }
  @media (orientation: landscape) and (max-height: 520px) {
    .shell { flex-direction: row; flex-wrap: wrap; }
    .topbar { width: 100%; height: 32px; }
    .kb-hint { display: none; }
    .screen-wrap { height: calc(100dvh - 52px); }
    .pad { width: 320px; height: calc(100dvh - 52px); flex-direction: column; justify-content: space-around; }
  }
</style>
</head>
<body>
<div class="shell">
  <div class="topbar">
    <div class="title-wrap">
      <strong id="romTitle">QuickAgent 复古联机</strong>
      <span id="status" class="badge off">连接中…</span>
    </div>
    <div class="p-switch">
      <button id="btnS1" onclick="requestSeat(1)">1P</button>
      <button id="btnS2" onclick="requestSeat(2)">2P</button>
      <button id="btnS3" class="hidden" onclick="requestSeat(3)">3P</button>
      <button id="btnS4" class="hidden" onclick="requestSeat(4)">4P</button>
      <button id="btnS0" onclick="requestSeat(0)">观战</button>
    </div>
  </div>
  <div id="pinBar" class="pin-bar">
    <span>房间 PIN 码：</span>
    <input id="pinInput" type="text" maxlength="6" placeholder="输入 4~6 位房间 PIN" />
    <button onclick="applyPin()">连接</button>
  </div>
  <div id="errMsg" class="err-msg"></div>
  <div class="screen-wrap">
    <canvas id="screen" width="256" height="240"></canvas>
  </div>
  <div id="kbHint" class="kb-hint">电脑键盘：WASD / 方向键移动 · J / Z = B · K / X = A · U / I = 连发 / C D · C / Shift = 投币 / Select · Enter / Space = Start</div>
  <div id="padBox" class="pad">
    <div class="dpad">
      <div class="d-center"></div>
      <button class="dpad-btn d-up" data-bit="16">▲</button>
      <button class="dpad-btn d-down" data-bit="32">▼</button>
      <button class="dpad-btn d-left" data-bit="64">◀</button>
      <button class="dpad-btn d-right" data-bit="128">▶</button>
    </div>
    <div class="mid-strip">
      <div id="midTitle" class="mid-title">RETRO · NETPLAY</div>
      <div class="sys-btns">
        <button id="selBtn" class="sys-btn" data-bit="16388">SELECT</button>
        <button class="sys-btn" data-bit="8">START</button>
      </div>
    </div>
    <div class="ab-wrap">
      <div class="ab-col">
        <button class="ab-btn" data-bit="2" id="btnB">B</button>
        <span class="ab-lbl" id="lblB">B 键</span>
      </div>
      <div class="ab-col">
        <button class="ab-btn" data-bit="1" id="btnA">A</button>
        <span class="ab-lbl" id="lblA">A 键</span>
      </div>
      <div class="ab-col arc-only">
        <button class="ab-btn arc" data-bit="4096">C</button>
        <span class="ab-lbl">C 键</span>
      </div>
      <div class="ab-col arc-only">
        <button class="ab-btn arc" data-bit="8192">D</button>
        <span class="ab-lbl">D 键</span>
      </div>
    </div>
  </div>
</div>
<script>
const params = new URLSearchParams(location.search);
let pin = params.get('pin') || '';
let requestedSeat = params.get('seat') || params.get('player') || '';
let seat = 0;
let maxPlayers = 2;
let roomSystem = 'nes';
let myPeerId = null;
let mask = 0;
let ws = null;
let reconnectTimer = null;
const activePointers = new Map();
const heldKeys = new Set();
const canvas = document.getElementById('screen');
const ctx = canvas.getContext('2d');
const statusEl = document.getElementById('status');
const errEl = document.getElementById('errMsg');
const pinBar = document.getElementById('pinBar');
const pinInput = document.getElementById('pinInput');
const padBox = document.getElementById('padBox');
const midTitle = document.getElementById('midTitle');
const romTitle = document.getElementById('romTitle');
if (pin) pinInput.value = pin;

function seatLabel(s) {
  return s >= 1 && s <= 4 ? `${s}P` : '观战';
}
function updateSeatUi() {
  for (let i = 0; i <= 4; i++) {
    const btn = document.getElementById(`btnS${i}`);
    if (!btn) continue;
    btn.classList.toggle('active', seat === i);
    if (i >= 1) btn.classList.toggle('hidden', i > maxPlayers);
  }
  padBox.classList.toggle('spectator', seat === 0);
  midTitle.textContent = seat === 0 ? 'SPECTATOR · 观战席' : `PLAYER ${seat}P · 联机`;
  if (ws && ws.readyState === WebSocket.OPEN) {
    statusEl.textContent = `${seatLabel(seat)} 已连接`;
    statusEl.className = seat === 0 ? 'badge spec' : 'badge';
  }
}
function applyPin() {
  pin = pinInput.value.trim();
  errEl.textContent = '';
  pinBar.classList.remove('show');
  connect();
}
function requestSeat(target) {
  requestedSeat = String(target);
  errEl.textContent = '';
  if (ws && ws.readyState === WebSocket.OPEN) {
    ws.send(JSON.stringify({ type: 'set_seat', seat: target }));
  } else {
    connect();
  }
}
function sendMask() {
  if (ws && ws.readyState === WebSocket.OPEN && seat >= 1 && seat <= 4) {
    ws.send(JSON.stringify({ type: 'input', player: seat, mask }));
  }
}
function recomputeMask() {
  let m = 0;
  document.querySelectorAll('[data-bit]').forEach(el => el.classList.remove('active'));
  for (const el of activePointers.values()) {
    m |= Number(el.dataset.bit);
    el.classList.add('active');
  }
  for (const b of heldKeys) m |= b;
  if (m !== mask) { mask = m; sendMask(); }
}
document.querySelectorAll('[data-bit]').forEach(el => {
  el.addEventListener('pointerdown', e => {
    e.preventDefault();
    el.setPointerCapture?.(e.pointerId);
    activePointers.set(e.pointerId, el);
    recomputeMask();
  });
  const release = e => {
    activePointers.delete(e.pointerId);
    recomputeMask();
  };
  el.addEventListener('pointerup', release);
  el.addEventListener('pointercancel', release);
});

const KEY_MAP = {
  ArrowUp: 16, KeyW: 16,
  ArrowDown: 32, KeyS: 32,
  ArrowLeft: 64, KeyA: 64,
  ArrowRight: 128, KeyD: 128,
  KeyK: 1, KeyX: 1,
  KeyJ: 2, KeyZ: 2,
  KeyI: 8192 | 256,
  KeyU: 4096 | 512,
  KeyQ: 1024,
  KeyE: 2048,
  KeyC: 16384,
  ShiftRight: 4, ShiftLeft: 4,
  Enter: 8, Space: 8,
};
window.addEventListener('keydown', e => {
  if (document.activeElement === pinInput) return;
  const b = KEY_MAP[e.code];
  if (b) { e.preventDefault(); heldKeys.add(b); recomputeMask(); }
});
window.addEventListener('keyup', e => {
  if (document.activeElement === pinInput) return;
  const b = KEY_MAP[e.code];
  if (b) { e.preventDefault(); heldKeys.delete(b); recomputeMask(); }
});
window.addEventListener('blur', () => {
  heldKeys.clear();
  activePointers.clear();
  recomputeMask();
});

function applyRoom(room) {
  if (!room) return;
  if (typeof room.max_players === 'number') maxPlayers = Math.max(1, Math.min(4, room.max_players));
  if (room.system) {
    roomSystem = room.system;
    const isArc = roomSystem === 'arcade';
    padBox.classList.toggle('arcade', isArc);
    document.getElementById('selBtn').textContent = isArc ? '投币 COIN' : 'SELECT';
    document.getElementById('btnB').textContent = isArc ? 'A' : 'B';
    document.getElementById('lblB').textContent = isArc ? 'A (轻拳)' : 'B 键';
    document.getElementById('btnA').textContent = isArc ? 'B' : 'A';
    document.getElementById('lblA').textContent = isArc ? 'B (轻脚)' : 'A 键';
  }
  if (room.rom_name) romTitle.textContent = room.rom_name;
  if (Array.isArray(room.peers) && myPeerId) {
    const me = room.peers.find(p => p.peer_id === myPeerId);
    if (me && typeof me.seat === 'number') seat = me.seat;
  }
  updateSeatUi();
}

function connect() {
  if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
  if (ws) { try { ws.close(); } catch (_) {} }
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  const wsPath = location.pathname.startsWith('/agent/nes/') ? '/agent/nes/ws' : '/ws';
  const q = new URLSearchParams({ mode: 'browser' });
  if (pin) q.set('pin', pin);
  if (requestedSeat !== '') q.set('seat', requestedSeat);
  ws = new WebSocket(`${proto}//${location.host}${wsPath}?${q.toString()}`);
  ws.binaryType = 'blob';
  let openedOnce = false;
  ws.onopen = () => {
    openedOnce = true;
    errEl.textContent = '';
    pinBar.classList.remove('show');
    if (wsPath === '/agent/nes/ws') {
      seat = Number(requestedSeat) === 1 ? 1 : 2;
      updateSeatUi();
    } else {
      statusEl.textContent = '已连接';
      statusEl.className = 'badge';
    }
    sendMask();
  };
  ws.onclose = () => {
    statusEl.textContent = openedOnce ? '已断开 · 重连中' : '连接失败（可能需要房间 PIN）';
    statusEl.className = 'badge off';
    if (!openedOnce) {
      pinBar.classList.add('show');
    } else {
      reconnectTimer = setTimeout(connect, 1500);
    }
  };
  ws.onmessage = async ev => {
    if (typeof ev.data === 'string') {
      try {
        const msg = JSON.parse(ev.data);
        if (msg.type === 'welcome') {
          myPeerId = msg.peer_id || null;
          if (typeof msg.seat === 'number') seat = msg.seat;
          applyRoom(msg.room);
        } else if (msg.type === 'room') {
          applyRoom(msg);
        } else if (msg.type === 'seat_assigned' && typeof msg.seat === 'number') {
          seat = msg.seat;
          errEl.textContent = '';
          updateSeatUi();
        } else if (msg.type === 'error' && msg.message) {
          errEl.textContent = msg.message;
        }
      } catch (_) {}
      return;
    }
    if (ev.data instanceof Blob) {
      const bmp = await createImageBitmap(ev.data);
      if (canvas.width !== bmp.width || canvas.height !== bmp.height) {
        canvas.width = bmp.width;
        canvas.height = bmp.height;
      }
      ctx.drawImage(bmp, 0, 0, canvas.width, canvas.height);
      bmp.close();
    }
  };
}
updateSeatUi();
connect();
</script>
</body>
</html>
"#;
