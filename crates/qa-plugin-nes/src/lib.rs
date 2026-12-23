//! Pure-Rust NES / Famicom Retro Console Engine (`qa-plugin-nes`).
//!
//! Architecture:
//! - `model`: bitmask buttons, serializable console snapshots, and video/netplay types
//! - `demo_rom`: 100% original hand-assembled 6502 NROM cartridge (2-player interactive demo + chiptune audio)
//! - `audio`: zero-C-dev-dep cross-platform 44.1 kHz chiptune output (WASAPI / CoreAudio / Linux dlopen PulseAudio)
//! - `console`: `NesConsole` owning `tetanes_core::ControlDeck`, 60 Hz frame ticker, multi-source 1P/2P mux, 4 save slots
//! - `pad_html`: responsive Famicom red-and-gold mobile/browser 2P virtual gamepad + live screen
//! - `routes`: Axum HTTP + WebSocket routes (`/agent/nes/*`)

pub mod arcade_macros;
pub mod audio;
pub mod cartridge;
pub mod console;
pub mod dd2_combo;
pub mod demo_rom;
pub mod gba;
pub mod libretro;
pub mod model;
pub mod netplay;
pub mod netplay_client;
pub mod pad_html;
pub mod routes;
pub mod saves;
pub mod xbrz;

pub use console::NesConsole;
pub use model::{
    NES_HEIGHT, NES_WIDTH, NesButton, NesSnapshot, NetplayAddress, NetplayPeerInfo, NetplayStatus,
};

#[cfg(test)]
mod tests;
