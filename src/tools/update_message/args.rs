//! Flat arguments and field exclusivity for `update_message`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank};
use crate::whatsapp::SUPPORTED_PIN_DURATIONS_SECS;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateMessageArgs {
    /// Exact chat JID or phone number.
    pub chat_id: String,
    /// Exact message ID from get_message or search_message.
    pub message_id: String,
    /// One message action: edit, react, unreact, star, unstar, pin, or unpin.
    pub action: String,
    /// Nonblank replacement text or caption. Required for edit.
    pub text: Option<String>,
    /// Reaction emoji. Required for react.
    pub emoji: Option<String>,
    /// Optional positive pin duration in seconds (pin only: 86400, 604800, or 2592000). Omit for default 7d.
    pub duration_seconds: Option<u64>,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

impl UpdateMessageArgs {
    pub fn validate(&self) -> Result<(&str, &str, &str), String> {
        let chat_id = require_nonblank("update_message", "chat_id", Some(&self.chat_id), "Pass an exact chat ID or phone number.")?;
        let message_id = require_nonblank("update_message", "message_id", Some(&self.message_id), "Pass an exact message_id from get_message.")?;
        let action = self.action.trim();
        match action {
            "edit" => {
                reject_unexpected("update_message", "action", action, "emoji", &self.emoji)?;
                reject_unexpected("update_message", "action", action, "duration_seconds", &self.duration_seconds)?;
                require_nonblank(
                    "update_message",
                    "text",
                    self.text.as_deref(),
                    "Call update_message with {\"chat_id\":\"...\",\"message_id\":\"...\",\"action\":\"edit\",\"text\":\"Updated text\"}.",
                )?;
            }
            "react" => {
                reject_unexpected("update_message", "action", action, "text", &self.text)?;
                reject_unexpected("update_message", "action", action, "duration_seconds", &self.duration_seconds)?;
                require_nonblank(
                    "update_message",
                    "emoji",
                    self.emoji.as_deref(),
                    "Pass an emoji string such as \"👍\".",
                )?;
            }
            "pin" => {
                reject_unexpected("update_message", "action", action, "text", &self.text)?;
                reject_unexpected("update_message", "action", action, "emoji", &self.emoji)?;
                if let Some(secs) = self.duration_seconds
                    && !SUPPORTED_PIN_DURATIONS_SECS.contains(&secs)
                {
                    return Err(invalid_field(
                        "update_message",
                        format!("Unsupported pin duration: {secs} seconds."),
                        None,
                        Some("Use 86400 (24h), 604800 (7d default), or 2592000 (30d)."),
                    ));
                }
            }
            "unreact" | "star" | "unstar" | "unpin" => {
                reject_unexpected("update_message", "action", action, "text", &self.text)?;
                reject_unexpected("update_message", "action", action, "emoji", &self.emoji)?;
                reject_unexpected("update_message", "action", action, "duration_seconds", &self.duration_seconds)?;
            }
            other => {
                return Err(invalid_field(
                    "update_message",
                    format!("Unsupported action '{other}'."),
                    None,
                    Some("Use one of: edit, react, unreact, star, unstar, pin, unpin."),
                ));
            }
        }
        Ok((chat_id, message_id, action))
    }
}
