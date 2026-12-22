//! HTTP client and DTOs for the built-in Pure-Rust NES/Famicom Retro Console (`/agent/nes/*`).

use crate::KernelClient;
use anyhow::{Context, Result, bail};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NesSnapshot {
    pub loaded: bool,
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
    pub remote_p1_count: usize,
    pub remote_p2_count: usize,
    pub save_slots: [bool; 4],
    pub audio_available: bool,
    pub notice: Option<String>,
}

impl KernelClient {
    pub fn nes_state(&self) -> Result<NesSnapshot> {
        let val: Value = self.get_json("/agent/nes/state", false)?;
        serde_json::from_value(val).context("invalid /agent/nes/state response")
    }

    pub fn nes_action(&self, payload: &Value) -> Result<NesSnapshot> {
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

    /// Fetch raw `256x240x4` RGBA frame bytes directly (zero PNG overhead for 60 FPS desktop playback).
    pub fn nes_frame_rgba(&self) -> Result<(u64, Vec<u8>)> {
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
        let bytes = resp.bytes().context("read NES frame bytes")?.to_vec();
        Ok((seq, bytes))
    }

    /// Build the shareable Mobile/Browser 2P Gamepad URL (`/agent/nes/pad`).
    pub fn nes_mobile_pad_url(&self) -> String {
        format!("{}/agent/nes/pad", self.base_url.trim_end_matches('/'))
    }
}
