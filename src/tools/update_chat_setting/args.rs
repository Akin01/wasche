//! Flat arguments for `update_chat_setting`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank};
use crate::whatsapp::SUPPORTED_DISAPPEARING_SECS;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateChatSettingArgs {
    /// Exact chat JID or phone number.
    pub chat_id: String,
    /// One chat change: mark_read, mark_unread, archive, unarchive, pin, unpin, mute, unmute, or set_disappearing.
    pub action: String,
    /// For set_disappearing, supply 0/86400/604800/7776000. For mute, supply positive seconds or omit for indefinite mute. Omit for all other actions.
    pub duration_seconds: Option<u64>,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

impl UpdateChatSettingArgs {
    pub fn validate(&self) -> Result<(&str, &str, Option<u64>), String> {
        let chat_id = require_nonblank(
            "update_chat_setting",
            "chat_id",
            Some(&self.chat_id),
            "Pass an exact chat ID or phone number.",
        )?;
        let action = self.action.trim();
        match action {
            "mark_read" | "mark_unread" | "archive" | "unarchive" | "pin" | "unpin" | "unmute" => {
                reject_unexpected("update_chat_setting", "action", action, "duration_seconds", &self.duration_seconds)?;
            }
            "mute" => {
                if self.duration_seconds == Some(0) {
                    return Err(invalid_field(
                        "update_chat_setting",
                        "duration_seconds must be positive for mute, or omit it for indefinite mute.",
                        None,
                        Some("Use action: \"unmute\" to unmute a chat."),
                    ));
                }
            }
            "set_disappearing" => {
                let Some(secs) = self.duration_seconds else {
                    return Err(invalid_field(
                        "update_chat_setting",
                        "set_disappearing requires duration_seconds (0 to turn off).",
                        None,
                        Some("Use 0, 86400 (24h), 604800 (7d), or 7776000 (90d)."),
                    ));
                };
                if u32::try_from(secs).ok().is_none_or(|v| !SUPPORTED_DISAPPEARING_SECS.contains(&v)) {
                    return Err(invalid_field(
                        "update_chat_setting",
                        format!("Unsupported disappearing duration: {secs} seconds."),
                        None,
                        Some("Use 0, 86400 (24h), 604800 (7d), or 7776000 (90d)."),
                    ));
                }
            }
            other => {
                return Err(invalid_field(
                    "update_chat_setting",
                    format!("Unsupported action '{other}'."),
                    None,
                    Some("Use one of: mark_read, mark_unread, archive, unarchive, pin, unpin, mute, unmute, set_disappearing."),
                ));
            }
        }
        Ok((chat_id, action, self.duration_seconds))
    }
}
