//! Error mapping for `manage_account`.

use crate::tools::shared::{invalid_field, map_anyhow_error, map_string_error};

pub fn invalid_phone(raw: &str) -> String {
    invalid_field(
        "manage_account",
        format!("Invalid phone number '{raw}'."),
        None,
        Some("Provide an international phone number with country code, e.g. \"+628123456789\"."),
    )
}

pub fn from_anyhow(context: Option<&str>, err: &anyhow::Error) -> String {
    map_anyhow_error("manage_account", context, err)
}

pub fn from_raw(context: Option<&str>, raw: &str) -> String {
    map_string_error("manage_account", context, raw)
}
