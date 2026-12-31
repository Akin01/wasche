//! Execution logic for `get_message` (read-only; never marks chats read).

use crate::archive::MessageAround;
use crate::tools::{ToolContext, ToolOutput};

use super::{
    args::{GetMessageArgs, ValidatedGetMessageArgs},
    error, output,
};

pub async fn execute(ctx: &ToolContext, args: GetMessageArgs) -> ToolOutput {
    let ValidatedGetMessageArgs {
        chat_id: raw_chat,
        limit,
        before_ms,
        around_id,
        around_ms,
    } = match args.validate() {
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

    let page: serde_json::Value = if ctx.is_bridge() {
        let mut qs = vec![format!("limit={limit}")];
        if let Some(ms) = before_ms {
            qs.push(format!("before={ms}"));
        }
        if let Some(id) = around_id {
            qs.push(format!("around={}", crate::web::percent_encode_str(id)));
        }
        if let Some(ms) = around_ms {
            qs.push(format!("around_ms={ms}"));
        }
        let path = format!("{}/messages?{}", ToolContext::chat_api_path(&account_id, &chat_jid), qs.join("&"));
        let raw = match ctx.bridge_get(&path) {
            Ok(s) => s,
            Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, &e)),
        };
        match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, &e.to_string())),
        }
    } else {
        let archive = ctx.sidecar().archive();
        let res = if let Some(id) = around_id {
            archive.list_chat_messages_around(&account_id, &chat_jid, MessageAround::MessageId(id), limit)
        } else if let Some(ms) = around_ms {
            archive.list_chat_messages_around(&account_id, &chat_jid, MessageAround::Time(ms), limit)
        } else {
            archive.list_chat_messages(&account_id, &chat_jid, before_ms, None, limit)
        };
        match res {
            Ok(p) => match serde_json::to_value(p) {
                Ok(v) => v,
                Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, &e.to_string())),
            },
            Err(e) => return ToolOutput::err(error::from_anyhow(&chat_jid, &e)),
        }
    };

    ToolOutput::ok(output::format_messages(&chat_jid, &page))
}
