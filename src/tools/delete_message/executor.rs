//! Execution logic for `delete_message` (never falls back from `everyone` to `me`).

use crate::tools::{ToolContext, ToolOutput};
use crate::whatsapp::DeleteScope;

use super::{args::DeleteMessageArgs, error, output};

pub async fn execute(ctx: &ToolContext, args: DeleteMessageArgs) -> ToolOutput {
    let (raw_chat, message_id, scope) = match args.validate() {
        Ok(v) => v,
        Err(msg) => return ToolOutput::err(msg),
    };
    let account_id = match ctx.resolve_account(args.account_id.as_deref()).await {
        Ok(id) => id,
        Err(e) => return ToolOutput::err(error::from_raw(raw_chat, message_id, &e)),
    };
    let chat_jid = match ctx.resolve_chat_jid(&account_id, raw_chat).await {
        Ok(j) => j,
        Err(e) => return ToolOutput::err(error::from_raw(raw_chat, message_id, &e)),
    };
    let scope_str = match scope {
        DeleteScope::Everyone => "everyone",
        DeleteScope::Me => "me",
    };

    let result: serde_json::Value = if ctx.is_bridge() {
        let path = format!(
            "{}/messages/{}/delete",
            ToolContext::chat_api_path(&account_id, &chat_jid),
            crate::web::percent_encode_str(message_id)
        );
        let raw = match ctx.bridge_post_json(&path, &serde_json::json!({ "scope": scope_str })) {
            Ok(s) => s,
            Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, message_id, &e)),
        };
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        match ctx
            .account_manager()
            .delete_chat_message(&account_id, &chat_jid, message_id, scope)
            .await
        {
            Ok(del) => serde_json::to_value(del).unwrap_or_default(),
            Err(e) => return ToolOutput::err(error::from_anyhow(&chat_jid, message_id, &e)),
        }
    };

    ToolOutput::ok(output::format_deleted(&account_id, &chat_jid, message_id, scope_str, &result))
}
