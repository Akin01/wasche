//! Modular MCP tools for Wasche (19 streamlined tools replacing the legacy 58 `whatsapp_*` tools).
//!
//! Each tool lives in its own folder under `src/tools/<tool_name>/` with a consistent 6-file
//! layout so contributors can read, change, and test one tool without touching unrelated code:
//! - `mod.rs` — re-exports `Args` and `execute`.
//! - `args.rs` — flat JSON schema struct (`#[serde(deny_unknown_fields)]`, no `oneOf`/`default`)
//!   plus explicit Rust-side validation.
//! - `executor.rs` — runs the tool against either direct mode (`AccountManager`/`Archive`) or
//!   bridge mode (HTTP calls to the background daemon on `127.0.0.1`).
//! - `output.rs` — pure raw-text formatter (`=== Banner ===`, labeled values, quoted `>` bodies).
//! - `error.rs` — maps errors into the 3-part recovery format (`What failed` / `Context` / `How to fix`).
//! - `tests.rs` — unit tests covering real-world scenarios, edge cases, and schema strictness.

pub mod shared;

pub mod status;
pub mod manage_account;
pub mod manage_profile;
pub mod open_dashboard;
pub mod list_chat;
pub mod get_chat;
pub mod list_contact;
pub mod manage_contact;
pub mod get_message;
pub mod search_message;
pub mod sync_history;
pub mod send_message;
pub mod update_chat_setting;
pub mod update_message;
pub mod delete_message;
pub mod manage_group_member;
pub mod list_campaign;
pub mod manage_campaign;
pub mod manage_campaign_audience;

use std::sync::Arc;

use rmcp::model::{CallToolResult, ContentBlock};

use crate::account::{AccountManager, AccountSummary};
use crate::sidecar::SidecarHandle;

/// Shared execution context passed to every tool.
///
/// Wasche runs in two modes:
/// - **Bridge mode (default stdio runtime):** forwards calls to the single-writer background
///   daemon over `http://127.0.0.1:<port>/api/...`.
/// - **Direct mode (unit/integration tests or embedded hosts):** calls `AccountManager` and
///   `Archive` directly in-process.
#[derive(Clone)]
pub struct ToolContext {
    pub account_manager: Option<Arc<AccountManager>>,
    pub sidecar: Option<Arc<SidecarHandle>>,
    pub bridge_port: Option<u16>,
    pub web_port: u16,
}

impl ToolContext {
    pub fn new_direct(account_manager: Arc<AccountManager>, sidecar: Arc<SidecarHandle>) -> Self {
        Self {
            account_manager: Some(account_manager),
            sidecar: Some(sidecar),
            bridge_port: None,
            web_port: 3030,
        }
    }

    pub fn with_web_port(mut self, port: u16) -> Self {
        self.web_port = port;
        self
    }

    pub fn new_bridge(port: u16) -> Self {
        Self {
            account_manager: None,
            sidecar: None,
            bridge_port: Some(port),
            web_port: port,
        }
    }

    pub fn is_bridge(&self) -> bool {
        self.bridge_port.is_some()
    }

    pub fn account_manager(&self) -> &Arc<AccountManager> {
        self.account_manager
            .as_ref()
            .expect("direct mode requires AccountManager")
    }

    pub fn sidecar(&self) -> &Arc<SidecarHandle> {
        self.sidecar
            .as_ref()
            .expect("direct mode requires SidecarHandle")
    }

    /// Builds a localhost-only URL for the background daemon REST API.
    pub fn bridge_url(&self, path: &str) -> Result<String, String> {
        let port = self
            .bridge_port
            .ok_or_else(|| "Not running in bridge mode".to_string())?;
        Ok(format!("http://127.0.0.1:{port}{path}"))
    }

    fn bridge_agent() -> ureq::Agent {
        ureq::config::Config::builder()
            .http_status_as_error(false)
            .build()
            .into()
    }

    /// Reads a daemon HTTP response, extracting `{"error": "..."}` on 4xx/5xx statuses.
    fn read_bridge_response(
        resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<String, String> {
        use std::io::Read;
        let mut resp = resp.map_err(|e| format!("Daemon communication failed: {e}"))?;
        let mut bytes = Vec::new();
        resp.body_mut()
            .as_reader()
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if resp.status().is_client_error() || resp.status().is_server_error() {
            if let Some(err) = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|val| val.get("error")?.as_str().map(ToString::to_string))
            {
                return Err(err);
            }
            return Err(
                String::from_utf8(bytes).unwrap_or_else(|_| format!("HTTP {}", resp.status()))
            );
        }
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }

    pub fn bridge_get(&self, path: &str) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        Self::read_bridge_response(Self::bridge_agent().get(&url).call())
    }

    pub fn bridge_post_json(&self, path: &str, body: &serde_json::Value) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        let bytes = serde_json::to_vec(body).map_err(|e| e.to_string())?;
        Self::read_bridge_response(
            Self::bridge_agent()
                .post(&url)
                .content_type("application/json")
                .send(bytes.as_slice()),
        )
    }

    pub fn bridge_put_json(&self, path: &str, body: &serde_json::Value) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        let bytes = serde_json::to_vec(body).map_err(|e| e.to_string())?;
        Self::read_bridge_response(
            Self::bridge_agent()
                .put(&url)
                .content_type("application/json")
                .send(bytes.as_slice()),
        )
    }

    pub fn bridge_post_empty(&self, path: &str) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        Self::read_bridge_response(Self::bridge_agent().post(&url).send(&[]))
    }

    pub fn bridge_delete(&self, path: &str) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        Self::read_bridge_response(Self::bridge_agent().delete(&url).call())
    }

    /// Resolves an explicit `account_id`, falling back to Wasche's `active_account`.
    pub async fn resolve_account(&self, account_id: Option<&str>) -> Result<String, String> {
        if let Some(id) = account_id.map(str::trim).filter(|a| !a.is_empty()) {
            return Ok(id.to_string());
        }
        if self.is_bridge() {
            let json = self.bridge_get("/api/accounts")?;
            let accounts: Vec<AccountSummary> =
                serde_json::from_str(&json).map_err(|e| e.to_string())?;
            return accounts
                .iter()
                .find(|a| a.is_active)
                .or_else(|| accounts.first())
                .map(|a| a.account_id.clone())
                .ok_or_else(|| "No WhatsApp account is configured.".to_string());
        }
        Ok(self.account_manager().get_active_account_id().await)
    }

    /// Resolves a chat JID or phone number, translating `@lid` → `@s.whatsapp.net` when known.
    pub async fn resolve_chat_jid(&self, account_id: &str, raw: &str) -> Result<String, String> {
        let not_a_chat = || format!("'{raw}' is not a valid chat JID or phone number.");
        if self.is_bridge() {
            return crate::whatsapp::chat_jid_from_input(raw).ok_or_else(not_a_chat);
        }
        self.account_manager()
            .resolve_chat_jid(account_id, raw)
            .await
            .ok_or_else(not_a_chat)
    }

    /// Resolves a custom contact segment ID from either `group_id` (numeric string) or `group_name`.
    pub fn resolve_contact_group_id(
        &self,
        group_id: Option<&str>,
        group_name: Option<&str>,
    ) -> Result<i64, String> {
        if group_id.is_some() && group_name.is_some() {
            return Err("Pass either group_id or group_name, not both.".to_string());
        }
        if let Some(raw) = group_id.map(str::trim).filter(|s| !s.is_empty()) {
            return raw
                .parse::<i64>()
                .map_err(|_| format!("Invalid contact group ID '{raw}' (expected a numeric ID)."));
        }
        let Some(name) = group_name.map(str::trim).filter(|s| !s.is_empty()) else {
            return Err("Provide group_id or group_name.".to_string());
        };
        let groups: Vec<crate::archive::ContactGroup> = if self.is_bridge() {
            let val: serde_json::Value =
                serde_json::from_str(&self.bridge_get("/api/contact-groups")?)
                    .map_err(|e| e.to_string())?;
            serde_json::from_value(val["groups"].clone()).map_err(|e| e.to_string())?
        } else {
            self.sidecar()
                .archive()
                .list_contact_groups()
                .map_err(|e| e.to_string())?
        };
        groups
            .into_iter()
            .find(|g| g.name.eq_ignore_ascii_case(name))
            .map(|g| g.id)
            .ok_or_else(|| format!("Contact group '{name}' not found."))
    }

    /// Percent-encoded `/api/chats/{account_id}/{jid}` base path for bridge mode.
    pub fn chat_api_path(account_id: &str, jid: &str) -> String {
        format!(
            "/api/chats/{}/{}",
            crate::web::percent_encode_str(account_id),
            crate::web::percent_encode_str(jid.trim())
        )
    }

    /// Current Unix timestamp in seconds.
    pub fn now_secs() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64
    }
}

/// Uniform tool result carrying exactly one MCP text content block and an explicit `is_error` flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub text: String,
    pub is_error: bool,
}

impl ToolOutput {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }

    pub fn err(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }

    /// Converts into an `rmcp` [`CallToolResult`] with `isError` set accurately.
    pub fn into_call_tool_result(self) -> CallToolResult {
        if self.is_error {
            CallToolResult::error(vec![ContentBlock::text(self.text)])
        } else {
            CallToolResult::success(vec![ContentBlock::text(self.text)])
        }
    }
}
