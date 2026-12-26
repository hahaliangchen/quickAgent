//! HTTP client for SoulsMod Studio (`/api/soulsmod/*`) on `KernelClient`.

use crate::KernelClient;
use anyhow::{Context, Result, bail};
use reqwest::Method;
use serde_json::Value;

impl KernelClient {
    pub fn soulsmod_get_state(&self) -> Result<Value> {
        let val: Value = self.get_json("/api/soulsmod/state", false)?;
        if let Some(err) = val["error"].as_str() {
            bail!("{err}");
        }
        Ok(val)
    }

    pub fn soulsmod_action(&self, payload: Value) -> Result<Value> {
        let val: Value =
            self.send_json(Method::POST, "/api/soulsmod/action", &payload, false)?;
        if let Some(err) = val["error"].as_str() {
            bail!("{err}");
        }
        Ok(val)
    }

    pub fn soulsmod_poll_actions(&self, after: u64) -> Result<Value> {
        self.plugin_studio_actions("soulsmod", after)
            .context("poll soulsmod studio actions")
    }
}
