//! Error mapping for `update_message`.

use crate::tools::shared::{map_anyhow_error, map_string_error};

pub fn from_anyhow(chat_id: &str, message_id: &str, err: &anyhow::Error) -> String {
    map_anyhow_error(
        "update_message",
        Some(&format!("Chat ID: {chat_id}, message ID: {message_id}.")),
        err,
    )
}

pub fn from_raw(chat_id: &str, message_id: &str, raw: &str) -> String {
    map_string_error(
        "update_message",
        Some(&format!("Chat ID: {chat_id}, message ID: {message_id}.")),
        raw,
    )
}
