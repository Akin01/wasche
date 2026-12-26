//! Error mapping for `manage_profile`.

use crate::tools::shared::{map_anyhow_error, map_string_error};

pub fn from_anyhow(account_id: &str, err: &anyhow::Error) -> String {
    map_anyhow_error("manage_profile", Some(&format!("Account ID: {account_id}")), err)
}

pub fn from_raw(account_id: &str, raw: &str) -> String {
    map_string_error("manage_profile", Some(&format!("Account ID: {account_id}")), raw)
}
