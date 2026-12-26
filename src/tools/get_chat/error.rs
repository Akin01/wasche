//! Error mapping for `get_chat`.

use crate::tools::shared::{invalid_field, map_anyhow_error, map_string_error};

pub fn members_on_direct_chat(chat_id: &str) -> String {
    invalid_field(
        "get_chat",
        "include_members is only valid for WhatsApp group chats (@g.us).",
        Some(&format!("Chat ID: {chat_id}.")),
        Some("Set include_members to false or omit it for direct chats."),
    )
}

pub fn from_anyhow(chat_id: &str, err: &anyhow::Error) -> String {
    map_anyhow_error("get_chat", Some(&format!("Chat ID: {chat_id}.")), err)
}

pub fn from_raw(chat_id: &str, raw: &str) -> String {
    map_string_error("get_chat", Some(&format!("Chat ID: {chat_id}.")), raw)
}
