//! DB Studio HTTP endpoints and studio-action polling on `KernelClient`.

use crate::KernelClient;
use anyhow::{Context, Result, bail};
use reqwest::Method;
use serde_json::Value;

const DB_API: &str = "/agent/skill-packages/db/local-api/api/";

#[derive(Clone, Debug)]
pub struct DbCatalogObject {
    pub name: String,
    pub kind: Option<String>,
    pub estimated_rows: Option<usize>,
}

impl DbCatalogObject {
    pub fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            name: value
                .as_str()
                .or_else(|| value["name"].as_str())?
                .to_owned(),
            kind: value["kind"].as_str().map(str::to_owned),
            estimated_rows: db_row_count(&value["estimated_rows"]),
        })
    }
}

pub fn db_row_count(value: &Value) -> Option<usize> {
    value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .or_else(|| value.as_str()?.parse().ok())
}

impl KernelClient {
    pub fn db_list_connections(&self, workspace: &str) -> Result<Value> {
        let workspace = urlencoding::encode(workspace);
        self.get_json(
            &format!("{DB_API}connections?workspace_root={workspace}"),
            false,
        )
    }
    pub fn db_test_connection(&self, payload: &Value) -> Result<Value> {
        self.send_json(
            Method::POST,
            &format!("{DB_API}connections/test"),
            payload,
            false,
        )
    }
    pub fn db_save_connection(&self, payload: &Value) -> Result<Value> {
        self.send_json(
            Method::POST,
            &format!("{DB_API}connections"),
            payload,
            false,
        )
    }
    pub fn db_schema(
        &self,
        target: &Value,
        schema: Option<&str>,
        table: Option<&str>,
    ) -> Result<Value> {
        let mut url = reqwest::Url::parse(&format!("{}{}schema", self.base_url, DB_API))?;
        for (key, value) in target.as_object().into_iter().flatten() {
            if let Some(s) = value.as_str() {
                url.query_pairs_mut().append_pair(key, s);
            }
        }
        if let Some(schema) = schema {
            url.query_pairs_mut().append_pair("schema", schema);
        }
        if let Some(table) = table {
            url.query_pairs_mut().append_pair("table", table);
        }
        if table.is_some() {
            url.query_pairs_mut().append_pair("include_ddl", "true");
        }
        let response = self.http()?.get(url).send()?;
        let status = response.status();
        let text = response.text()?;
        if !status.is_success() {
            bail!("DB schema HTTP {status}: {text}");
        }
        serde_json::from_str(&text).context("invalid DB schema response")
    }
    pub fn db_schemas(&self, target: &Value) -> Result<(Vec<String>, String)> {
        let (schemas, default) = self.db_schema_list(target, None, "schemas", |item| {
            item.as_str().map(str::to_owned)
        })?;
        let default = default
            .or_else(|| schemas.first().cloned())
            .unwrap_or_default();
        Ok((schemas, default))
    }

    pub fn db_tables(&self, target: &Value, schema: &str) -> Result<Vec<DbCatalogObject>> {
        let (tables, _) =
            self.db_schema_list(target, Some(schema), "tables", DbCatalogObject::parse)?;
        Ok(tables)
    }

    fn db_schema_list<T>(
        &self,
        target: &Value,
        schema: Option<&str>,
        key: &str,
        parse: impl Fn(&Value) -> Option<T>,
    ) -> Result<(Vec<T>, Option<String>)> {
        let mut output = Vec::new();
        let mut default_schema = None;
        let mut offset = 0u64;
        for _ in 0..20 {
            let mut args = target.clone();
            args["offset"] = Value::String(offset.to_string());
            args["limit"] = Value::String("500".into());
            let page = self.db_schema(&args, schema, None)?;
            if offset == 0 {
                default_schema = page["default_schema"].as_str().map(str::to_owned);
            }
            if let Some(items) = page[key].as_array() {
                output.extend(items.iter().filter_map(&parse));
            }
            match page["next_offset"].as_u64() {
                Some(next) if next > offset => offset = next,
                _ => break,
            }
        }
        Ok((output, default_schema))
    }
    pub fn db_cancel_query(&self, query: &str) -> Result<Value> {
        self.send_json(
            Method::POST,
            &format!("{DB_API}query/cancel"),
            &serde_json::json!({"diagnostic_id":query,"allow_early":true}),
            false,
        )
    }

    pub fn db_studio(&self, payload: &Value) -> Result<Value> {
        self.db_post_traced(&format!("{DB_API}studio"), "studio_action", payload)
    }
    pub fn db_query(&self, payload: &Value) -> Result<Value> {
        self.db_post_traced(&format!("{DB_API}query"), "query", payload)
    }
    pub fn db_execute(&self, payload: &Value) -> Result<Value> {
        self.db_post_traced(&format!("{DB_API}execute"), "execute", payload)
    }
    pub fn db_explain(&self, payload: &Value) -> Result<Value> {
        self.db_post_traced(&format!("{DB_API}explain"), "explain", payload)
    }
    pub fn db_export_xlsx(&self, payload: &Value) -> Result<Value> {
        self.send_json(
            Method::POST,
            &format!("{DB_API}xlsx/export"),
            payload,
            false,
        )
    }
    pub fn plugin_studio_actions(&self, plugin_id: &str, after_seq: u64) -> Result<Value> {
        let url = format!(
            "{}/agent/skill-packages/{plugin_id}/studio-actions?after_seq={after_seq}",
            self.base_url
        );
        let response = self.http()?.get(url).send()?;
        let status = response.status();
        let text = response.text()?;
        if !status.is_success() {
            bail!("{plugin_id} studio actions HTTP {status}: {text}");
        }
        serde_json::from_str(&text)
            .with_context(|| format!("invalid {plugin_id} studio action response"))
    }
    pub fn db_studio_actions(&self, after_seq: u64) -> Result<Value> {
        self.plugin_studio_actions("db", after_seq)
    }
    pub fn studio3d_get_scene(&self) -> Result<Value> {
        let url = format!("{}/api/studio3d/scene", self.base_url);
        let response = self.http()?.get(url).send()?;
        let status = response.status();
        let text = response.text()?;
        if !status.is_success() {
            bail!("studio3d scene HTTP {status}: {text}");
        }
        serde_json::from_str(&text).context("invalid studio3d scene response")
    }
}
