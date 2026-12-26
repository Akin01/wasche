//! Execution logic for `sync_history` (direct and bridge modes).

use crate::tools::{ToolContext, ToolOutput};

use super::args::{SyncHistoryArgs, ValidatedSyncHistory};
use super::{error, output};

pub async fn execute(ctx: &ToolContext, args: SyncHistoryArgs) -> ToolOutput {
    let req = match args.validate() {
        Ok(r) => r,
        Err(msg) => return ToolOutput::err(msg),
    };
    let account_id = match ctx.resolve_account(args.account_id.as_deref()).await {
        Ok(id) => id,
        Err(e) => return ToolOutput::err(error::from_raw("", &e)),
    };

    match req {
        ValidatedSyncHistory::Chat { chat_id: raw_chat, count } => {
            let chat_jid = match ctx.resolve_chat_jid(&account_id, raw_chat).await {
                Ok(j) => j,
                Err(e) => return ToolOutput::err(error::from_raw(raw_chat, &e)),
            };
            if ctx.is_bridge() {
                let path = format!("{}/history/sync", ToolContext::chat_api_path(&account_id, &chat_jid));
                if let Err(e) = ctx.bridge_post_json(&path, &serde_json::json!({ "count": count })) {
                    return ToolOutput::err(error::from_raw(&chat_jid, &e));
                }
            } else if let Err(e) = ctx
                .account_manager()
                .request_chat_history(&account_id, &chat_jid, count as i32)
                .await
            {
                return ToolOutput::err(error::from_anyhow(&chat_jid, &e));
            }
            ToolOutput::ok(output::format_chat_sync(&account_id, &chat_jid, count))
        }
        ValidatedSyncHistory::Full { days, from_timestamp } => {
            let value: serde_json::Value = if ctx.is_bridge() {
                let path = format!(
                    "/api/accounts/{}/history/full-sync",
                    crate::web::percent_encode_str(&account_id)
                );
                let raw = match ctx.bridge_post_json(
                    &path,
                    &serde_json::json!({ "days": days, "from": from_timestamp }),
                ) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(&account_id, &e)),
                };
                match serde_json::from_str::<serde_json::Value>(&raw) {
                    Ok(v) => v.get("request").cloned().unwrap_or(v),
                    Err(e) => return ToolOutput::err(error::from_raw(&account_id, &e.to_string())),
                }
            } else {
                match ctx
                    .account_manager()
                    .request_full_history_sync(&account_id, from_timestamp, days)
                    .await
                {
                    Ok(res) => serde_json::to_value(res).unwrap_or_default(),
                    Err(e) => return ToolOutput::err(error::from_anyhow(&account_id, &e)),
                }
            };
            ToolOutput::ok(output::format_full_sync(&account_id, &value))
        }
    }
}
