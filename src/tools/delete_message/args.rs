//! Flat arguments for `delete_message`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, require_nonblank};
use crate::whatsapp::DeleteScope;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeleteMessageArgs {
    /// Exact chat JID or phone number.
    pub chat_id: String,
    /// Exact message ID from get_message or search_message.
    pub message_id: String,
    /// Explicit deletion scope: me or everyone.
    pub scope: String,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

impl DeleteMessageArgs {
    pub fn validate(&self) -> Result<(&str, &str, DeleteScope), String> {
        let chat_id = require_nonblank("delete_message", "chat_id", Some(&self.chat_id), "Pass an exact chat ID or phone number.")?;
        let message_id = require_nonblank("delete_message", "message_id", Some(&self.message_id), "Pass an exact message_id from get_message.")?;
        let scope = DeleteScope::parse(&self.scope).ok_or_else(|| {
            invalid_field(
                "delete_message",
                format!("Invalid scope '{}'.", self.scope.trim()),
                Some(&format!("Chat ID: {chat_id}, message ID: {message_id}.")),
                Some("Pass scope: \"me\" or \"everyone\"."),
            )
        })?;
        Ok((chat_id, message_id, scope))
    }
}
