//! Execution logic for `manage_account` (direct and bridge modes).

use crate::pacing::normalize_phone_number;
use crate::tools::{ToolContext, ToolOutput};
use crate::whatsapp::QrInfo;

use super::args::{ManageAccountArgs, ValidatedAccountRequest};
use super::{error, output};

/// Daemon REST path for phone pairing-code requests.
pub(crate) fn pair_phone_path(account_id: &str) -> String {
    format!(
        "/api/accounts/{}/pair-phone",
        crate::web::percent_encode_str(account_id)
    )
}

/// JSON payload expected by `POST /api/accounts/:id/rename` in `src/web.rs`.
pub(crate) fn rename_account_body(new_id: &str) -> serde_json::Value {
    serde_json::json!({ "new_id": new_id })
}

pub async fn execute(ctx: &ToolContext, args: ManageAccountArgs) -> ToolOutput {
    let req = match args.validate() {
        Ok(r) => r,
        Err(msg) => return ToolOutput::err(msg),
    };

    match req {
        ValidatedAccountRequest::Add {
            account_id,
            link_history_days,
        } => {
            if ctx.is_bridge() {
                let mut body = serde_json::json!({ "account_id": account_id });
                if let Some(days) = link_history_days {
                    body["link_history_days"] = serde_json::json!(days);
                }
                if let Err(e) = ctx.bridge_post_json("/api/accounts/add", &body) {
                    return ToolOutput::err(error::from_raw(Some(account_id), &e));
                }
            } else if let Err(e) = ctx
                .account_manager()
                .add_account(account_id, link_history_days)
                .await
            {
                return ToolOutput::err(error::from_anyhow(Some(account_id), &e));
            }
            ToolOutput::ok(output::format_simple(
                "add",
                account_id,
                &format!(
                    "Account registered (history window: {} days).",
                    link_history_days.unwrap_or(365)
                ),
            ))
        }
        ValidatedAccountRequest::SetActive { account_id } => {
            if ctx.is_bridge() {
                let path = format!("/api/accounts/{}/set-active", crate::web::percent_encode_str(account_id));
                if let Err(e) = ctx.bridge_post_empty(&path) {
                    return ToolOutput::err(error::from_raw(Some(account_id), &e));
                }
            } else if let Err(e) = ctx.account_manager().set_active_account(account_id).await {
                return ToolOutput::err(error::from_anyhow(Some(account_id), &e));
            }
            ToolOutput::ok(output::format_simple(
                "set_active",
                account_id,
                "Active account switched.",
            ))
        }
        ValidatedAccountRequest::Rename {
            account_id,
            new_account_id,
        } => {
            if ctx.is_bridge() {
                let path = format!("/api/accounts/{}/rename", crate::web::percent_encode_str(account_id));
                if let Err(e) = ctx.bridge_post_json(&path, &rename_account_body(new_account_id)) {
                    return ToolOutput::err(error::from_raw(Some(account_id), &e));
                }
            } else if let Err(e) = ctx
                .account_manager()
                .rename_account(account_id, new_account_id)
                .await
            {
                return ToolOutput::err(error::from_anyhow(Some(account_id), &e));
            }
            ToolOutput::ok(output::format_renamed(account_id, new_account_id))
        }
        ValidatedAccountRequest::Remove { account_id } => {
            if ctx.is_bridge() {
                let path = format!("/api/accounts/{}/remove", crate::web::percent_encode_str(account_id));
                if let Err(e) = ctx.bridge_post_empty(&path) {
                    return ToolOutput::err(error::from_raw(Some(account_id), &e));
                }
            } else if let Err(e) = ctx.account_manager().remove_account(account_id).await {
                return ToolOutput::err(error::from_anyhow(Some(account_id), &e));
            }
            ToolOutput::ok(output::format_simple(
                "remove",
                account_id,
                "Account removed and local session deleted.",
            ))
        }
        ValidatedAccountRequest::GetQrCode { account_id } => {
            let resolved = match ctx.resolve_account(account_id).await {
                Ok(id) => id,
                Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
            };
            let qr: Option<QrInfo> = if ctx.is_bridge() {
                let path = format!("/api/accounts/{}/qr", crate::web::percent_encode_str(&resolved));
                let raw = match ctx.bridge_get(&path) {
                    Ok(r) => r,
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&resolved), &e)),
                };
                serde_json::from_str::<QrInfo>(&raw).ok()
            } else {
                match ctx.account_manager().get_account(Some(&resolved)).await {
                    Ok(engine) => engine.get_qr_info().await,
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&resolved), &e)),
                }
            };
            match qr {
                Some(info) => ToolOutput::ok(output::format_qr(&resolved, &info)),
                None => ToolOutput::ok(output::format_simple(
                    "get_qr_code",
                    &resolved,
                    "No QR code is currently pending (the account may already be connected).",
                )),
            }
        }
        ValidatedAccountRequest::PairCode {
            account_id,
            phone_number,
        } => {
            let Some((normalized, _)) = normalize_phone_number(phone_number) else {
                return ToolOutput::err(error::invalid_phone(phone_number));
            };
            let resolved = match ctx.resolve_account(account_id).await {
                Ok(id) => id,
                Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
            };
            let code = if ctx.is_bridge() {
                let path = pair_phone_path(&resolved);
                let raw = match ctx.bridge_post_json(&path, &serde_json::json!({ "phone": normalized })) {
                    Ok(r) => r,
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&resolved), &e)),
                };
                serde_json::from_str::<serde_json::Value>(&raw)
                    .ok()
                    .and_then(|v| v.get("code").or_else(|| v.get("pairing_code")).and_then(|c| c.as_str()).map(ToString::to_string))
                    .unwrap_or(raw)
            } else {
                let engine = match ctx.account_manager().get_account(Some(&resolved)).await {
                    Ok(eng) => eng,
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&resolved), &e)),
                };
                match engine.pair_with_phone(&normalized).await {
                    Ok(code) => code,
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&resolved), &e)),
                }
            };
            ToolOutput::ok(output::format_pair_code(&resolved, &normalized, &code))
        }
        ValidatedAccountRequest::ResetPairing {
            account_id,
            link_history_days,
        } => {
            if ctx.is_bridge() {
                let path = format!(
                    "/api/accounts/{}/reset-pairing",
                    crate::web::percent_encode_str(account_id)
                );
                let mut body = serde_json::json!({});
                if let Some(days) = link_history_days {
                    body["link_history_days"] = serde_json::json!(days);
                }
                if let Err(e) = ctx.bridge_post_json(&path, &body) {
                    return ToolOutput::err(error::from_raw(Some(account_id), &e));
                }
            } else if let Err(e) = ctx
                .account_manager()
                .reset_account_pairing(account_id, link_history_days)
                .await
            {
                return ToolOutput::err(error::from_anyhow(Some(account_id), &e));
            }
            ToolOutput::ok(output::format_simple(
                "reset_pairing",
                account_id,
                "Pairing session cleared. Fetch a new QR code or pairing code to re-link.",
            ))
        }
    }
}
