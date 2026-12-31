//! Execution logic for `get_chat` (supports both direct and group chats).

use crate::archive::{ChatKind, chat_kind};
use crate::tools::{ToolContext, ToolOutput};

use super::{args::GetChatArgs, error, output};

pub async fn execute(ctx: &ToolContext, args: GetChatArgs) -> ToolOutput {
    let (raw_chat, include_members, refresh) = match args.validate() {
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
    let is_group = chat_kind(&chat_jid) == Some(ChatKind::Group);
    if include_members && !is_group {
        return ToolOutput::err(error::members_on_direct_chat(&chat_jid));
    }

    let detail: serde_json::Value = if ctx.is_bridge() {
        let mut path = ToolContext::chat_api_path(&account_id, &chat_jid);
        if refresh && is_group {
            path.push_str("?refresh=1");
        }
        let raw = match ctx.bridge_get(&path) {
            Ok(s) => s,
            Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, &e)),
        };
        match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, &e.to_string())),
        }
    } else {
        match ctx
            .account_manager()
            .chat_detail(&account_id, &chat_jid, refresh && is_group)
            .await
        {
            Ok(d) => match serde_json::to_value(d) {
                Ok(v) => v,
                Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, &e.to_string())),
            },
            Err(e) => return ToolOutput::err(error::from_anyhow(&chat_jid, &e)),
        }
    };

    ToolOutput::ok(output::format_chat_detail(
        &account_id,
        &chat_jid,
        &detail,
        include_members,
    ))
}
