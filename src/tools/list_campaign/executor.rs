//! Execution logic for `list_campaign` (direct and bridge modes).

use crate::tools::{ToolContext, ToolOutput};

use super::args::{ListCampaignArgs, ValidatedListCampaignArgs};
use super::{error, output};

pub async fn execute(ctx: &ToolContext, args: ListCampaignArgs) -> ToolOutput {
    let ValidatedListCampaignArgs {
        view,
        campaign_id: cid,
        run_id: rid,
        limit,
        offset,
    } = match args.validate() {
        Ok(v) => v,
        Err(msg) => return ToolOutput::err(msg),
    };

    match view {
        "campaigns" => {
            let value: serde_json::Value = if ctx.is_bridge() {
                let path = match args.status.as_deref().filter(|s| !s.trim().is_empty()) {
                    Some(st) => format!("/api/campaigns?status={}", crate::web::percent_encode_str(st.trim())),
                    None => "/api/campaigns".to_string(),
                };
                match ctx.bridge_get(&path) {
                    Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
                }
            } else {
                match ctx.sidecar().archive().list_campaigns(
                    args.account_id.as_deref().filter(|s| !s.trim().is_empty()),
                    args.status.as_deref().filter(|s| !s.trim().is_empty()),
                ) {
                    Ok(list) => serde_json::to_value(list).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_anyhow(None, &e)),
                }
            };
            ToolOutput::ok(output::format_campaigns(&value))
        }
        "status" => {
            let campaign_id = cid.unwrap();
            let value: serde_json::Value = if ctx.is_bridge() {
                match ctx.bridge_get(&format!("/api/campaigns/{campaign_id}")) {
                    Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            } else {
                match ctx.sidecar().get_campaign_status(campaign_id).await {
                    Ok(d) => serde_json::to_value(d).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            };
            ToolOutput::ok(output::format_status(&value))
        }
        "recipients" => {
            let campaign_id = cid.unwrap();
            // Request one extra row to detect whether another page exists without guessing totals.
            let probe_limit = limit.saturating_add(1);
            let (items, total, has_more): (serde_json::Value, Option<usize>, bool) = if ctx.is_bridge() {
                let mut qs = vec![format!("limit={probe_limit}"), format!("offset={offset}")];
                if let Some(q) = args.query.as_deref().filter(|s| !s.trim().is_empty()) {
                    qs.push(format!("q={}", crate::web::percent_encode_str(q.trim())));
                }
                if let Some(st) = args.status.as_deref().filter(|s| !s.trim().is_empty()) {
                    qs.push(format!("status={}", crate::web::percent_encode_str(st.trim())));
                }
                let raw = match ctx.bridge_get(&format!("/api/campaigns/{campaign_id}/recipients?{}", qs.join("&"))) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e)),
                };
                let val: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
                let mut rows = val
                    .get("recipients")
                    .or_else(|| val.is_array().then_some(&val))
                    .and_then(serde_json::Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let total = val
                    .get("total")
                    .and_then(serde_json::Value::as_u64)
                    .map(|n| n as usize);
                let has_more = rows.len() > limit
                    || total.is_some_and(|t| offset + rows.len().min(limit) < t);
                rows.truncate(limit);
                (serde_json::Value::Array(rows), total, has_more)
            } else {
                match ctx.sidecar().archive().list_recipients_for_campaign(
                    campaign_id,
                    args.query.as_deref().filter(|s| !s.trim().is_empty()),
                    args.status.as_deref().filter(|s| !s.trim().is_empty()),
                    probe_limit,
                    offset,
                ) {
                    Ok(mut rows) => {
                        let has_more = rows.len() > limit;
                        rows.truncate(limit);
                        (serde_json::to_value(rows).unwrap_or_default(), None, has_more)
                    }
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            };
            ToolOutput::ok(output::format_recipients(campaign_id, &items, total, offset, has_more))
        }
        "variables" => {
            let campaign_id = cid.unwrap();
            let fields: Vec<String> = if ctx.is_bridge() {
                match ctx.bridge_get(&format!("/api/campaigns/{campaign_id}/custom-fields")) {
                    Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                        .ok()
                        .and_then(|v| serde_json::from_value(v["fields"].clone()).ok())
                        .unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            } else {
                match ctx.sidecar().archive().campaign_custom_field_keys(campaign_id) {
                    Ok(f) => f,
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            };
            ToolOutput::ok(output::format_variables(campaign_id, &fields))
        }
        "runs" => {
            let campaign_id = cid.unwrap();
            let value: serde_json::Value = if ctx.is_bridge() {
                match ctx.bridge_get(&format!("/api/campaigns/{campaign_id}/runs")) {
                    Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            } else {
                match ctx.sidecar().archive().list_runs_for_campaign(campaign_id) {
                    Ok(runs) => serde_json::to_value(runs).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            };
            ToolOutput::ok(output::format_runs(campaign_id, &value))
        }
        "logs" => {
            let campaign_id = cid.unwrap();
            let value: serde_json::Value = if ctx.is_bridge() {
                let mut qs = vec![format!("limit={limit}")];
                if let Some(q) = args.query.as_deref().filter(|s| !s.trim().is_empty()) {
                    qs.push(format!("q={}", crate::web::percent_encode_str(q.trim())));
                }
                if let Some(st) = args.status.as_deref().filter(|s| !s.trim().is_empty()) {
                    qs.push(format!("status={}", crate::web::percent_encode_str(st.trim())));
                }
                let path = match rid {
                    Some(run_id) => format!("/api/runs/{run_id}/logs?{}", qs.join("&")),
                    None => format!("/api/campaigns/{campaign_id}/logs?{}", qs.join("&")),
                };
                match ctx.bridge_get(&path) {
                    Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            } else {
                let archive = ctx.sidecar().archive();
                let res = match rid {
                    Some(run_id) => archive.list_logs_for_run(
                        run_id,
                        args.query.as_deref().filter(|s| !s.trim().is_empty()),
                        args.status.as_deref().filter(|s| !s.trim().is_empty()),
                        limit,
                    ),
                    None => archive.list_logs_for_campaign(
                        campaign_id,
                        args.query.as_deref().filter(|s| !s.trim().is_empty()),
                        args.status.as_deref().filter(|s| !s.trim().is_empty()),
                        limit,
                    ),
                };
                match res {
                    Ok(logs) => serde_json::to_value(logs).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&format!("Campaign {campaign_id}")), &e)),
                }
            };
            ToolOutput::ok(output::format_logs(campaign_id, rid, &value))
        }
        _ => unreachable!("validated above"),
    }
}
