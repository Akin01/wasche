//! Error mapping for `list_chat`.

use crate::tools::shared::{map_anyhow_error, map_string_error};

pub fn from_anyhow(err: &anyhow::Error) -> String {
    map_anyhow_error("list_chat", None, err)
}

pub fn from_raw(raw: &str) -> String {
    map_string_error("list_chat", None, raw)
}
