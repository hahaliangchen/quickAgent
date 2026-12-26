#![allow(dead_code)]
//! Desktop DTOs, typed HTTP/SSE client, Git workbench, clipboard, storage, and filesystem helpers.

use anyhow::Result;
use std::sync::OnceLock;

pub(crate) use qa_iced_core::theme;
pub use quickagent_bridge::studio3d::Request as Studio3DRequest;

static RESTART_CMD_HOOK: OnceLock<fn(&mut std::process::Command)> = OnceLock::new();

pub fn register_restart_command_hook(hook: fn(&mut std::process::Command)) {
    let _ = RESTART_CMD_HOOK.set(hook);
}

pub(crate) fn reset_restart_command(cmd: &mut std::process::Command) {
    if let Some(hook) = RESTART_CMD_HOOK.get() {
        hook(cmd);
    } else {
        gpu_guard::reset_command(cmd);
    }
}

pub mod gpu_guard;
pub mod tool_format_core;
pub mod weather;

pub mod client_chat;
pub use client_chat::decode_event;
pub mod client_workbenches;
pub mod db_client;
pub use db_client::*;
pub mod db_diagnostics;
pub use db_diagnostics::{DbHttpError, db_diagnostics_dir, ensure_db_diagnostics_dir};
pub mod downloads;
pub mod extractors;
pub mod git;
#[cfg(all(unix, not(target_os = "macos")))]
pub mod linux_clipboard;
pub mod image_clipboard;
pub use image_clipboard::copy_image;
pub mod import;
pub mod links_and_diff;
pub mod medical_client;
pub mod memory;
pub mod nes_client;
pub mod os_and_paths;
pub mod soulsmod_client;
pub mod storage_root;
pub mod types_and_parsers;
pub mod updater;
pub mod usage;
pub mod workspace_fs;

pub use downloads::*;
pub use extractors::*;
pub use git::*;
pub use import::*;
pub use links_and_diff::*;
pub use medical_client::*;
pub use memory::*;
pub use nes_client::*;
pub use os_and_paths::*;
pub use storage_root::*;
pub use types_and_parsers::*;
pub use updater::*;
pub use usage::*;
pub use workspace_fs::*;

#[derive(Clone)]
pub struct KernelClient {
    bridge: quickagent_bridge::Bridge,
}

impl std::ops::Deref for KernelClient {
    type Target = quickagent_bridge::Bridge;

    fn deref(&self) -> &Self::Target {
        &self.bridge
    }
}

impl std::fmt::Debug for KernelClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KernelClient")
            .field("base_url", &self.base_url)
            .finish()
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct SendReceipt {
    pub turn: Option<u64>,
    pub seq: Option<i64>,
}

pub fn kernel_url_override() -> Option<String> {
    std::env::var("QUICKAGENT_KERNEL_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
}

impl KernelClient {
    pub fn test_client() -> Self {
        Self::test_client_at("http://127.0.0.1:1")
    }

    pub fn test_client_at(url: &str) -> Self {
        let url = url.to_owned();
        let bridge =
            std::thread::spawn(move || quickagent_bridge::Bridge::remote_unchecked(&url).unwrap())
                .join()
                .unwrap();
        Self { bridge }
    }

    pub fn connect_url(url: &str) -> Result<Self> {
        Ok(Self {
            bridge: quickagent_bridge::Bridge::remote_http(url)?,
        })
    }

    pub async fn connect(remote_url: Option<String>) -> Result<Self> {
        let workspace = desktop_data_dir().join("workspace");
        let config_path = Some(desktop_config_dir().join("providers.yml"));
        let is_embedded = remote_url.is_none();
        let bridge = quickagent_bridge::Bridge::connect_with_config(
            workspace.clone(),
            config_path,
            remote_url,
        )
        .await?;
        if is_embedded {
            write_runtime_port_file(&bridge.base_url, &workspace);
        }
        Ok(Self { bridge })
    }
}
