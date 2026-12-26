//! Flat arguments for `send_message`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct SendMessageArgs {
    /// Exact chat JID (including @g.us groups) or international phone number.
    pub chat_id: String,
    /// Message text, or caption when attachment_path is also provided. Required when attachment_path is omitted.
    pub text: Option<String>,
    /// Optional local file path on the Wasche host to send inline or as a document.
    pub attachment_path: Option<String>,
    /// Optional delivery mode when sending attachment_path: media (inline, max 16 MB) or document (raw, max 100 MB).
    pub send_as: Option<String>,
    /// Optional display filename (document mode only).
    pub file_name: Option<String>,
    /// Optional ID of a message in chat_id to quote as a reply.
    pub reply_to_message_id: Option<String>,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedSend<'a> {
    pub chat_id: &'a str,
    pub text: Option<&'a str>,
    pub attachment_path: Option<&'a str>,
    pub send_as: Option<&'a str>,
    pub file_name: Option<&'a str>,
    pub reply_to_message_id: Option<&'a str>,
}

impl SendMessageArgs {
    pub fn validate(&self) -> Result<ValidatedSend<'_>, String> {
        let chat_id = require_nonblank(
            "send_message",
            "chat_id",
            Some(&self.chat_id),
            "Pass a chat JID or international phone number.",
        )?;
        let text = self.text.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let attachment_path = self
            .attachment_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if text.is_none() && attachment_path.is_none() {
            return Err(invalid_field(
                "send_message",
                "Provide text, attachment_path, or both.",
                Some(&format!("Chat ID: {chat_id}.")),
                Some("Pass text for a message or attachment_path for a file."),
            ));
        }
        if attachment_path.is_none() {
            reject_unexpected("send_message", "text-only", "true", "send_as", &self.send_as)?;
            reject_unexpected("send_message", "text-only", "true", "file_name", &self.file_name)?;
        }

        let send_as = match self.send_as.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some("media") => Some("media"),
            Some("document") => Some("document"),
            Some(other) => {
                return Err(invalid_field(
                    "send_message",
                    format!("Unsupported send_as '{other}'."),
                    None,
                    Some("Use send_as: \"media\" or \"document\"."),
                ));
            }
        };
        if send_as == Some("media") && self.file_name.is_some() {
            return Err(invalid_field(
                "send_message",
                "file_name is only allowed when send_as is 'document'.",
                None,
                Some("Omit file_name for inline media, or set send_as: \"document\"."),
            ));
        }
        Ok(ValidatedSend {
            chat_id,
            text,
            attachment_path,
            send_as,
            file_name: self.file_name.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            reply_to_message_id: self
                .reply_to_message_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        })
    }
}
