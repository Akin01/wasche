//! Error mapping for `manage_campaign`.

use crate::tools::shared::{map_anyhow_error, map_string_error};

pub fn from_anyhow(context: Option<&str>, err: &anyhow::Error) -> String {
    map_anyhow_error("manage_campaign", context, err)
}

pub fn from_raw(context: Option<&str>, raw: &str) -> String {
    map_string_error("manage_campaign", context, raw)
}
