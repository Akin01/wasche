//! Flat arguments and field exclusivity for `manage_profile`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ManageProfileArgs {
    /// One profile action: get, set_name, set_about, set_photo, or remove_photo.
    pub action: String,
    /// New display name or About text. Required for set_name and set_about.
    pub text: Option<String>,
    /// Local image path on the Wasche host. Required for set_photo.
    pub path: Option<String>,
    /// Account ID from status. Omit to use the active account (default "default").
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidatedProfileRequest<'a> {
    Get,
    SetName(&'a str),
    SetAbout(&'a str),
    SetPhoto(&'a str),
    RemovePhoto,
}

impl ManageProfileArgs {
    pub fn validate(&self) -> Result<ValidatedProfileRequest<'_>, String> {
        let action = self.action.trim();
        match action {
            "get" => {
                reject_unexpected("manage_profile", "action", action, "text", &self.text)?;
                reject_unexpected("manage_profile", "action", action, "path", &self.path)?;
                Ok(ValidatedProfileRequest::Get)
            }
            "set_name" => {
                reject_unexpected("manage_profile", "action", action, "path", &self.path)?;
                let text = require_nonblank(
                    "manage_profile",
                    "text",
                    self.text.as_deref(),
                    "Call manage_profile with {\"action\":\"set_name\",\"text\":\"Maya\"}.",
                )?;
                Ok(ValidatedProfileRequest::SetName(text))
            }
            "set_about" => {
                reject_unexpected("manage_profile", "action", action, "path", &self.path)?;
                let text = require_nonblank(
                    "manage_profile",
                    "text",
                    self.text.as_deref(),
                    "Call manage_profile with {\"action\":\"set_about\",\"text\":\"Back on Monday\"}.",
                )?;
                Ok(ValidatedProfileRequest::SetAbout(text))
            }
            "set_photo" => {
                reject_unexpected("manage_profile", "action", action, "text", &self.text)?;
                let path = require_nonblank(
                    "manage_profile",
                    "path",
                    self.path.as_deref(),
                    "Provide a local image path for set_photo.",
                )?;
                Ok(ValidatedProfileRequest::SetPhoto(path))
            }
            "remove_photo" => {
                reject_unexpected("manage_profile", "action", action, "text", &self.text)?;
                reject_unexpected("manage_profile", "action", action, "path", &self.path)?;
                Ok(ValidatedProfileRequest::RemovePhoto)
            }
            other => Err(invalid_field(
                "manage_profile",
                format!("Unsupported action '{other}'."),
                None,
                Some("Use one of: get, set_name, set_about, set_photo, remove_photo."),
            )),
        }
    }
}
