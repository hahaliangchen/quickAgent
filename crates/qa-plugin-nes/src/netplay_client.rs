//! Desktop Guest WebSocket Client for 1P~4P + Spectator Netplay (`qa-plugin-nes`).
//!
//! Connects to a host's isolated `/ws?mode=desktop` endpoint, streams lossless compressed
//! native-resolution frames into the guest's local filter pipeline (including local xBRZ 4×!),
//! plays low-latency host audio through the guest's local `NesAudioSink` (with independent mute),
//! and forwards local P1 keyboard input with 0ms polling delay.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as ClientWsMsg;

use crate::console::NesConsole;
use crate::model::{NetplayPeerInfo, NetplayStatus};
use crate::netplay::{
    PKT_AUDIO_PCM16, PKT_VIDEO_RGB24_DEFLATE, build_guest_ws_url, decode_audio_packet,
    decode_video_packet, netplay_rt_handle, ping_error_from_ws_err,
};

#[derive(Debug, Clone)]
enum GuestCmd {
    SendInput(u16),
    TriggerMacro(String),
    TapPress { mask: u16, frames: u32 },
    RequestSeat(u8),
}

#[derive(Debug, Clone, Default)]
pub struct GuestRoomSnapshot {
    pub target_addr: String,
    pub pin: Option<String>,
    pub connection_state: String,
    pub my_seat: u8,
    pub my_peer_id: Option<String>,
    pub host_seat: u8,
    pub max_players: u8,
    pub peers: Vec<NetplayPeerInfo>,
    pub remote_loaded: bool,
    pub remote_system: String,
    pub remote_rom_name: String,
    pub remote_paused: bool,
    pub rtt_ms: Option<u32>,
    pub last_error: Option<String>,
    pub last_raw_frame: Option<(u32, u32, Arc<Vec<u8>>)>,
}

impl GuestRoomSnapshot {
    pub fn to_netplay_status(&self) -> NetplayStatus {
        NetplayStatus {
            mode: "guest".into(),
            port: 0,
            pin: self.pin.clone(),
            max_players: self.max_players.clamp(1, 4),
            host_seat: self.host_seat,
            addresses: Vec::new(),
            peers: self.peers.clone(),
            target_addr: Some(self.target_addr.clone()),
            connection_state: self.connection_state.clone(),
            my_seat: self.my_seat,
            my_peer_id: self.my_peer_id.clone(),
            rtt_ms: self.rtt_ms,
            last_error: self.last_error.clone(),
        }
    }
}

struct ActiveGuestSession {
    cmd_tx: mpsc::UnboundedSender<GuestCmd>,
    task: tokio::task::JoinHandle<()>,
    state: Arc<Mutex<GuestRoomSnapshot>>,
}

/// Manages an active desktop guest connection to a remote host room.
#[derive(Clone)]
pub struct NetplayGuestManager {
    session: Arc<Mutex<Option<ActiveGuestSession>>>,
}

impl Default for NetplayGuestManager {
    fn default() -> Self {
        Self::new()
    }
}

impl NetplayGuestManager {
    pub fn new() -> Self {
        Self {
            session: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_guest(&self) -> bool {
        self.session.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn snapshot(&self) -> Option<GuestRoomSnapshot> {
        let guard = self.session.lock().ok()?;
        let active = guard.as_ref()?;
        active.state.lock().ok().map(|s| s.clone())
    }

    pub fn netplay_status(&self) -> Option<NetplayStatus> {
        let snap = self.snapshot()?;
        Some(snap.to_netplay_status())
    }

    pub fn last_raw_frame(&self) -> Option<(u32, u32, Arc<Vec<u8>>)> {
        let guard = self.session.lock().ok()?;
        let active = guard.as_ref()?;
        active.state.lock().ok()?.last_raw_frame.clone()
    }

    pub fn send_input(&self, mask: u16) -> bool {
        let Ok(guard) = self.session.lock() else {
            return false;
        };
        if let Some(active) = guard.as_ref() {
            let _ = active.cmd_tx.send(GuestCmd::SendInput(mask));
            true
        } else {
            false
        }
    }

    pub fn send_macro(&self, name: &str) -> bool {
        let Ok(guard) = self.session.lock() else {
            return false;
        };
        if let Some(active) = guard.as_ref() {
            let _ = active.cmd_tx.send(GuestCmd::TriggerMacro(name.to_owned()));
            true
        } else {
            false
        }
    }

    pub fn send_press(&self, mask: u16, frames: u32) -> bool {
        let Ok(guard) = self.session.lock() else {
            return false;
        };
        if let Some(active) = guard.as_ref() {
            let _ = active.cmd_tx.send(GuestCmd::TapPress { mask, frames });
            true
        } else {
            false
        }
    }

    pub fn request_seat(&self, seat: u8) -> Result<()> {
        let guard = self.session.lock().expect("guest session lock");
        let Some(active) = guard.as_ref() else {
            anyhow::bail!("当前未加入联机房间");
        };
        let _ = active.cmd_tx.send(GuestCmd::RequestSeat(seat.min(4)));
        Ok(())
    }

    pub fn join(
        &self,
        console: NesConsole,
        raw_addr: &str,
        pin: Option<&str>,
        name: Option<&str>,
        seat: Option<u8>,
    ) -> Result<NetplayStatus> {
        let (target_addr, ws_url, extracted_pin) = build_guest_ws_url(raw_addr, pin, name, seat)?;
        self.leave();

        let state = Arc::new(Mutex::new(GuestRoomSnapshot {
            target_addr: target_addr.clone(),
            pin: extracted_pin,
            connection_state: "connecting".into(),
            my_seat: 0,
            my_peer_id: None,
            host_seat: 1,
            max_players: 2,
            peers: Vec::new(),
            remote_loaded: false,
            remote_system: "nes".into(),
            remote_rom_name: String::new(),
            remote_paused: false,
            rtt_ms: None,
            last_error: None,
            last_raw_frame: None,
        }));

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let state_bg = state.clone();
        let rt = netplay_rt_handle();
        let task = rt.spawn(run_guest_loop(ws_url, console, state_bg, cmd_rx));

        {
            let mut guard = self.session.lock().expect("guest session lock");
            *guard = Some(ActiveGuestSession {
                cmd_tx,
                task,
                state,
            });
        }

        Ok(self.netplay_status().unwrap_or_default())
    }

    pub fn leave(&self) {
        let taken = {
            let mut guard = self.session.lock().expect("guest session lock");
            guard.take()
        };
        if let Some(active) = taken {
            active.task.abort();
        }
    }
}

async fn run_guest_loop(
    ws_url: String,
    console: NesConsole,
    state: Arc<Mutex<GuestRoomSnapshot>>,
    mut cmd_rx: mpsc::UnboundedReceiver<GuestCmd>,
) {
    let mut last_mask: u16 = 0;
    let boot = Instant::now();

    loop {
        if let Ok(mut g) = state.lock() {
            if g.connection_state != "connecting" {
                g.connection_state = "reconnecting".into();
            }
        }

        let connect_res = tokio::time::timeout(
            Duration::from_secs(6),
            tokio_tungstenite::connect_async(&ws_url),
        )
        .await;

        let ws_stream = match connect_res {
            Ok(Ok((stream, _))) => stream,
            Ok(Err(err)) => {
                let friendly = ping_error_from_ws_err(&err);
                let is_pin_err = friendly.contains("PIN");
                if let Ok(mut g) = state.lock() {
                    g.last_error = Some(friendly);
                    g.connection_state = if is_pin_err {
                        "disconnected".into()
                    } else {
                        "reconnecting".into()
                    };
                }
                if is_pin_err {
                    // Do not spam reconnect on invalid PIN; let user re-enter PIN.
                    return;
                }
                tokio::time::sleep(Duration::from_millis(1500)).await;
                continue;
            }
            Err(_) => {
                if let Ok(mut g) = state.lock() {
                    g.last_error = Some(
                        "连接房主超时：请确认双方在同一 OpenVPN / 局域网且防火墙放行".into(),
                    );
                    g.connection_state = "reconnecting".into();
                }
                tokio::time::sleep(Duration::from_millis(1500)).await;
                continue;
            }
        };

        if let Ok(mut g) = state.lock() {
            g.connection_state = "connected".into();
            g.last_error = None;
        }

        let (mut write, mut read) = ws_stream.split();
        let mut ping_interval = tokio::time::interval(Duration::from_secs(2));
        ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        // Immediately sync current local mask after reconnect
        if last_mask != 0 {
            let txt = json!({ "type": "input", "mask": last_mask }).to_string();
            let _ = write.send(ClientWsMsg::Text(txt.into())).await;
        }

        loop {
            tokio::select! {
                _ = ping_interval.tick() => {
                    let ts = boot.elapsed().as_millis() as u64;
                    let txt = json!({ "type": "ping", "ts": ts }).to_string();
                    if write.send(ClientWsMsg::Text(txt.into())).await.is_err() {
                        break;
                    }
                }
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(GuestCmd::SendInput(mask)) => {
                            last_mask = mask;
                            let txt = json!({ "type": "input", "mask": mask }).to_string();
                            if write.send(ClientWsMsg::Text(txt.into())).await.is_err() {
                                break;
                            }
                        }
                        Some(GuestCmd::TriggerMacro(name)) => {
                            let txt = json!({ "type": "macro", "name": name }).to_string();
                            if write.send(ClientWsMsg::Text(txt.into())).await.is_err() {
                                break;
                            }
                        }
                        Some(GuestCmd::TapPress { mask, frames }) => {
                            let txt = json!({ "type": "press", "mask": mask, "frames": frames }).to_string();
                            if write.send(ClientWsMsg::Text(txt.into())).await.is_err() {
                                break;
                            }
                        }
                        Some(GuestCmd::RequestSeat(seat)) => {
                            let txt = json!({ "type": "set_seat", "seat": seat }).to_string();
                            if write.send(ClientWsMsg::Text(txt.into())).await.is_err() {
                                break;
                            }
                        }
                        None => return,
                    }
                }
                incoming = read.next() => {
                    match incoming {
                        Some(Ok(ClientWsMsg::Binary(bytes))) => {
                            handle_guest_binary(&console, &state, &bytes);
                        }
                        Some(Ok(ClientWsMsg::Text(txt))) => {
                            handle_guest_text(&state, &txt, boot);
                        }
                        Some(Ok(ClientWsMsg::Ping(payload))) => {
                            if write.send(ClientWsMsg::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(ClientWsMsg::Close(_))) | None => break,
                        Some(Err(err)) => {
                            if let Ok(mut g) = state.lock() {
                                g.last_error = Some(ping_error_from_ws_err(&err));
                            }
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }

        if let Ok(mut g) = state.lock() {
            g.connection_state = "reconnecting".into();
            g.rtt_ms = None;
        }
        tokio::time::sleep(Duration::from_millis(1200)).await;
    }
}

fn handle_guest_binary(
    console: &NesConsole,
    state: &Arc<Mutex<GuestRoomSnapshot>>,
    bytes: &[u8],
) {
    let Some(&kind) = bytes.first() else {
        return;
    };
    match kind {
        PKT_VIDEO_RGB24_DEFLATE => {
            if let Ok((_seq, w, h, rgba)) = decode_video_packet(bytes) {
                let shared = Arc::new(rgba);
                if let Ok(mut g) = state.lock() {
                    g.last_raw_frame = Some((w, h, shared.clone()));
                }
                console.publish_guest_remote_frame(w, h, shared);
            }
        }
        PKT_AUDIO_PCM16 => {
            if let Ok((_rate, samples)) = decode_audio_packet(bytes) {
                console.push_guest_audio_samples(&samples);
            }
        }
        _ => {}
    }
}

fn handle_guest_text(
    state: &Arc<Mutex<GuestRoomSnapshot>>,
    txt: &str,
    boot: Instant,
) {
    let Ok(val) = serde_json::from_str::<Value>(txt) else {
        return;
    };
    let Ok(mut g) = state.lock() else {
        return;
    };
    match val["type"].as_str() {
        Some("welcome") => {
            if let Some(pid) = val["peer_id"].as_str() {
                g.my_peer_id = Some(pid.to_owned());
            }
            if let Some(seat) = val["seat"].as_u64() {
                g.my_seat = (seat as u8).min(4);
            }
            if let Some(room) = val.get("room") {
                apply_room_value(&mut g, room);
            }
        }
        Some("room") => {
            apply_room_value(&mut g, &val);
        }
        Some("seat_assigned") => {
            if let Some(seat) = val["seat"].as_u64() {
                g.my_seat = (seat as u8).min(4);
                g.last_error = None;
            }
        }
        Some("pong") => {
            if let Some(ts) = val["ts"].as_u64() {
                let now_ms = boot.elapsed().as_millis() as u64;
                g.rtt_ms = Some(now_ms.saturating_sub(ts).min(9999) as u32);
            }
        }
        Some("error") => {
            if let Some(msg) = val["message"].as_str() {
                g.last_error = Some(msg.to_owned());
            }
        }
        _ => {}
    }
}

fn apply_room_value(g: &mut GuestRoomSnapshot, room: &Value) {
    if let Some(loaded) = room["loaded"].as_bool() {
        g.remote_loaded = loaded;
    }
    if let Some(sys) = room["system"].as_str() {
        g.remote_system = sys.to_owned();
    }
    if let Some(rom) = room["rom_name"].as_str() {
        g.remote_rom_name = rom.to_owned();
    }
    if let Some(paused) = room["paused"].as_bool() {
        g.remote_paused = paused;
    }
    if let Some(mp) = room["max_players"].as_u64() {
        g.max_players = (mp as u8).clamp(1, 4);
    }
    if let Some(hs) = room["host_seat"].as_u64() {
        g.host_seat = (hs as u8).min(4);
    }
    if let Ok(peers) = serde_json::from_value::<Vec<NetplayPeerInfo>>(room["peers"].clone()) {
        if let Some(ref my_id) = g.my_peer_id
            && let Some(me) = peers.iter().find(|p| &p.peer_id == my_id)
        {
            g.my_seat = me.seat;
        }
        g.peers = peers;
    }
}
