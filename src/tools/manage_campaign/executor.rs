//! Execution logic for `manage_campaign` (direct and bridge modes).

use crate::archive::NewRecipient;
use crate::pacing::normalize_phone_number;
use crate::tools::shared::{configured_upload_roots, validate_upload_path};
use crate::tools::{ToolContext, ToolOutput};

use super::args::ManageCampaignArgs;
use super::{error, output};

pub async fn execute(ctx: &ToolContext, args: ManageCampaignArgs) -> ToolOutput {
    let (action, cid) = match args.validate() {
        Ok(v) => v,
        Err(msg) => return ToolOutput::err(msg),
    };

    match action {
        "create" => {
            let name = args.name.as_deref().unwrap().trim();
            let template = args.template.as_deref().unwrap();
            let min_d = args.min_delay_secs.unwrap_or(10);
            let max_d = args.max_delay_secs.unwrap_or(25).max(min_d);
            let mut valid_recipients = Vec::new();
            for item in args.recipients.unwrap_or_default() {
                let phone = item
                    .get("phone")
                    .or_else(|| item.get("phone_number"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                if let Some((e164, jid)) = normalize_phone_number(phone) {
                    let display_name = item.get("name").and_then(serde_json::Value::as_str).map(ToString::to_string);
                    let custom_fields_json = item
                        .get("custom_fields")
                        .filter(|v| !v.is_null())
                        .map(|v| match v {
                            serde_json::Value::String(s) => s.clone(),
                            other => other.to_string(),
                        });
                    valid_recipients.push(NewRecipient {
                        jid,
                        phone_number: e164,
                        display_name,
                        custom_fields_json,
                    });
                }
            }

            let attachment_json = if let Some(raw_path) = args.attachment_path.as_deref().filter(|s| !s.trim().is_empty()) {
                let roots = configured_upload_roots();
                let path = match validate_upload_path("manage_campaign", "attachment_path", raw_path, roots.as_deref()) {
                    Ok(p) => p,
                    Err(msg) => return ToolOutput::err(msg),
                };
                let mime = crate::tools::shared::detect_mime_type(&path);
                let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let att = crate::archive::CampaignAttachment {
                    file_name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "attachment".into()),
                    file_path: path.to_string_lossy().to_string(),
                    mime_type: mime.to_string(),
                    file_size,
                    thumbnail_path: None,
                    send_as: args.send_as.clone().or_else(|| {
                        Some(if mime.starts_with("image/") || mime.starts_with("video/") { "media".into() } else { "document".into() })
                    }),
                };
                serde_json::to_string(&vec![att]).ok()
            } else {
                None
            };

            let senders_csv = match (args.account_ids.as_ref(), args.account_id.as_deref()) {
                (Some(ids), _) if !ids.is_empty() => ids.join(","),
                (_, Some(id)) if !id.trim().is_empty() => id.trim().to_string(),
                _ => match ctx.resolve_account(None).await {
                    Ok(id) => id,
                    Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
                },
            };

            let campaign_id = if ctx.is_bridge() {
                let recs_json: Vec<serde_json::Value> = valid_recipients
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "phone": r.phone_number,
                            "name": r.display_name,
                            "custom_fields": r.custom_fields_json,
                        })
                    })
                    .collect();
                let body = serde_json::json!({
                    "name": name,
                    "template": template,
                    "recipients": recs_json,
                    "account_id": senders_csv,
                    "min_delay_secs": min_d,
                    "max_delay_secs": max_d,
                    "scheduled_at": args.scheduled_at,
                    "attachment_path": attachment_json,
                });
                match ctx.bridge_post_json("/api/campaigns/create", &body) {
                    Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                        .ok()
                        .and_then(|v| v.get("id").or_else(|| v.get("campaign_id")).and_then(serde_json::Value::as_i64))
                        .unwrap_or(0),
                    Err(e) => return ToolOutput::err(error::from_raw(Some(name), &e)),
                }
            } else {
                let archive = ctx.sidecar().archive();
                let id = match archive.create_campaign(
                    &senders_csv,
                    name,
                    template,
                    attachment_json.as_deref(),
                    min_d as u32,
                    max_d as u32,
                    args.scheduled_at,
                    ToolContext::now_secs(),
                ) {
                    Ok(id) => id,
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(name), &e)),
                };
                if !valid_recipients.is_empty() {
                    let _ = archive.add_recipients(id, &valid_recipients);
                }
                id
            };
            ToolOutput::ok(output::format_created(campaign_id, name, &senders_csv, valid_recipients.len(), min_d, max_d))
        }
        "pause" | "resume" | "abort" | "delete" | "rerun" | "retry_failed" | "resend_aborted" | "send_new" => {
            let campaign_id = cid.unwrap();
            if ctx.is_bridge() {
                if let Err(e) = ctx.bridge_post_empty(&format!("/api/control/{campaign_id}/{action}")) {
                    return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e));
                }
            } else if let Err(e) = ctx.sidecar().control_campaign(campaign_id, action).await {
                return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e));
            }
            ToolOutput::ok(output::format_simple(action, campaign_id, "Applied."))
        }
        "rename" => {
            let campaign_id = cid.unwrap();
            let name = args.name.as_deref().unwrap().trim();
            if ctx.is_bridge() {
                if let Err(e) = ctx.bridge_post_json(
                    &format!("/api/campaigns/{campaign_id}/rename"),
                    &serde_json::json!({ "name": name }),
                ) {
                    return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e));
                }
            } else if let Err(e) = ctx.sidecar().archive().rename_campaign(campaign_id, name, ToolContext::now_secs()) {
                return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e));
            }
            ToolOutput::ok(output::format_simple("rename", campaign_id, &format!("New name: {name}")))
        }
        "duplicate" => {
            let campaign_id = cid.unwrap();
            let include_recipients = args.include_recipients.unwrap_or(false);
            let new_id = if ctx.is_bridge() {
                let body = serde_json::json!({
                    "include_recipients": include_recipients,
                    "name": args.name,
                });
                match ctx.bridge_post_json(&format!("/api/campaigns/{campaign_id}/duplicate"), &body) {
                    Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                        .ok()
                        .and_then(|v| v.get("id").and_then(serde_json::Value::as_i64))
                        .unwrap_or(0),
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            } else {
                // Delegate to SidecarHandle so attachment files are copied to the duplicate campaign.
                match ctx
                    .sidecar()
                    .duplicate_campaign(
                        campaign_id,
                        args.name.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                        include_recipients,
                    )
                    .await
                {
                    Ok(campaign) => campaign.id,
                    Err(e) => {
                        return ToolOutput::err(error::from_anyhow(
                            Some(&format!("Campaign {campaign_id}")),
                            &e,
                        ));
                    }
                }
            };
            ToolOutput::ok(output::format_simple(
                "duplicate",
                new_id,
                &format!("Duplicated from campaign #{campaign_id} (include_recipients: {include_recipients})."),
            ))
        }
        "update_template" => {
            let campaign_id = cid.unwrap();
            let template = args.template.as_deref().unwrap();
            if ctx.is_bridge() {
                if let Err(e) = ctx.bridge_post_json(
                    &format!("/api/campaigns/{campaign_id}/template"),
                    &serde_json::json!({ "template": template }),
                ) {
                    return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e));
                }
            } else if let Err(e) = ctx.sidecar().archive().update_campaign_template(campaign_id, template, ToolContext::now_secs()) {
                return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e));
            }
            ToolOutput::ok(output::format_simple("update_template", campaign_id, "Template updated."))
        }
        "update_delay" => {
            let campaign_id = cid.unwrap();
            let min_d = args.min_delay_secs.unwrap();
            let max_d = args.max_delay_secs.unwrap();
            if ctx.is_bridge() {
                if let Err(e) = ctx.bridge_post_json(
                    &format!("/api/campaigns/{campaign_id}/delay-range"),
                    &serde_json::json!({ "min_delay_secs": min_d, "max_delay_secs": max_d }),
                ) {
                    return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e));
                }
            } else if let Err(e) = ctx.sidecar().archive().update_campaign_delay_range(campaign_id, min_d as u32, max_d as u32, ToolContext::now_secs()) {
                return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e));
            }
            ToolOutput::ok(output::format_simple(
                "update_delay",
                campaign_id,
                &format!("Delay range: {min_d}-{max_d}s"),
            ))
        }
        _ => unreachable!("validated above"),
    }
}
