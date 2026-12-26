//! Error mapping for `search_message`.

use crate::tools::shared::{map_anyhow_error, map_string_error};

pub fn from_anyhow(query: &str, err: &anyhow::Error) -> String {
    map_anyhow_error("search_message", Some(&format!("Query: {query}")), err)
}

pub fn from_raw(query: &str, raw: &str) -> String {
    map_string_error("search_message", Some(&format!("Query: {query}")), raw)
}
