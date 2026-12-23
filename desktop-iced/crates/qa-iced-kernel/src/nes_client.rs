//! HTTP client and DTOs for the built-in Pure-Rust NES/Famicom Retro Console (`/agent/nes/*`).

use crate::KernelClient;
use anyhow::{Context, Result, bail};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

fn default_system() -> String {
    "nes".into()
}
fn default_frame_width() -> u32 {
    256
}
fn default_frame_height() -> u32 {
    240
}

fn default_netplay_mode() -> String {
    "off".into()
}
fn default_max_players() -> u8 {
    2
}
fn default_host_seat() -> u8 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetplayAddress {
    pub ip: String,
    pub interface: String,
    pub kind: String,
    pub host_port: String,
    pub pad_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetplayPeerInfo {
    pub peer_id: String,
    pub name: String,
    pub client_kind: String,
    pub seat: u8,
    #[serde(default)]
    pub remote_addr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetplayStatus {
    #[serde(default = "default_netplay_mode")]
    pub mode: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub pin: Option<String>,
    #[serde(default = "default_max_players")]
    pub max_players: u8,
    #[serde(default = "default_host_seat")]
    pub host_seat: u8,
    #[serde(default)]
    pub addresses: Vec<NetplayAddress>,
    #[serde(default)]
    pub peers: Vec<NetplayPeerInfo>,
    #[serde(default)]
    pub target_addr: Option<String>,
    #[serde(default)]
    pub connection_state: String,
    #[serde(default)]
    pub my_seat: u8,
    #[serde(default)]
    pub my_peer_id: Option<String>,
    #[serde(default)]
    pub rtt_ms: Option<u32>,
    #[serde(default)]
    pub last_error: Option<String>,
}

impl Default for NetplayStatus {
    fn default() -> Self {
        Self {
            mode: default_netplay_mode(),
            port: 0,
            pin: None,
            max_players: default_max_players(),
            host_seat: default_host_seat(),
            addresses: Vec::new(),
            peers: Vec::new(),
            target_addr: None,
            connection_state: "disconnected".into(),
            my_seat: 0,
            my_peer_id: None,
            rtt_ms: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NesSnapshot {
    pub loaded: bool,
    #[serde(default = "default_system")]
    pub system: String,
    #[serde(default = "default_frame_width")]
    pub frame_width: u32,
    #[serde(default = "default_frame_height")]
    pub frame_height: u32,
    pub rom_name: String,
    pub rom_path: Option<String>,
    pub is_demo: bool,
    pub paused: bool,
    pub muted: bool,
    pub filter: String,
    pub speed: f32,
    pub frame_count: u64,
    pub p1_mask: u16,
    pub p2_mask: u16,
    #[serde(default)]
    pub p3_mask: u16,
    #[serde(default)]
    pub p4_mask: u16,
    pub remote_p1_count: usize,
    pub remote_p2_count: usize,
    pub save_slots: [bool; 4],
    #[serde(default)]
    pub battery_backed: bool,
    #[serde(default)]
    pub save_dir: Option<String>,
    pub audio_available: bool,
    pub notice: Option<String>,
    #[serde(default)]
    pub netplay: NetplayStatus,
    #[serde(default)]
    pub arcade_core_available: bool,
    #[serde(default)]
    pub arcade_core_hint: Option<String>,
    #[serde(default = "default_facing_right")]
    pub p1_facing_right: bool,
}

fn default_facing_right() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NesRomEntry {
    pub name: String,
    pub path: String,
    #[serde(default = "default_system")]
    pub system: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub mapper: u16,
    #[serde(default)]
    pub battery_backed: bool,
    #[serde(default)]
    pub has_save: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NesLibrarySnapshot {
    pub dir: Option<String>,
    #[serde(default)]
    pub gba_dir: Option<String>,
    #[serde(default)]
    pub arcade_dir: Option<String>,
    #[serde(default)]
    pub roms: Vec<NesRomEntry>,
}

impl KernelClient {
    pub fn is_embedded(&self) -> bool {
        self.bridge.is_embedded()
    }

    pub fn nes_set_input_direct(&self, player: u8, source: &str, mask: u16) -> bool {
        self.bridge.nes_set_input_direct(player, source, mask)
    }

    pub fn nes_trigger_macro_direct(&self, name: &str) -> bool {
        self.bridge
            .nes_action_direct(&json!({ "action": "macro", "name": name }))
            .is_some()
    }

    pub fn nes_latest_frame_direct(
        &self,
        last_seq: u64,
    ) -> Option<Option<(u64, u32, u32, Arc<Vec<u8>>)>> {
        self.bridge.nes_latest_frame_direct(last_seq)
    }

    pub fn nes_state(&self) -> Result<NesSnapshot> {
        if let Some(val) = self.bridge.nes_state_direct() {
            return serde_json::from_value(val).context("invalid direct NES state response");
        }
        let val: Value = self.get_json("/agent/nes/state", false)?;
        serde_json::from_value(val).context("invalid /agent/nes/state response")
    }

    pub fn nes_library(&self) -> Result<NesLibrarySnapshot> {
        if let Some(val) = self.bridge.nes_library_direct() {
            return serde_json::from_value(val).context("invalid direct NES library response");
        }
        let val: Value = self.get_json("/agent/nes/library", false)?;
        serde_json::from_value(val).context("invalid /agent/nes/library response")
    }

    pub fn nes_set_library_dir(&self, dir: &str) -> Result<NesLibrarySnapshot> {
        let payload = json!({ "action": "set_library_dir", "dir": dir });
        if let Some(res) = self.bridge.nes_action_direct(&payload) {
            let val = res?;
            return serde_json::from_value(val).context("invalid direct set_library_dir response");
        }
        let val: Value = self.send_json(Method::POST, "/agent/nes/action", &payload, false)?;
        if let Some(err) = val["error"].as_str() {
            bail!("{err}");
        }
        serde_json::from_value(val).context("invalid set_library_dir response")
    }

    pub fn nes_action(&self, payload: &Value) -> Result<NesSnapshot> {
        if let Some(res) = self.bridge.nes_action_direct(payload) {
            let val = res?;
            let target = if val.get("state").is_some() {
                val["state"].clone()
            } else {
                val
            };
            return serde_json::from_value(target).context("invalid direct NES action response");
        }
        let val: Value = self.send_json(Method::POST, "/agent/nes/action", payload, false)?;
        if let Some(err) = val["error"].as_str() {
            bail!("{err}");
        }
        let target = if val.get("state").is_some() {
            val["state"].clone()
        } else {
            val
        };
        serde_json::from_value(target).context("invalid /agent/nes/action response")
    }

    pub fn nes_send_input(&self, player: u8, source: &str, mask: u16) -> Result<()> {
        let url = format!("{}/agent/nes/input", self.base_url.trim_end_matches('/'));
        let resp = self
            .http()?
            .post(url)
            .json(&json!({ "player": player, "source": source, "mask": mask }))
            .send()
            .context("POST /agent/nes/input failed")?;
        if !resp.status().is_success() {
            bail!("POST /agent/nes/input HTTP {}", resp.status());
        }
        Ok(())
    }

    /// Fetch raw RGBA frame bytes (`256x240` for FC/NES or `240x160` for GBA) directly.
    pub fn nes_frame_rgba(&self) -> Result<(u64, u32, u32, Vec<u8>)> {
        let url = format!("{}/agent/nes/frame.rgba", self.base_url.trim_end_matches('/'));
        let resp = self
            .http()?
            .get(url)
            .send()
            .context("GET /agent/nes/frame.rgba failed")?;
        if !resp.status().is_success() {
            bail!("GET /agent/nes/frame.rgba HTTP {}", resp.status());
        }
        let seq = resp
            .headers()
            .get("x-nes-frame-seq")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let width = resp
            .headers()
            .get("x-nes-frame-width")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(256);
        let height = resp
            .headers()
            .get("x-nes-frame-height")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(240);
        let bytes = resp.bytes().context("read retro frame bytes")?.to_vec();
        Ok((seq, width, height, bytes))
    }

    /// Build the shareable Mobile/Browser 2P Gamepad URL (`/agent/nes/pad`).
    pub fn nes_mobile_pad_url(&self) -> String {
        format!("{}/agent/nes/pad", self.base_url.trim_end_matches('/'))
    }
}
