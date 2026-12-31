//! Execution logic for `manage_profile` (direct and bridge modes).

use base64::Engine as _;

use crate::tools::shared::{configured_upload_roots, invalid_field, validate_upload_path};
use crate::tools::{ToolContext, ToolOutput};
use crate::whatsapp::ProfileSummary;

use super::args::{ManageProfileArgs, ValidatedProfileRequest};
use super::{error, output};

pub async fn execute(ctx: &ToolContext, args: ManageProfileArgs) -> ToolOutput {
    let req = match args.validate() {
        Ok(r) => r,
        Err(msg) => return ToolOutput::err(msg),
    };
    let account_id = match ctx.resolve_account(args.account_id.as_deref()).await {
        Ok(id) => id,
        Err(e) => return ToolOutput::err(error::from_raw("", &e)),
    };

    match req {
        ValidatedProfileRequest::Get => {
            let summary = if ctx.is_bridge() {
                let path = format!(
                    "/api/accounts/{}/profile",
                    crate::web::percent_encode_str(&account_id)
                );
                let raw = match ctx.bridge_get(&path) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(&account_id, &e)),
                };
                match serde_json::from_str::<ProfileSummary>(&raw) {
                    Ok(v) => v,
                    Err(e) => return ToolOutput::err(error::from_raw(&account_id, &e.to_string())),
                }
            } else {
                match ctx.account_manager().get_profile(Some(&account_id)).await {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_anyhow(&account_id, &e)),
                }
            };
            ToolOutput::ok(output::format_profile(&summary))
        }
        ValidatedProfileRequest::SetName(name) => {
            let summary = run_mutation(ctx, &account_id, serde_json::json!({ "action": "set_name", "text": name }), async {
                ctx.account_manager().set_profile_name(Some(&account_id), name).await
            })
            .await;
            match summary {
                Ok(s) => ToolOutput::ok(output::format_updated("set_name", &s)),
                Err(msg) => ToolOutput::err(msg),
            }
        }
        ValidatedProfileRequest::SetAbout(text) => {
            let summary = run_mutation(ctx, &account_id, serde_json::json!({ "action": "set_about", "text": text }), async {
                ctx.account_manager().set_profile_about(Some(&account_id), text).await
            })
            .await;
            match summary {
                Ok(s) => ToolOutput::ok(output::format_updated("set_about", &s)),
                Err(msg) => ToolOutput::err(msg),
            }
        }
        ValidatedProfileRequest::SetPhoto(raw_path) => {
            let roots = configured_upload_roots();
            let path = match validate_upload_path("manage_profile", "path", raw_path, roots.as_deref()) {
                Ok(p) => p,
                Err(msg) => return ToolOutput::err(msg),
            };
            let bytes = match std::fs::read(&path) {
                Ok(b) if !b.is_empty() => b,
                Ok(_) => {
                    return ToolOutput::err(invalid_field(
                        "manage_profile",
                        "Profile photo file is empty.",
                        Some(raw_path),
                        Some("Provide a non-empty JPEG image file."),
                    ));
                }
                Err(e) => {
                    return ToolOutput::err(error::from_raw(&account_id, &format!("Could not read image: {e}")));
                }
            };
            let body = serde_json::json!({
                "action": "set_photo",
                "photo_b64": base64::prelude::BASE64_STANDARD.encode(&bytes),
            });
            let summary = run_mutation(ctx, &account_id, body, async {
                ctx.account_manager().set_profile_photo(Some(&account_id), bytes).await
            })
            .await;
            match summary {
                Ok(s) => ToolOutput::ok(output::format_updated("set_photo", &s)),
                Err(msg) => ToolOutput::err(msg),
            }
        }
        ValidatedProfileRequest::RemovePhoto => {
            let summary = run_mutation(ctx, &account_id, serde_json::json!({ "action": "remove_photo" }), async {
                ctx.account_manager().remove_profile_photo(Some(&account_id)).await
            })
            .await;
            match summary {
                Ok(s) => ToolOutput::ok(output::format_updated("remove_photo", &s)),
                Err(msg) => ToolOutput::err(msg),
            }
        }
    }
}

async fn run_mutation<F>(
    ctx: &ToolContext,
    account_id: &str,
    body: serde_json::Value,
    direct: F,
) -> Result<ProfileSummary, String>
where
    F: std::future::Future<Output = anyhow::Result<ProfileSummary>>,
{
    if ctx.is_bridge() {
        let path = format!(
            "/api/accounts/{}/profile",
            crate::web::percent_encode_str(account_id)
        );
        let raw = ctx
            .bridge_post_json(&path, &body)
            .map_err(|e| error::from_raw(account_id, &e))?;
        serde_json::from_str::<ProfileSummary>(&raw)
            .map_err(|e| error::from_raw(account_id, &e.to_string()))
    } else {
        direct.await.map_err(|e| error::from_anyhow(account_id, &e))
    }
}
