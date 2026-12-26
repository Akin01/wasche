//! Error mapping for `status`.

use crate::tools::shared::{format_error, map_string_error};

pub fn account_not_found(account_id: &str) -> String {
    format_error(
        "Account Not Found",
        "status",
        format!("Account '{account_id}' was not found."),
        Some(&format!("Account ID: {account_id}.")),
        Some("Call status without account_id to list all registered accounts."),
    )
}

pub fn from_raw(raw: &str) -> String {
    map_string_error("status", None, raw)
}
