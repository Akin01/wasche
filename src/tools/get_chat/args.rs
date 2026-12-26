//! Flat arguments for `get_chat`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::require_nonblank;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetChatArgs {
    /// Exact chat JID from list_chat or phone number.
    pub chat_id: String,
    /// Include group member list (groups only). Defaults to false.
    pub include_members: Option<bool>,
    /// Refresh group metadata from WhatsApp when online. Defaults to false.
    pub refresh: Option<bool>,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

impl GetChatArgs {
    pub fn validate(&self) -> Result<(&str, bool, bool), String> {
        let chat_id = require_nonblank(
            "get_chat",
            "chat_id",
            Some(&self.chat_id),
            "Pass an exact chat ID from list_chat or a phone number.",
        )?;
        Ok((
            chat_id,
            self.include_members.unwrap_or(false),
            self.refresh.unwrap_or(false),
        ))
    }
}
