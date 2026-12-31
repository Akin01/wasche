//! Error mapping for `manage_campaign_audience`.

use crate::tools::shared::{map_anyhow_error, map_string_error};

pub fn from_anyhow(campaign_id: i64, err: &anyhow::Error) -> String {
    map_anyhow_error("manage_campaign_audience", Some(&format!("Campaign ID: {campaign_id}.")), err)
}

pub fn from_raw(campaign_id: i64, raw: &str) -> String {
    map_string_error("manage_campaign_audience", Some(&format!("Campaign ID: {campaign_id}.")), raw)
}
