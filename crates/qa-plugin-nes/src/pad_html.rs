//! Self-contained responsive Famicom red-and-gold Mobile/Browser Virtual Gamepad + Live Screen HTML page.
//! Served at `GET /agent/nes/pad` so colleagues on phone or laptop browser can immediately join as 2P (or 1P)
//! over LAN or cloud server with zero app install and zero ROM sharing!

pub const MOBILE_PAD_HTML: &str = r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no,viewport-fit=cover" />
<title>QuickAgent 红白机联机手柄</title>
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
  .shell { display: flex; flex-direction: column; height: 100dvh; max-width: 960px; margin: 0 auto; padding: 8px 12px 14px; gap: 8px; }
  .topbar { display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 13px; }
  .badge { background: rgba(16,185,129,.18); color: #6ee7b7; padding: 3px 10px; border-radius: 999px; font-weight: 600; font-size: 12px; }
  .badge.off { background: rgba(244,63,94,.2); color: #fda4af; }
  .p-switch { display: flex; gap: 4px; background: #1e232d; padding: 3px; border-radius: 999px; }
  .p-switch button { border: 0; background: transparent; color: #94a3b8; padding: 4px 12px; border-radius: 999px; font-weight: 700; font-size: 12px; cursor: pointer; }
  .p-switch button.active { background: var(--burgundy); color: #fff; }
  .screen-wrap { flex: 1; min-height: 0; display: flex; align-items: center; justify-content: center; background: #06090d; border-radius: 14px; border: 2px solid #262c36; overflow: hidden; position: relative; }
  #screen { max-width: 100%; max-height: 100%; aspect-ratio: 256 / 240; image-rendering: pixelated; }
  .pad { background: linear-gradient(180deg, var(--cream), #e8d9bc); border: 4px solid var(--burgundy); border-radius: 18px; padding: 12px 16px; display: flex; align-items: center; justify-content: space-between; gap: 10px; box-shadow: 0 10px 30px rgba(0,0,0,.45); }
  .dpad { position: relative; width: 132px; height: 132px; flex-shrink: 0; }
  .dpad-btn { position: absolute; width: 44px; height: 44px; background: #262626; color: #d4d4d8; border: 2px solid #09090b; border-radius: 8px; display: flex; align-items: center; justify-content: center; font-weight: 800; font-size: 16px; }
  .dpad-btn.active { background: #10b981; color: #fff; transform: scale(0.95); }
  .d-up { left: 44px; top: 0; }
  .d-down { left: 44px; bottom: 0; }
  .d-left { left: 0; top: 44px; }
  .d-right { right: 0; top: 44px; }
  .d-center { position: absolute; left: 44px; top: 44px; width: 44px; height: 44px; background: #1f1f22; border-radius: 4px; pointer-events: none; }
  .mid-strip { display: flex; flex-direction: column; align-items: center; gap: 10px; background: var(--gold); padding: 10px 14px; border-radius: 12px; color: var(--ink); }
  .mid-title { font-size: 11px; font-weight: 800; letter-spacing: 0.08em; text-transform: uppercase; opacity: .78; }
  .sys-btns { display: flex; gap: 10px; }
  .sys-btn { background: #27272a; color: #f4f4f5; border: 0; border-radius: 999px; padding: 7px 14px; font-size: 11px; font-weight: 700; }
  .sys-btn.active { background: #10b981; }
  .ab-wrap { display: flex; gap: 14px; align-items: center; flex-shrink: 0; }
  .ab-col { display: flex; flex-direction: column; align-items: center; gap: 6px; }
  .ab-btn { width: 58px; height: 58px; border-radius: 50%; background: radial-gradient(circle at 35% 30%, #e11d48, var(--burgundy)); border: 3px solid #59111a; color: #fff; font-weight: 900; font-size: 18px; box-shadow: 0 4px 10px rgba(0,0,0,.35); }
  .ab-btn.active { transform: scale(0.92); filter: brightness(1.25); }
  .ab-lbl { font-size: 11px; font-weight: 800; color: var(--burgundy); }
  @media (orientation: landscape) and (max-height: 520px) {
    .shell { flex-direction: row; flex-wrap: wrap; }
    .topbar { width: 100%; height: 30px; }
    .screen-wrap { height: calc(100dvh - 50px); }
    .pad { width: 320px; height: calc(100dvh - 50px); flex-direction: column; justify-content: space-around; }
  }
</style>
</head>
<body>
<div class="shell">
  <div class="topbar">
    <div style="display:flex;align-items:center;gap:8px;">
      <strong>QuickAgent 红白机</strong>
      <span id="status" class="badge off">连接中…</span>
    </div>
    <div class="p-switch">
      <button id="btnP1" onclick="setPlayer(1)">1P</button>
      <button id="btnP2" class="active" onclick="setPlayer(2)">2P 联机</button>
    </div>
  </div>
  <div class="screen-wrap">
    <canvas id="screen" width="256" height="240"></canvas>
  </div>
  <div class="pad">
    <div class="dpad">
      <div class="d-center"></div>
      <button class="dpad-btn d-up" data-bit="16">▲</button>
      <button class="dpad-btn d-down" data-bit="32">▼</button>
      <button class="dpad-btn d-left" data-bit="64">◀</button>
      <button class="dpad-btn d-right" data-bit="128">▶</button>
    </div>
    <div class="mid-strip">
      <div class="mid-title">FAMICOM · 2P NETPLAY</div>
      <div class="sys-btns">
        <button class="sys-btn" data-bit="4">SELECT</button>
        <button class="sys-btn" data-bit="8">START</button>
      </div>
    </div>
    <div class="ab-wrap">
      <div class="ab-col">
        <button class="ab-btn" data-bit="2">B</button>
        <span class="ab-lbl">B 键</span>
      </div>
      <div class="ab-col">
        <button class="ab-btn" data-bit="1">A</button>
        <span class="ab-lbl">A 键</span>
      </div>
    </div>
  </div>
</div>
<script>
let player = Number(new URLSearchParams(location.search).get('player') || 2);
if (player !== 1 && player !== 2) player = 2;
let mask = 0;
let ws = null;
const activePointers = new Map();
const canvas = document.getElementById('screen');
const ctx = canvas.getContext('2d');
const statusEl = document.getElementById('status');

function updatePlayerButtons() {
  document.getElementById('btnP1').classList.toggle('active', player === 1);
  document.getElementById('btnP2').classList.toggle('active', player === 2);
}
function setPlayer(p) {
  player = p;
  updatePlayerButtons();
  connect();
}
function sendMask() {
  if (ws && ws.readyState === WebSocket.OPEN) {
    ws.send(JSON.stringify({ player, mask }));
  }
}
function recomputeMask() {
  let m = 0;
  document.querySelectorAll('[data-bit]').forEach(el => el.classList.remove('active'));
  for (const el of activePointers.values()) {
    m |= Number(el.dataset.bit);
    el.classList.add('active');
  }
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
  ShiftRight: 4, ShiftLeft: 4,
  Enter: 8,
};
const heldKeys = new Set();
function syncKeys() {
  let m = 0;
  for (const b of heldKeys) m |= b;
  if (m !== mask) { mask = m; sendMask(); }
}
window.addEventListener('keydown', e => {
  const b = KEY_MAP[e.code];
  if (b) { e.preventDefault(); heldKeys.add(b); syncKeys(); }
});
window.addEventListener('keyup', e => {
  const b = KEY_MAP[e.code];
  if (b) { e.preventDefault(); heldKeys.delete(b); syncKeys(); }
});

function connect() {
  if (ws) { try { ws.close(); } catch (_) {} }
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  ws = new WebSocket(`${proto}//${location.host}/agent/nes/ws?player=${player}`);
  ws.binaryType = 'blob';
  ws.onopen = () => {
    statusEl.textContent = `${player}P 已连接`;
    statusEl.classList.remove('off');
    sendMask();
  };
  ws.onclose = () => {
    statusEl.textContent = '已断开 · 重连中';
    statusEl.classList.add('off');
    setTimeout(connect, 1500);
  };
  ws.onmessage = async ev => {
    if (ev.data instanceof Blob) {
      const bmp = await createImageBitmap(ev.data);
      ctx.drawImage(bmp, 0, 0, 256, 240);
      bmp.close();
    }
  };
}
updatePlayerButtons();
connect();
</script>
</body>
</html>
"#;
