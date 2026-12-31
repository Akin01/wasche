//! Execution logic for `manage_campaign_audience` (direct and bridge modes).

use crate::archive::{CampaignAttachment, NewRecipient, parse_campaign_attachments};
use crate::import::{ColumnOverrides, parse_file, prepare_recipient};
use crate::tools::shared::{configured_upload_roots, detect_mime_type, invalid_field, validate_upload_path};
use crate::tools::{ToolContext, ToolOutput};

use super::args::ManageCampaignAudienceArgs;
use super::{error, output};

/// Converts plain phone/JID strings into the object shape expected by `add_campaign_recipients_api`
/// and `prepare_recipient`, leaving existing object entries untouched.
pub(crate) fn normalize_recipient_items(items: &[serde_json::Value]) -> Vec<serde_json::Value> {
    items
        .iter()
        .map(|item| match item.as_str() {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.contains('@') {
                    serde_json::json!({ "jid": trimmed })
                } else {
                    serde_json::json!({ "phone_number": trimmed })
                }
            }
            None => item.clone(),
        })
        .collect()
}

pub async fn execute(ctx: &ToolContext, args: ManageCampaignAudienceArgs) -> ToolOutput {
    let (action, campaign_id) = match args.validate() {
        Ok(v) => v,
        Err(msg) => return ToolOutput::err(msg),
    };

    match action {
        "add_recipients" => {
            let group_id = if args.group_id.is_some() || args.group_name.is_some() {
                match ctx.resolve_contact_group_id(args.group_id.as_deref(), args.group_name.as_deref()) {
                    Ok(id) => Some(id),
                    Err(e) => return ToolOutput::err(error::from_raw(campaign_id, &e)),
                }
            } else {
                None
            };
            let normalized_recipients =
                normalize_recipient_items(args.recipients.as_deref().unwrap_or(&[]));
            if ctx.is_bridge() {
                let body = serde_json::json!({
                    "recipients": normalized_recipients,
                    "group_id": group_id,
                    "default_country_code": args.default_country_code,
                });
                let raw = match ctx.bridge_post_json(&format!("/api/campaigns/{campaign_id}/recipients"), &body) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(campaign_id, &e)),
                };
                let val: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
                let added = val["added"].as_u64().unwrap_or(0) as usize;
                let skipped = val["invalid"].as_array().map(Vec::len).unwrap_or(0);
                return ToolOutput::ok(output::format_counts(action, campaign_id, added, skipped));
            }
            let archive = ctx.sidecar().archive();
            let mut prepared = Vec::new();
            let mut skipped = 0usize;
            for item in &normalized_recipients {
                let phone = item.get("phone").or_else(|| item.get("phone_number")).and_then(serde_json::Value::as_str).unwrap_or("");
                let jid = item.get("jid").and_then(serde_json::Value::as_str).unwrap_or("");
                let name = item.get("name").and_then(serde_json::Value::as_str).map(ToString::to_string);
                let custom = item.get("custom_fields").filter(|v| !v.is_null()).map(|v| v.to_string());
                match prepare_recipient(phone, jid, name, custom, args.default_country_code.as_deref()) {
                    Ok(r) => prepared.push(r),
                    Err(_) => skipped += 1,
                }
            }
            if let Some(gid) = group_id
                && let Ok(members) = archive.group_members_as_recipients(gid)
            {
                prepared.extend(members);
            }
            let added = match archive.add_recipients(campaign_id, &prepared) {
                Ok(outcome) => outcome.added,
                Err(e) => return ToolOutput::err(error::from_anyhow(campaign_id, &e)),
            };
            ToolOutput::ok(output::format_counts(action, campaign_id, added, skipped))
        }
        "import_recipients" => {
            let raw_path = args.file_path.as_deref().unwrap();
            let roots = configured_upload_roots();
            let path = match validate_upload_path("manage_campaign_audience", "file_path", raw_path, roots.as_deref()) {
                Ok(p) => p,
                Err(msg) => return ToolOutput::err(msg),
            };
            let sheet = match parse_file(
                &path,
                ColumnOverrides {
                    phone_column: args.phone_column.as_deref(),
                    name_column: args.name_column.as_deref(),
                },
            ) {
                Ok(s) => s,
                Err(e) => {
                    return ToolOutput::err(invalid_field(
                        "manage_campaign_audience",
                        format!("Could not parse spreadsheet: {e}"),
                        Some(raw_path),
                        None,
                    ));
                }
            };
            let mut prepared: Vec<NewRecipient> = Vec::new();
            let mut skipped = 0usize;
            for row in sheet.rows {
                let extra = if row.custom_fields.is_empty() {
                    None
                } else {
                    serde_json::to_string(&row.custom_fields).ok()
                };
                match prepare_recipient(&row.phone, "", row.name, extra, args.default_country_code.as_deref()) {
                    Ok(r) => prepared.push(r),
                    Err(_) => skipped += 1,
                }
            }
            let added = if ctx.is_bridge() {
                let recs: Vec<serde_json::Value> = prepared
                    .iter()
                    .map(|r| serde_json::json!({ "phone": r.phone_number, "name": r.display_name, "custom_fields": r.custom_fields_json }))
                    .collect();
                match ctx.bridge_post_json(
                    &format!("/api/campaigns/{campaign_id}/recipients"),
                    &serde_json::json!({ "recipients": recs }),
                ) {
                    Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                        .ok()
                        .and_then(|v| v["added"].as_u64())
                        .unwrap_or(0) as usize,
                    Err(e) => return ToolOutput::err(error::from_raw(campaign_id, &e)),
                }
            } else {
                match ctx.sidecar().archive().add_recipients(campaign_id, &prepared) {
                    Ok(outcome) => outcome.added,
                    Err(e) => return ToolOutput::err(error::from_anyhow(campaign_id, &e)),
                }
            };
            ToolOutput::ok(output::format_counts(action, campaign_id, added, skipped))
        }
        "remove_recipients" => {
            let ids: Vec<i64> = args
                .recipient_ids
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter_map(|s| s.trim().parse::<i64>().ok())
                .collect();
            if ids.is_empty() {
                return ToolOutput::err(invalid_field(
                    "manage_campaign_audience",
                    "recipient_ids must contain numeric IDs.",
                    None,
                    None,
                ));
            }
            let removed = if ctx.is_bridge() {
                match ctx.bridge_post_json(
                    &format!("/api/campaigns/{campaign_id}/recipients/delete"),
                    &serde_json::json!({ "recipient_ids": ids }),
                ) {
                    Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                        .ok()
                        .and_then(|v| v["deleted"].as_u64())
                        .unwrap_or(ids.len() as u64) as usize,
                    Err(e) => return ToolOutput::err(error::from_raw(campaign_id, &e)),
                }
            } else {
                match ctx.sidecar().archive().delete_recipients(campaign_id, &ids) {
                    Ok(n) => n,
                    Err(e) => return ToolOutput::err(error::from_anyhow(campaign_id, &e)),
                }
            };
            ToolOutput::ok(output::format_simple(action, campaign_id, &format!("Removed: {removed}")))
        }
        "resend_recipient" => {
            let rid = args.recipient_id.as_deref().unwrap().trim().parse::<i64>().unwrap();
            if ctx.is_bridge() {
                if let Err(e) = ctx.bridge_post_empty(&format!("/api/campaigns/{campaign_id}/recipients/{rid}/resend")) {
                    return ToolOutput::err(error::from_raw(campaign_id, &e));
                }
            } else if let Err(e) = ctx.sidecar().archive().requeue_recipient(campaign_id, rid, ToolContext::now_secs()) {
                return ToolOutput::err(error::from_anyhow(campaign_id, &e));
            }
            ToolOutput::ok(output::format_simple(action, campaign_id, &format!("Requeued recipient ID: {rid}")))
        }
        "attach_media" => {
            let raw_path = args.file_path.as_deref().unwrap();
            let roots = configured_upload_roots();
            let path = match validate_upload_path("manage_campaign_audience", "file_path", raw_path, roots.as_deref()) {
                Ok(p) => p,
                Err(msg) => return ToolOutput::err(msg),
            };
            let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "attachment".into());
            let mime = detect_mime_type(&path);
            let mode = args.send_as.as_deref().unwrap_or_else(|| {
                if mime.starts_with("image/") || mime.starts_with("video/") { "media" } else { "document" }
            });
            if ctx.is_bridge() {
                use base64::Engine as _;
                let data = match std::fs::read(&path) {
                    Ok(d) => d,
                    Err(e) => return ToolOutput::err(error::from_raw(campaign_id, &e.to_string())),
                };
                let body = serde_json::json!({
                    "file_name": file_name,
                    "file_data": base64::prelude::BASE64_STANDARD.encode(&data),
                    "mime_type": mime,
                    "send_as": mode,
                });
                if let Err(e) = ctx.bridge_post_json(&format!("/api/campaigns/{campaign_id}/attachments"), &body) {
                    return ToolOutput::err(error::from_raw(campaign_id, &e));
                }
            } else {
                let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let att = CampaignAttachment {
                    file_name: file_name.clone(),
                    file_path: path.to_string_lossy().to_string(),
                    mime_type: mime.to_string(),
                    file_size,
                    thumbnail_path: None,
                    send_as: Some(mode.to_string()),
                };
                let json = serde_json::to_string(&vec![att]).unwrap_or_default();
                if let Err(e) = ctx.sidecar().update_campaign_attachment(campaign_id, Some(&json)).await {
                    return ToolOutput::err(error::from_anyhow(campaign_id, &e));
                }
            }
            ToolOutput::ok(output::format_simple(action, campaign_id, &format!("Attached: {file_name} ({mode})")))
        }
        "remove_attachment" => {
            if ctx.is_bridge() {
                let path = match args.file_name.as_deref().filter(|s| !s.trim().is_empty()) {
                    Some(name) => format!(
                        "/api/campaigns/{campaign_id}/attachments?name={}",
                        crate::web::percent_encode_str(name.trim())
                    ),
                    None => format!("/api/campaigns/{campaign_id}/attachments"),
                };
                if let Err(e) = ctx.bridge_delete(&path) {
                    return ToolOutput::err(error::from_raw(campaign_id, &e));
                }
            } else {
                let sidecar = ctx.sidecar();
                let next_json = match args.file_name.as_deref().filter(|s| !s.trim().is_empty()) {
                    Some(name) => {
                        let existing = sidecar.archive().get_campaign(campaign_id).ok().flatten();
                        let mut atts = existing
                            .as_ref()
                            .map(|c| parse_campaign_attachments(c.attachment_path.as_deref()))
                            .unwrap_or_default();
                        atts.retain(|a| a.file_name != name.trim());
                        (!atts.is_empty()).then(|| serde_json::to_string(&atts).unwrap_or_default())
                    }
                    None => None,
                };
                if let Err(e) = sidecar.update_campaign_attachment(campaign_id, next_json.as_deref()).await {
                    return ToolOutput::err(error::from_anyhow(campaign_id, &e));
                }
            }
            ToolOutput::ok(output::format_simple(action, campaign_id, "Attachments updated."))
        }
        "set_attachment_mode" => {
            let file_name = args.file_name.as_deref().unwrap().trim();
            let mode = args.send_as.as_deref().unwrap().trim();
            if ctx.is_bridge() {
                if let Err(e) = ctx.bridge_post_json(
                    &format!("/api/campaigns/{campaign_id}/attachments/mode"),
                    &serde_json::json!({ "file_name": file_name, "send_as": mode }),
                ) {
                    return ToolOutput::err(error::from_raw(campaign_id, &e));
                }
            } else {
                let sidecar = ctx.sidecar();
                let Some(campaign) = sidecar.archive().get_campaign(campaign_id).ok().flatten() else {
                    return ToolOutput::err(error::from_raw(campaign_id, "Campaign not found."));
                };
                let mut atts = parse_campaign_attachments(campaign.attachment_path.as_deref());
                let Some(att) = atts.iter_mut().find(|a| a.file_name == file_name) else {
                    return ToolOutput::err(error::from_raw(campaign_id, &format!("Attachment '{file_name}' not found.")));
                };
                att.send_as = Some(mode.to_string());
                let json = serde_json::to_string(&atts).unwrap_or_default();
                if let Err(e) = sidecar.update_campaign_attachment(campaign_id, Some(&json)).await {
                    return ToolOutput::err(error::from_anyhow(campaign_id, &e));
                }
            }
            ToolOutput::ok(output::format_simple(action, campaign_id, &format!("Attachment '{file_name}' mode: {mode}")))
        }
        "add_sender" | "remove_sender" => {
            let adding = action == "add_sender";
            let account_id = args.account_id.as_deref().unwrap().trim();
            let detail = if ctx.is_bridge() {
                let suffix = if adding { "add" } else { "remove" };
                if let Err(e) = ctx.bridge_post_json(
                    &format!("/api/campaigns/{campaign_id}/senders/{suffix}"),
                    &serde_json::json!({ "account_id": account_id }),
                ) {
                    return ToolOutput::err(error::from_raw(campaign_id, &e));
                }
                format!("Sender account: {account_id}")
            } else {
                let res = if adding {
                    ctx.sidecar().add_campaign_sender(campaign_id, account_id).await
                } else {
                    ctx.sidecar().remove_campaign_sender(campaign_id, account_id).await
                };
                match res {
                    Ok(pool) => format!("Sender account: {account_id} | Active pool: {pool}"),
                    Err(e) => return ToolOutput::err(error::from_anyhow(campaign_id, &e)),
                }
            };
            ToolOutput::ok(output::format_simple(action, campaign_id, &detail))
        }
        _ => unreachable!("validated above"),
    }
}
