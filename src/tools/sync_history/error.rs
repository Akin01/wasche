//! Error mapping for `sync_history`.

use crate::tools::shared::{map_anyhow_error, map_string_error};

pub fn from_anyhow(context: &str, err: &anyhow::Error) -> String {
    map_anyhow_error("sync_history", Some(context), err)
}

pub fn from_raw(context: &str, raw: &str) -> String {
    map_string_error("sync_history", Some(context), raw)
}
