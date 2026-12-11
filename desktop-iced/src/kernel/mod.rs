#![allow(dead_code)]
//! Desktop DTOs and typed client for the QuickAgent bridge.

use anyhow::Result;
use std::path::PathBuf;

mod client_chat;
pub(crate) use client_chat::decode_event;
mod client_workbenches;
mod db;
mod db_diagnostics;
mod downloads;
mod extractors;
mod git;
#[cfg(all(unix, not(target_os = "macos")))]
mod linux_clipboard;
mod links_and_diff;
mod memory;
mod os_and_paths;
mod types_and_parsers;
mod usage;
#[cfg(test)]
mod tests;

pub use db::*;
pub(crate) use db_diagnostics::{DbHttpError, ensure_db_diagnostics_dir};
pub use downloads::*;
pub use extractors::*;
pub use git::*;
pub use links_and_diff::*;
pub use memory::*;
pub use os_and_paths::*;
pub use types_and_parsers::*;
pub use usage::*;

/// Cross-platform QuickAgent desktop data directory (`com.grow.agent`).
pub fn desktop_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("com.grow.agent");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("com.grow.agent");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("com.grow.agent");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("com.grow.agent");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("com.grow.agent");
        }
    }
    std::env::temp_dir().join("com.grow.agent")
}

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
        f.debug_struct("KernelClient").field("base_url", &self.base_url).finish()
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct SendReceipt {
    pub turn: Option<u64>,
    pub seq: Option<i64>,
}

pub fn kernel_url_override() -> Option<String> {
    std::env::var("QUICKAGENT_KERNEL_URL").ok().filter(|url| !url.trim().is_empty())
}

impl KernelClient {
    #[cfg(test)]
    pub(crate) fn test_client() -> Self {
        Self::test_client_at("http://127.0.0.1:1")
    }

    #[cfg(test)]
    pub(crate) fn test_client_at(url: &str) -> Self {
        let url = url.to_owned();
        let bridge = std::thread::spawn(move || quickagent_bridge::Bridge::remote_unchecked(&url).unwrap())
            .join().unwrap();
        Self { bridge }
    }

    pub fn connect_url(url: &str) -> Result<Self> {
        Ok(Self { bridge: quickagent_bridge::Bridge::remote_http(url)? })
    }

    pub async fn connect(remote_url: Option<String>) -> Result<Self> {
        let workspace = desktop_data_dir().join("workspace");
        let bridge = quickagent_bridge::Bridge::connect(workspace, remote_url).await?;
        Ok(Self { bridge })
    }
}
