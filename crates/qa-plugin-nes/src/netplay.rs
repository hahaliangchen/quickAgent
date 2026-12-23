//! Isolated 1P~4P + Spectator LAN / OpenVPN Netplay Host Server (`qa-plugin-nes`).
//!
//! Security boundary:
//! - Main QuickAgent API stays bound to `127.0.0.1` ONLY.
//! - Opening a room spawns an independent Axum listener on `0.0.0.0:<port>` that mounts ONLY
//!   pure game routes (`GET /`, `GET /pad`, `GET /ws`) with optional 4~6 char room PIN check.
//! - Closing the room immediately disconnects peers, shuts down the listener, and frees the port.
//!
//! Wire protocol (`GET /ws`):
//! - Query: `?mode=desktop|browser&pin=<pin>&name=<nick>&seat=auto|0|1|2|3|4`
//! - Server → Client Text JSON: `welcome`, `room`, `pong`, `error`
//! - Server → Client Binary (desktop mode):
//!   - `0x01` + `seq: u32 LE` + `w: u16 LE` + `h: u16 LE` + raw deflate RGB24 pixels
//!   - `0x02` + `sample_rate: u32 LE` + `i16 LE` mono PCM samples
//! - Server → Client Binary (browser mode): native-resolution PNG bytes
//! - Client → Server Text JSON: `input`, `set_seat`, `ping`

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result, anyhow, bail};
use axum::Router;
use axum::extract::ws::{Message as WsMsg, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::console::NesConsole;
use crate::model::{NetplayAddress, NetplayPeerInfo, NetplayStatus};
use crate::pad_html::MOBILE_PAD_HTML;

pub const PKT_VIDEO_RGB24_DEFLATE: u8 = 0x01;
pub const PKT_AUDIO_PCM16: u8 = 0x02;
/// Hard cap on simultaneous connected peers (players + spectators) per isolated host room.
pub const MAX_NETPLAY_PEERS: usize = 16;

static NEXT_PEER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Obtain a Tokio runtime handle: reuses the caller's runtime if present, or falls back to a
/// dedicated lightweight 2-thread runtime (so synchronous callers & unit tests also work).
pub fn netplay_rt_handle() -> tokio::runtime::Handle {
    if let Ok(h) = tokio::runtime::Handle::try_current() {
        return h;
    }
    static FALLBACK_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    FALLBACK_RT
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("qa-nes-netplay")
                .enable_all()
                .build()
                .expect("build qa-nes-netplay tokio runtime")
        })
        .handle()
        .clone()
}

pub fn default_max_players_for_system(system: &str) -> u8 {
    match system {
        "gba" => 1,
        "arcade" => 4,
        _ => 2,
    }
}

/// Encode a native RGBA8888 frame as `[0x01, seq_le(4), w_le(2), h_le(2), deflate(RGB24)]`.
/// Stripping the constant alpha channel + fast deflate shrinks 256×240 frames to ~4–12 KB.
pub fn encode_video_packet(seq: u32, width: u16, height: u16, rgba: &[u8]) -> Result<Vec<u8>> {
    let pixel_count = (width as usize).saturating_mul(height as usize);
    let expected_rgba = pixel_count.saturating_mul(4);
    if pixel_count == 0 || rgba.len() < expected_rgba {
        bail!(
            "invalid RGBA frame length {} for {}x{}",
            rgba.len(),
            width,
            height
        );
    }
    let mut rgb = Vec::with_capacity(pixel_count * 3);
    for px in rgba[..expected_rgba].chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    let mut out = Vec::with_capacity(9 + (pixel_count / 4).max(1024));
    out.push(PKT_VIDEO_RGB24_DEFLATE);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    let mut encoder = DeflateEncoder::new(out, Compression::fast());
    encoder
        .write_all(&rgb)
        .context("deflate netplay video frame")?;
    encoder.finish().context("finish netplay video deflate")
}

/// Decode a `PKT_VIDEO_RGB24_DEFLATE` packet back to `(seq, width, height, rgba8888)`.
pub fn decode_video_packet(packet: &[u8]) -> Result<(u32, u32, u32, Vec<u8>)> {
    if packet.len() < 10 || packet[0] != PKT_VIDEO_RGB24_DEFLATE {
        bail!("invalid netplay video packet header");
    }
    let seq = u32::from_le_bytes([packet[1], packet[2], packet[3], packet[4]]);
    let width = u16::from_le_bytes([packet[5], packet[6]]) as u32;
    let height = u16::from_le_bytes([packet[7], packet[8]]) as u32;
    let pixel_count = (width as usize).saturating_mul(height as usize);
    if pixel_count == 0 || pixel_count > 1024 * 1024 {
        bail!("invalid netplay video dimensions {width}x{height}");
    }
    let expected_rgb = pixel_count * 3;
    let mut rgb = Vec::with_capacity(expected_rgb);
    let mut decoder = DeflateDecoder::new(&packet[9..]);
    decoder
        .read_to_end(&mut rgb)
        .context("inflate netplay video frame")?;
    if rgb.len() != expected_rgb {
        bail!(
            "corrupted netplay RGB frame length {} (expected {expected_rgb})",
            rgb.len()
        );
    }
    let mut rgba = Vec::with_capacity(pixel_count * 4);
    for px in rgb.chunks_exact(3) {
        rgba.push(px[0]);
        rgba.push(px[1]);
        rgba.push(px[2]);
        rgba.push(255);
    }
    Ok((seq, width, height, rgba))
}

/// Encode mono `f32` audio samples as `[0x02, sample_rate_le(4), i16_le...]`.
pub fn encode_audio_packet(sample_rate: u32, samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + samples.len() * 2);
    out.push(PKT_AUDIO_PCM16);
    out.extend_from_slice(&sample_rate.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let pcm = (clamped * 32767.0).round() as i16;
        out.extend_from_slice(&pcm.to_le_bytes());
    }
    out
}

/// Decode a `PKT_AUDIO_PCM16` packet back to `(sample_rate, Vec<f32>)`.
pub fn decode_audio_packet(packet: &[u8]) -> Result<(u32, Vec<f32>)> {
    if packet.len() < 5 || packet[0] != PKT_AUDIO_PCM16 {
        bail!("invalid netplay audio packet header");
    }
    let sample_rate = u32::from_le_bytes([packet[1], packet[2], packet[3], packet[4]]);
    let body = &packet[5..];
    let mut samples = Vec::with_capacity(body.len() / 2);
    for pair in body.chunks_exact(2) {
        let v = i16::from_le_bytes([pair[0], pair[1]]);
        samples.push(f32::from(v) / 32768.0);
    }
    Ok((sample_rate, samples))
}

/// Classify a local IPv4 interface into `"vpn"`, `"lan"`, `"other"`, or `None` (ignore).
pub fn classify_interface(name: &str, desc: &str, ip: Ipv4Addr) -> Option<&'static str> {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || ip.is_multicast() {
        return None;
    }
    let oct = ip.octets();
    // Skip CGNAT/benchmark fake-IP proxy ranges like 198.18.0.0/15 (Clash / sing-box TUN)
    if oct[0] == 198 && (oct[1] == 18 || oct[1] == 19) {
        return None;
    }
    let combined = format!("{} {}", name.to_ascii_lowercase(), desc.to_ascii_lowercase());
    // Skip container / proxy / VM internal virtual switches
    for ignored in [
        "docker",
        "br-",
        "veth",
        "virbr",
        "cni",
        "podman",
        "kube",
        "singbox",
        "sing-box",
        "clash",
        "mihomo",
        "flclash",
        "vethernet (wsl)",
        "vethernet (default switch)",
        "hyper-v",
        "vmware",
        "virtualbox",
        "vboxnet",
    ] {
        if combined.contains(ignored) {
            return None;
        }
    }
    // VPN adapters (OpenVPN TAP/TUN/DCO, Wintun, WireGuard, Tailscale, ZeroTier, macOS utun)
    let is_vpn_ip =
        (oct[0] == 10 && oct[1] == 10 && oct[2] == 10) || (oct[0] == 100 && (64..=127).contains(&oct[1]));
    let is_vpn_name = [
        "openvpn",
        "wintun",
        "tap-windows",
        "wireguard",
        "tailscale",
        "zerotier",
        "tun",
        "tap",
        "utun",
        "ppp",
        "vpn",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
        || name.to_ascii_lowercase().starts_with("wg");
    if is_vpn_ip || is_vpn_name {
        return Some("vpn");
    }
    if ip.is_private() {
        return Some("lan");
    }
    Some("other")
}

/// Enumerate active local IPv4 addresses across Linux, macOS, and Windows in pure Rust
/// (never spawning `ipconfig` or `ifconfig`), sorted with VPN first, then LAN.
pub fn enumerate_local_ipv4_addresses(port: u16, pin: Option<&str>) -> Vec<NetplayAddress> {
    let raw = collect_platform_ipv4_interfaces();
    let mut by_ip: BTreeMap<Ipv4Addr, (String, &'static str)> = BTreeMap::new();
    for (name, desc, ip) in raw {
        if let Some(kind) = classify_interface(&name, &desc, ip) {
            let display_if = if !name.trim().is_empty() {
                name
            } else {
                desc
            };
            by_ip.entry(ip).or_insert((display_if, kind));
        }
    }
    let pin_query = pin
        .filter(|s| !s.is_empty())
        .map(|p| format!("?pin={p}"))
        .unwrap_or_default();
    let mut list: Vec<(u8, NetplayAddress)> = by_ip
        .into_iter()
        .map(|(ip, (iface, kind))| {
            let oct = ip.octets();
            let rank = if kind == "vpn" && oct[0] == 10 && oct[1] == 10 && oct[2] == 10 {
                0
            } else if kind == "vpn" {
                1
            } else if kind == "lan" {
                2
            } else {
                3
            };
            let ip_str = ip.to_string();
            let host_port = format!("{ip_str}:{port}");
            let pad_url = format!("http://{ip_str}:{port}/pad{pin_query}");
            (
                rank,
                NetplayAddress {
                    ip: ip_str,
                    interface: iface,
                    kind: kind.into(),
                    host_port,
                    pad_url,
                },
            )
        })
        .collect();
    list.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.ip.cmp(&b.1.ip)));
    let mut out: Vec<NetplayAddress> = list.into_iter().map(|(_, addr)| addr).collect();
    if out.is_empty() {
        out.push(NetplayAddress {
            ip: "127.0.0.1".into(),
            interface: "loopback".into(),
            kind: "lan".into(),
            host_port: format!("127.0.0.1:{port}"),
            pad_url: format!("http://127.0.0.1:{port}/pad{pin_query}"),
        });
    }
    out
}

#[cfg(unix)]
fn collect_platform_ipv4_interfaces() -> Vec<(String, String, Ipv4Addr)> {
    let mut out = Vec::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut ifap) } != 0 {
        return out;
    }
    let mut cur = ifap;
    while !cur.is_null() {
        let ifa = unsafe { &*cur };
        let flags = ifa.ifa_flags as i32;
        let is_up = (flags & libc::IFF_UP) != 0;
        let is_loopback = (flags & libc::IFF_LOOPBACK) != 0;
        if is_up && !is_loopback && !ifa.ifa_addr.is_null() {
            let family = unsafe { (*ifa.ifa_addr).sa_family } as i32;
            if family == libc::AF_INET {
                let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                let name = if !ifa.ifa_name.is_null() {
                    unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) }
                        .to_string_lossy()
                        .into_owned()
                } else {
                    String::new()
                };
                out.push((name, String::new(), ip));
            }
        }
        cur = ifa.ifa_next;
    }
    unsafe { libc::freeifaddrs(ifap) };
    out
}

#[cfg(windows)]
fn collect_platform_ipv4_interfaces() -> Vec<(String, String, Ipv4Addr)> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    unsafe fn wide_ptr_to_string(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while unsafe { *ptr.add(len) } != 0 {
            len += 1;
            if len > 512 {
                break;
            }
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        String::from_utf16_lossy(slice)
    }

    let mut out = Vec::new();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len: u32 = 16 * 1024;
    let mut buf: Vec<u8> = vec![0u8; buf_len as usize];
    for _ in 0..3 {
        let ret = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut buf_len,
            )
        };
        if ret == ERROR_BUFFER_OVERFLOW {
            buf.resize(buf_len as usize, 0);
            continue;
        }
        if ret != NO_ERROR {
            return out;
        }
        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let adapter = unsafe { &*cur };
            // IfOperStatusUp == 1
            if adapter.OperStatus == 1 {
                let friendly = unsafe { wide_ptr_to_string(adapter.FriendlyName) };
                let desc = unsafe { wide_ptr_to_string(adapter.Description) };
                let mut ua = adapter.FirstUnicastAddress;
                while !ua.is_null() {
                    let addr = unsafe { &*ua };
                    if !addr.Address.lpSockaddr.is_null() {
                        let sa = unsafe { &*addr.Address.lpSockaddr };
                        if sa.sa_family == AF_INET {
                            let sin = unsafe { &*(addr.Address.lpSockaddr as *const SOCKADDR_IN) };
                            let ip = Ipv4Addr::from(u32::from_be(unsafe { sin.sin_addr.S_un.S_addr }));
                            out.push((friendly.clone(), desc.clone(), ip));
                        }
                    }
                    ua = addr.Next;
                }
            }
            cur = adapter.Next;
        }
        break;
    }
    out
}

#[cfg(not(any(unix, windows)))]
fn collect_platform_ipv4_interfaces() -> Vec<(String, String, Ipv4Addr)> {
    let mut out = Vec::new();
    for target in ["10.10.10.1:80", "8.8.8.8:80"] {
        if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0")
            && sock.connect(target).is_ok()
            && let Ok(SocketAddr::V4(v4)) = sock.local_addr()
        {
            out.push(("net0".into(), String::new(), *v4.ip()));
        }
    }
    out
}

struct ActiveHostRoom {
    port: u16,
    pin: Option<String>,
    host_seat: u8,
    max_players_override: Option<u8>,
    peers: Vec<NetplayPeerInfo>,
    peer_kicks: HashMap<String, oneshot::Sender<()>>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    server_handle: Option<tokio::task::JoinHandle<()>>,
    room_tx: broadcast::Sender<String>,
}

/// Manages the isolated `0.0.0.0` netplay host room for a `NesConsole`.
#[derive(Clone)]
pub struct NetplayRoomManager {
    state: Arc<Mutex<Option<ActiveHostRoom>>>,
}

impl Default for NetplayRoomManager {
    fn default() -> Self {
        Self::new()
    }
}

impl NetplayRoomManager {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_hosting(&self) -> bool {
        self.state
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false)
    }

    pub fn host_seat(&self) -> u8 {
        self.state
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|r| r.host_seat))
            .unwrap_or(1)
    }

    pub fn peer_count(&self) -> usize {
        self.state
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|r| r.peers.len()))
            .unwrap_or(0)
    }

    pub fn status(&self, system: &str) -> NetplayStatus {
        let guard = self.state.lock().expect("netplay room lock");
        let Some(room) = guard.as_ref() else {
            return NetplayStatus {
                max_players: default_max_players_for_system(system),
                ..NetplayStatus::default()
            };
        };
        let max_players = room
            .max_players_override
            .unwrap_or_else(|| default_max_players_for_system(system))
            .clamp(1, 4);
        let addresses = enumerate_local_ipv4_addresses(room.port, room.pin.as_deref());
        NetplayStatus {
            mode: "host".into(),
            port: room.port,
            pin: room.pin.clone(),
            max_players,
            host_seat: room.host_seat,
            addresses,
            peers: room.peers.clone(),
            target_addr: None,
            connection_state: "connected".into(),
            my_seat: room.host_seat,
            my_peer_id: Some("host".into()),
            rtt_ms: None,
            last_error: None,
        }
    }

    pub fn start_room(
        &self,
        console: NesConsole,
        port: u16,
        pin: Option<String>,
        max_players_override: Option<u8>,
    ) -> Result<NetplayStatus> {
        let clean_pin = match pin.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) {
            Some(p) => {
                if !(4..=6).contains(&p.len()) || !p.chars().all(|c| c.is_ascii_alphanumeric()) {
                    bail!("房间 PIN 码须为 4~6 位字母或数字");
                }
                Some(p)
            }
            None => None,
        };
        self.stop_room(&console);

        let std_listener = std::net::TcpListener::bind(("0.0.0.0", port))
            .with_context(|| format!("无法监听联机端口 0.0.0.0:{port}"))?;
        std_listener
            .set_nonblocking(true)
            .context("set netplay listener nonblocking")?;
        let actual_port = std_listener
            .local_addr()
            .context("read bound netplay port")?
            .port();

        let rt = netplay_rt_handle();
        let tokio_listener = {
            let _enter = rt.enter();
            tokio::net::TcpListener::from_std(std_listener)
                .context("adopt netplay TcpListener into tokio")?
        };

        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let (room_tx, _) = broadcast::channel::<String>(16);

        let router = isolated_game_router(console.clone(), self.clone());
        let server_handle = rt.spawn(async move {
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            let _ = axum::serve(tokio_listener, service)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                })
                .await;
        });

        let system = console.current_system_name();
        {
            let mut guard = self.state.lock().expect("netplay room lock");
            *guard = Some(ActiveHostRoom {
                port: actual_port,
                pin: clean_pin,
                host_seat: 1,
                max_players_override: max_players_override.map(|v| v.clamp(1, 4)),
                peers: Vec::new(),
                peer_kicks: HashMap::new(),
                shutdown_tx: Some(shutdown_tx),
                server_handle: Some(server_handle),
                room_tx,
            });
        }
        Ok(self.status(&system))
    }

    pub fn stop_room(&self, console: &NesConsole) {
        let taken = {
            let mut guard = self.state.lock().expect("netplay room lock");
            guard.take()
        };
        if let Some(mut room) = taken {
            for peer in &room.peers {
                console.remove_all_pad_sources_for(&peer.peer_id);
            }
            for (_, kick) in room.peer_kicks.drain() {
                let _ = kick.send(());
            }
            if let Some(tx) = room.shutdown_tx.take() {
                let _ = tx.send(());
            }
            if let Some(handle) = room.server_handle.take() {
                handle.abort();
            }
        }
    }

    pub fn host_assign_seat(
        &self,
        console: &NesConsole,
        target: &str,
        new_seat: u8,
    ) -> Result<NetplayStatus> {
        if new_seat > 4 {
            bail!("座位号必须在 0（观战）~ 4（4P）之间");
        }
        let system = console.current_system_name();
        let (cleared_peers, broadcast_msg) = {
            let mut guard = self.state.lock().expect("netplay room lock");
            let Some(room) = guard.as_mut() else {
                bail!("当前未开启联机房间");
            };
            let max_p = room
                .max_players_override
                .unwrap_or_else(|| default_max_players_for_system(&system))
                .clamp(1, 4);
            if new_seat > max_p {
                bail!("当前模式最多支持 {max_p}P（可设为 0 观战）");
            }
            let mut cleared = Vec::new();
            if target == "host" {
                let old_seat = room.host_seat;
                if old_seat != new_seat {
                    if new_seat > 0
                        && let Some(other) = room.peers.iter_mut().find(|p| p.seat == new_seat)
                    {
                        cleared.push(other.peer_id.clone());
                        other.seat = old_seat;
                    }
                    room.host_seat = new_seat;
                }
            } else {
                let Some(idx) = room.peers.iter().position(|p| p.peer_id == target) else {
                    bail!("找不到在线玩家：{target}");
                };
                let old_seat = room.peers[idx].seat;
                if old_seat != new_seat {
                    cleared.push(room.peers[idx].peer_id.clone());
                    if new_seat > 0 {
                        if room.host_seat == new_seat {
                            room.host_seat = old_seat;
                        } else if let Some(other_idx) =
                            room.peers.iter().position(|p| p.seat == new_seat)
                            && other_idx != idx
                        {
                            cleared.push(room.peers[other_idx].peer_id.clone());
                            room.peers[other_idx].seat = old_seat;
                        }
                    }
                    room.peers[idx].seat = new_seat;
                }
            }
            let msg = build_room_broadcast_json(room, console, &system);
            let _ = room.room_tx.send(msg.clone());
            (cleared, msg)
        };
        let _ = broadcast_msg;
        for pid in cleared_peers {
            console.remove_all_pad_sources_for(&pid);
        }
        console.remove_all_pad_sources_for("local");
        Ok(self.status(&system))
    }

    pub fn notify_console_changed(&self, console: &NesConsole) {
        let system = console.current_system_name();
        let guard = self.state.lock().expect("netplay room lock");
        if let Some(room) = guard.as_ref() {
            let msg = build_room_broadcast_json(room, console, &system);
            let _ = room.room_tx.send(msg);
        }
    }

    fn verify_pin(&self, provided: Option<&str>) -> bool {
        let guard = self.state.lock().expect("netplay room lock");
        let Some(room) = guard.as_ref() else {
            return false;
        };
        match room.pin.as_deref() {
            None => true,
            Some(expected) => provided.map(str::trim) == Some(expected),
        }
    }

    fn register_peer(
        &self,
        console: &NesConsole,
        name: String,
        client_kind: String,
        requested_seat: Option<u8>,
        remote_addr: String,
    ) -> Option<(
        String,
        u8,
        broadcast::Receiver<String>,
        oneshot::Receiver<()>,
        String,
    )> {
        let system = console.current_system_name();
        let mut guard = self.state.lock().expect("netplay room lock");
        let room = guard.as_mut()?;
        if room.peers.len() >= MAX_NETPLAY_PEERS {
            return None;
        }
        let max_p = room
            .max_players_override
            .unwrap_or_else(|| default_max_players_for_system(&system))
            .clamp(1, 4);

        let is_taken = |s: u8, host_seat: u8, peers: &[NetplayPeerInfo]| -> bool {
            s > 0 && (host_seat == s || peers.iter().any(|p| p.seat == s))
        };

        let seat = match requested_seat {
            Some(0) => 0,
            Some(s) if s <= max_p && !is_taken(s, room.host_seat, &room.peers) => s,
            _ => (1..=max_p)
                .find(|&s| !is_taken(s, room.host_seat, &room.peers))
                .unwrap_or(0),
        };

        let seq = NEXT_PEER_SEQ.fetch_add(1, Ordering::Relaxed);
        let peer_id = format!("np:{seq}");
        let display_name = if name.trim().is_empty() {
            if client_kind == "browser" {
                format!("网页手柄 #{seq}")
            } else {
                format!("桌面玩家 #{seq}")
            }
        } else {
            name.trim().chars().take(24).collect()
        };

        let (kick_tx, kick_rx) = oneshot::channel();
        room.peers.push(NetplayPeerInfo {
            peer_id: peer_id.clone(),
            name: display_name,
            client_kind,
            seat,
            remote_addr,
        });
        room.peer_kicks.insert(peer_id.clone(), kick_tx);
        let rx = room.room_tx.subscribe();
        let room_json = build_room_broadcast_json(room, console, &system);
        let _ = room.room_tx.send(room_json.clone());
        Some((peer_id, seat, rx, kick_rx, room_json))
    }

    fn peer_request_seat(
        &self,
        console: &NesConsole,
        peer_id: &str,
        requested: u8,
    ) -> Result<u8, String> {
        let system = console.current_system_name();
        let res = {
            let mut guard = self.state.lock().expect("netplay room lock");
            let Some(room) = guard.as_mut() else {
                return Err("联机房间已关闭".into());
            };
            let max_p = room
                .max_players_override
                .unwrap_or_else(|| default_max_players_for_system(&system))
                .clamp(1, 4);
            if requested > max_p {
                return Err(format!("当前游戏最多支持 {max_p}P，或切换为观战"));
            }
            let Some(idx) = room.peers.iter().position(|p| p.peer_id == peer_id) else {
                return Err("未找到在线会话".into());
            };
            if requested > 0 {
                let taken_by_host = room.host_seat == requested;
                let taken_by_other = room
                    .peers
                    .iter()
                    .enumerate()
                    .any(|(i, p)| i != idx && p.seat == requested);
                if taken_by_host || taken_by_other {
                    return Err(format!("{requested}P 座位已被占用，可先观战或请房主换座"));
                }
            }
            room.peers[idx].seat = requested;
            let msg = build_room_broadcast_json(room, console, &system);
            let _ = room.room_tx.send(msg);
            Ok(requested)
        };
        if res.is_ok() {
            console.remove_all_pad_sources_for(peer_id);
        }
        res
    }

    fn current_peer_seat(&self, peer_id: &str) -> u8 {
        self.state
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref()
                    .and_then(|r| r.peers.iter().find(|p| p.peer_id == peer_id).map(|p| p.seat))
            })
            .unwrap_or(0)
    }

    fn unregister_peer(&self, console: &NesConsole, peer_id: &str) {
        console.remove_all_pad_sources_for(peer_id);
        let system = console.current_system_name();
        let mut guard = self.state.lock().expect("netplay room lock");
        if let Some(room) = guard.as_mut() {
            room.peers.retain(|p| p.peer_id != peer_id);
            room.peer_kicks.remove(peer_id);
            let msg = build_room_broadcast_json(room, console, &system);
            let _ = room.room_tx.send(msg);
        }
    }
}

fn build_room_broadcast_json(room: &ActiveHostRoom, console: &NesConsole, system: &str) -> String {
    let (loaded, rom_name, paused) = console.room_meta_for_netplay();
    let max_p = room
        .max_players_override
        .unwrap_or_else(|| default_max_players_for_system(system))
        .clamp(1, 4);
    json!({
        "type": "room",
        "loaded": loaded,
        "system": system,
        "rom_name": rom_name,
        "paused": paused,
        "max_players": max_p,
        "host_seat": room.host_seat,
        "peers": room.peers,
    })
    .to_string()
}

#[derive(Clone)]
struct IsolatedAppState {
    console: NesConsole,
    manager: NetplayRoomManager,
}

/// Build the strictly isolated Axum router for the public/LAN/VPN netplay port.
/// Mounts ONLY `/`, `/pad`, and `/ws` — zero QuickAgent AI, file, terminal, or MCP routes.
pub fn isolated_game_router(console: NesConsole, manager: NetplayRoomManager) -> Router {
    let state = IsolatedAppState { console, manager };
    Router::new()
        .route("/", get(get_isolated_pad))
        .route("/pad", get(get_isolated_pad))
        .route("/ws", get(ws_isolated_netplay))
        .with_state(state)
}

async fn get_isolated_pad() -> Html<&'static str> {
    Html(MOBILE_PAD_HTML)
}

async fn ws_isolated_netplay(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    State(state): State<IsolatedAppState>,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let pin = q.get("pin").map(String::as_str);
    if !state.manager.verify_pin(pin) {
        return (StatusCode::FORBIDDEN, "房间 PIN 码错误或房间已关闭").into_response();
    }
    if state.manager.peer_count() >= MAX_NETPLAY_PEERS {
        return (StatusCode::SERVICE_UNAVAILABLE, "联机房间人数已满（最多 16 人）").into_response();
    }
    let ws = match ws {
        Ok(ws) => ws,
        Err(rej) => return rej.into_response(),
    };
    let client_kind = match q.get("mode").map(String::as_str) {
        Some("desktop") => "desktop".to_owned(),
        _ => "browser".to_owned(),
    };
    let name = q.get("name").cloned().unwrap_or_default();
    let requested_seat = q
        .get("seat")
        .or_else(|| q.get("player"))
        .and_then(|s| s.parse::<u8>().ok())
        .filter(|&n| n <= 4);
    let remote_ip = addr.ip().to_string();

    ws.on_upgrade(move |socket| {
        handle_isolated_ws_peer(socket, state, name, client_kind, requested_seat, remote_ip)
    })
}

async fn handle_isolated_ws_peer(
    socket: WebSocket,
    state: IsolatedAppState,
    name: String,
    client_kind: String,
    requested_seat: Option<u8>,
    remote_ip: String,
) {
    let Some((peer_id, initial_seat, mut room_rx, mut kick_rx, initial_room_json)) = state
        .manager
        .register_peer(&state.console, name, client_kind.clone(), requested_seat, remote_ip)
    else {
        return;
    };

    let is_desktop = client_kind == "desktop";
    let (mut sender, mut receiver) = socket.split();
    let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<String>();

    // Send immediate welcome message + initial room state + initial frame
    let welcome = serde_json::from_str::<Value>(&initial_room_json)
        .map(|room_val| {
            json!({
                "type": "welcome",
                "peer_id": peer_id,
                "seat": initial_seat,
                "room": room_val,
            })
            .to_string()
        })
        .unwrap_or_else(|_| initial_room_json.clone());
    let _ = sender.send(WsMsg::Text(welcome.into())).await;

    if is_desktop {
        if let Some(pkt) = state.console.encode_current_raw_video_packet() {
            let _ = sender.send(WsMsg::Binary(pkt.into())).await;
        }
    } else if let Ok(png) = state.console.render_native_frame_png() {
        let _ = sender.send(WsMsg::Binary(png.into())).await;
    }

    let mut raw_frame_rx = state.console.subscribe_netplay_raw_frames();
    let mut audio_rx = state.console.subscribe_netplay_audio();
    let mut png_frame_rx = state.console.subscribe_ws_frames();

    let send_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut kick_rx => {
                    let _ = sender.send(WsMsg::Close(None)).await;
                    break;
                }
                ctrl = ctrl_rx.recv() => {
                    match ctrl {
                        Some(txt) => {
                            if sender.send(WsMsg::Text(txt.into())).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    }
                }
                room = room_rx.recv() => {
                    match room {
                        Ok(txt) => {
                            if sender.send(WsMsg::Text(txt.into())).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                pkt = raw_frame_rx.recv(), if is_desktop => {
                    match pkt {
                        Ok(bytes) => {
                            if sender.send(WsMsg::Binary(bytes.as_ref().clone().into())).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                aud = audio_rx.recv(), if is_desktop => {
                    match aud {
                        Ok(bytes) => {
                            if sender.send(WsMsg::Binary(bytes.as_ref().clone().into())).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                png = png_frame_rx.recv(), if !is_desktop => {
                    match png {
                        Ok(bytes) => {
                            if sender.send(WsMsg::Binary(bytes.as_ref().clone().into())).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        match msg {
            WsMsg::Text(txt) => {
                let Ok(val) = serde_json::from_str::<Value>(&txt) else {
                    continue;
                };
                match val["type"].as_str() {
                    Some("ping") => {
                        let ts = val["ts"].as_u64().unwrap_or(0);
                        let _ = ctrl_tx.send(json!({ "type": "pong", "ts": ts }).to_string());
                    }
                    Some("set_seat") => {
                        if let Some(req) = val["seat"].as_u64().filter(|&n| n <= 4) {
                            match state.manager.peer_request_seat(
                                &state.console,
                                &peer_id,
                                req as u8,
                            ) {
                                Ok(new_seat) => {
                                    let _ = ctrl_tx.send(
                                        json!({
                                            "type": "seat_assigned",
                                            "peer_id": peer_id,
                                            "seat": new_seat
                                        })
                                        .to_string(),
                                    );
                                }
                                Err(err) => {
                                    let _ = ctrl_tx.send(
                                        json!({ "type": "error", "message": err }).to_string(),
                                    );
                                }
                            }
                        }
                    }
                    Some("macro") => {
                        let seat = state.manager.current_peer_seat(&peer_id);
                        if (1..=4).contains(&seat)
                            && let Some(name) = val["name"].as_str()
                        {
                            let _ = state.console.trigger_macro_for_seat(seat, name);
                        }
                    }
                    Some("press") => {
                        let seat = state.manager.current_peer_seat(&peer_id);
                        if (1..=4).contains(&seat) {
                            let mask = val["mask"].as_u64().unwrap_or(0) as u16;
                            let frames = val["frames"].as_u64().unwrap_or(10).clamp(1, 30) as u32;
                            let _ = state.console.press_for_seat_frames(seat, mask, frames);
                        }
                    }
                    Some("input") | None => {
                        let seat = state.manager.current_peer_seat(&peer_id);
                        if (1..=4).contains(&seat) {
                            let mask = val["mask"].as_u64().unwrap_or(0) as u16;
                            state.console.set_remote_pad_source(seat, &peer_id, mask);
                        }
                    }
                    _ => {}
                }
            }
            WsMsg::Close(_) => break,
            _ => {}
        }
    }

    send_task.abort();
    state.manager.unregister_peer(&state.console, &peer_id);
}

/// Parse user-entered host address (`10.10.10.120:49321`, `http://.../pad?pin=1234`, `ws://...`)
/// into a canonical `(display_target, ws_url, extracted_pin)`.
pub fn build_guest_ws_url(
    raw_addr: &str,
    pin: Option<&str>,
    name: Option<&str>,
    seat: Option<u8>,
) -> Result<(String, String, Option<String>)> {
    let trimmed = raw_addr.trim();
    if trimmed.is_empty() {
        bail!("请输入房主联机地址（例如 10.10.10.120:49321）");
    }
    let mut extracted_pin = pin
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let (scheme, host_port) = if let Some(rest) = trimmed.strip_prefix("wss://") {
        ("wss", rest)
    } else if let Some(rest) = trimmed.strip_prefix("ws://") {
        ("ws", rest)
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        ("wss", rest)
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        ("ws", rest)
    } else {
        ("ws", trimmed)
    };

    let (authority, query_part) = if let Some((before_q, q)) = host_port.split_once('?') {
        (before_q, Some(q))
    } else {
        (host_port, None)
    };
    let authority = authority.split('/').next().unwrap_or("").trim();
    if authority.is_empty() || !authority.contains(':') {
        bail!("房间地址需包含端口（例如 10.10.10.120:49321）");
    }
    if extracted_pin.is_none()
        && let Some(q) = query_part
    {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && k == "pin"
                && !v.trim().is_empty()
            {
                extracted_pin = Some(v.trim().to_owned());
            }
        }
    }

    let mut params = vec!["mode=desktop".to_owned()];
    if let Some(ref p) = extracted_pin {
        params.push(format!("pin={}", percent_encode_query(p)));
    }
    if let Some(n) = name.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(format!("name={}", percent_encode_query(n)));
    }
    if let Some(s) = seat.filter(|&s| s <= 4) {
        params.push(format!("seat={s}"));
    }

    let ws_url = format!("{scheme}://{authority}/ws?{}", params.join("&"));
    Ok((authority.to_owned(), ws_url, extracted_pin))
}

fn percent_encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn ping_error_from_ws_err(err: &impl std::fmt::Display) -> String {
    let msg = err.to_string();
    if msg.contains("403") || msg.contains("Forbidden") {
        "房间 PIN 码错误或已被房主拒绝".into()
    } else if msg.contains("Connection refused") || msg.contains("10061") {
        "无法连接到房主：端口未开启或防火墙拦截".into()
    } else if msg.contains("timed out") || msg.contains("10060") {
        "连接房主超时：请确认双方在同一 OpenVPN / 局域网且防火墙放行".into()
    } else {
        format!("联机连接中断：{msg}")
    }
}

pub fn netplay_host_error(msg: impl Into<String>) -> anyhow::Error {
    anyhow!(msg.into())
}
