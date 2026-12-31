//! Flat arguments for `status`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::invalid_field;

/// Input schema for `status`.
///
/// Using `deny_unknown_fields` emits `"additionalProperties": false` in the JSON schema so
/// misspelled parameters are caught cleanly instead of silently ignored.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct StatusArgs {
    /// Optional exact account ID. Omit to list all registered accounts.
    pub account_id: Option<String>,
}

impl StatusArgs {
    pub fn validate(&self) -> Result<Option<&str>, String> {
        match self.account_id.as_deref() {
            None => Ok(None),
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    Err(invalid_field(
                        "status",
                        "account_id cannot be blank when supplied.",
                        None,
                        Some("Omit account_id to list all accounts, or pass an exact account ID."),
                    ))
                } else {
                    Ok(Some(trimmed))
                }
            }
        }
    }
}
