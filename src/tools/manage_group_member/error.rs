//! Error mapping for `manage_group_member`.

use crate::tools::shared::{map_anyhow_error, map_string_error};

pub fn from_anyhow(chat_id: &str, err: &anyhow::Error) -> String {
    map_anyhow_error("manage_group_member", Some(&format!("Chat ID: {chat_id}.")), err)
}

pub fn from_raw(chat_id: &str, raw: &str) -> String {
    map_string_error("manage_group_member", Some(&format!("Chat ID: {chat_id}.")), raw)
}
