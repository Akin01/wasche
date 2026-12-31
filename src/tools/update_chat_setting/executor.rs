//! Execution logic for `update_chat_setting` (direct and bridge modes).

use crate::tools::{ToolContext, ToolOutput};
use crate::whatsapp::ChatSettingAction;

use super::{args::UpdateChatSettingArgs, error, output};

pub async fn execute(ctx: &ToolContext, args: UpdateChatSettingArgs) -> ToolOutput {
    let (raw_chat, action, duration_seconds) = match args.validate() {
        Ok(v) => v,
        Err(msg) => return ToolOutput::err(msg),
    };
    let account_id = match ctx.resolve_account(args.account_id.as_deref()).await {
        Ok(id) => id,
        Err(e) => return ToolOutput::err(error::from_raw(raw_chat, &e)),
    };
    let chat_jid = match ctx.resolve_chat_jid(&account_id, raw_chat).await {
        Ok(j) => j,
        Err(e) => return ToolOutput::err(error::from_raw(raw_chat, &e)),
    };

    if matches!(action, "mark_read" | "mark_unread") {
        let read = action == "mark_read";
        let outcome: serde_json::Value = if ctx.is_bridge() {
            let suffix = if read { "read" } else { "unread" };
            let path = format!("{}/{suffix}", ToolContext::chat_api_path(&account_id, &chat_jid));
            let raw = match ctx.bridge_post_empty(&path) {
                Ok(s) => s,
                Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, &e)),
            };
            serde_json::from_str(&raw).unwrap_or_default()
        } else {
            match ctx
                .account_manager()
                .mark_chat_read(&account_id, &chat_jid, read)
                .await
            {
                Ok(o) => serde_json::to_value(o).unwrap_or_default(),
                Err(e) => return ToolOutput::err(error::from_anyhow(&chat_jid, &e)),
            }
        };
        return ToolOutput::ok(output::format_read_state(&account_id, &chat_jid, action, &outcome));
    }

    let parsed = ChatSettingAction::parse(action).expect("validated");
    if ctx.is_bridge() {
        let path = format!("{}/setting", ToolContext::chat_api_path(&account_id, &chat_jid));
        let body = serde_json::json!({
            "action": action,
            "duration_seconds": duration_seconds,
        });
        if let Err(e) = ctx.bridge_post_json(&path, &body) {
            return ToolOutput::err(error::from_raw(&chat_jid, &e));
        }
    } else if let Err(e) = ctx
        .account_manager()
        .apply_chat_setting(&account_id, &chat_jid, parsed, duration_seconds)
        .await
    {
        return ToolOutput::err(error::from_anyhow(&chat_jid, &e));
    }

    ToolOutput::ok(output::format_setting(&account_id, &chat_jid, action, duration_seconds))
}
