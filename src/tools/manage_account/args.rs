//! Flat arguments and exclusivity rules for `manage_account`.

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::tools::shared::{invalid_field, reject_unexpected, require_nonblank};

/// Supported account lifecycle and pairing actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountAction {
    Add,
    SetActive,
    Rename,
    Remove,
    GetQrCode,
    PairCode,
    ResetPairing,
}

impl AccountAction {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "add" => Ok(Self::Add),
            "set_active" => Ok(Self::SetActive),
            "rename" => Ok(Self::Rename),
            "remove" => Ok(Self::Remove),
            "get_qr_code" => Ok(Self::GetQrCode),
            "pair_code" => Ok(Self::PairCode),
            "reset_pairing" => Ok(Self::ResetPairing),
            other => Err(invalid_field(
                "manage_account",
                format!("Unsupported action '{other}'."),
                None,
                Some("Use one of: add, set_active, rename, remove, get_qr_code, pair_code, reset_pairing."),
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::SetActive => "set_active",
            Self::Rename => "rename",
            Self::Remove => "remove",
            Self::GetQrCode => "get_qr_code",
            Self::PairCode => "pair_code",
            Self::ResetPairing => "reset_pairing",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
pub struct ManageAccountArgs {
    /// Account lifecycle or pairing action: add, set_active, rename, remove, get_qr_code, pair_code, or reset_pairing.
    pub action: String,
    /// Target account ID. Required for add, set_active, rename, remove, and reset_pairing; optional for get_qr_code and pair_code.
    pub account_id: Option<String>,
    /// New account identifier. Required for rename.
    pub new_account_id: Option<String>,
    /// International phone number for 8-character pairing code. Required for pair_code.
    pub phone_number: Option<String>,
    /// History days to request when linking (1-3650, default 365). Allowed for add and reset_pairing.
    pub link_history_days: Option<u32>,
}

/// Validated, strongly typed request produced by [`ManageAccountArgs::validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidatedAccountRequest<'a> {
    Add {
        account_id: &'a str,
        link_history_days: Option<u32>,
    },
    SetActive {
        account_id: &'a str,
    },
    Rename {
        account_id: &'a str,
        new_account_id: &'a str,
    },
    Remove {
        account_id: &'a str,
    },
    GetQrCode {
        account_id: Option<&'a str>,
    },
    PairCode {
        account_id: Option<&'a str>,
        phone_number: &'a str,
    },
    ResetPairing {
        account_id: &'a str,
        link_history_days: Option<u32>,
    },
}

impl ManageAccountArgs {
    pub fn validate(&self) -> Result<ValidatedAccountRequest<'_>, String> {
        let action = AccountAction::parse(&self.action)?;
        let name = action.as_str();

        if let Some(days) = self.link_history_days
            && !(1..=3650).contains(&days)
        {
            return Err(invalid_field(
                "manage_account",
                format!("link_history_days ({days}) must be between 1 and 3650."),
                None,
                Some("Pass a value from 1 to 3650, or omit it to use 365."),
            ));
        }

        match action {
            AccountAction::Add => {
                reject_unexpected("manage_account", "action", name, "new_account_id", &self.new_account_id)?;
                reject_unexpected("manage_account", "action", name, "phone_number", &self.phone_number)?;
                let account_id = require_nonblank(
                    "manage_account",
                    "account_id",
                    self.account_id.as_deref(),
                    "Call manage_account with {\"action\":\"add\",\"account_id\":\"work\"}.",
                )?;
                Ok(ValidatedAccountRequest::Add {
                    account_id,
                    link_history_days: self.link_history_days,
                })
            }
            AccountAction::SetActive => {
                reject_unexpected("manage_account", "action", name, "new_account_id", &self.new_account_id)?;
                reject_unexpected("manage_account", "action", name, "phone_number", &self.phone_number)?;
                reject_unexpected("manage_account", "action", name, "link_history_days", &self.link_history_days)?;
                let account_id = require_nonblank(
                    "manage_account",
                    "account_id",
                    self.account_id.as_deref(),
                    "Pass account_id from status.",
                )?;
                Ok(ValidatedAccountRequest::SetActive { account_id })
            }
            AccountAction::Rename => {
                reject_unexpected("manage_account", "action", name, "phone_number", &self.phone_number)?;
                reject_unexpected("manage_account", "action", name, "link_history_days", &self.link_history_days)?;
                let account_id = require_nonblank(
                    "manage_account",
                    "account_id",
                    self.account_id.as_deref(),
                    "Pass the existing account_id to rename.",
                )?;
                let new_account_id = require_nonblank(
                    "manage_account",
                    "new_account_id",
                    self.new_account_id.as_deref(),
                    "Pass new_account_id with the replacement identifier.",
                )?;
                if account_id == new_account_id {
                    return Err(invalid_field(
                        "manage_account",
                        "new_account_id must differ from account_id.",
                        Some(&format!("Both are '{account_id}'.")),
                        Some("Provide a different new_account_id."),
                    ));
                }
                Ok(ValidatedAccountRequest::Rename {
                    account_id,
                    new_account_id,
                })
            }
            AccountAction::Remove => {
                reject_unexpected("manage_account", "action", name, "new_account_id", &self.new_account_id)?;
                reject_unexpected("manage_account", "action", name, "phone_number", &self.phone_number)?;
                reject_unexpected("manage_account", "action", name, "link_history_days", &self.link_history_days)?;
                let account_id = require_nonblank(
                    "manage_account",
                    "account_id",
                    self.account_id.as_deref(),
                    "Pass the exact account_id to remove.",
                )?;
                Ok(ValidatedAccountRequest::Remove { account_id })
            }
            AccountAction::GetQrCode => {
                reject_unexpected("manage_account", "action", name, "new_account_id", &self.new_account_id)?;
                reject_unexpected("manage_account", "action", name, "phone_number", &self.phone_number)?;
                reject_unexpected("manage_account", "action", name, "link_history_days", &self.link_history_days)?;
                Ok(ValidatedAccountRequest::GetQrCode {
                    account_id: self.account_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                })
            }
            AccountAction::PairCode => {
                reject_unexpected("manage_account", "action", name, "new_account_id", &self.new_account_id)?;
                reject_unexpected("manage_account", "action", name, "link_history_days", &self.link_history_days)?;
                let phone_number = require_nonblank(
                    "manage_account",
                    "phone_number",
                    self.phone_number.as_deref(),
                    "Pass an international phone number such as \"+628123456789\".",
                )?;
                Ok(ValidatedAccountRequest::PairCode {
                    account_id: self.account_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                    phone_number,
                })
            }
            AccountAction::ResetPairing => {
                reject_unexpected("manage_account", "action", name, "new_account_id", &self.new_account_id)?;
                reject_unexpected("manage_account", "action", name, "phone_number", &self.phone_number)?;
                let account_id = require_nonblank(
                    "manage_account",
                    "account_id",
                    self.account_id.as_deref(),
                    "Pass the exact account_id whose pairing session to reset.",
                )?;
                Ok(ValidatedAccountRequest::ResetPairing {
                    account_id,
                    link_history_days: self.link_history_days,
                })
            }
        }
    }
}
