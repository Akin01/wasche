//! Execution logic for `update_message` (direct and bridge modes).

use crate::tools::{ToolContext, ToolOutput};

use super::{args::UpdateMessageArgs, error, output};

pub async fn execute(ctx: &ToolContext, args: UpdateMessageArgs) -> ToolOutput {
    let (raw_chat, message_id, action) = match args.validate() {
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

    if action == "edit" {
        let text = args.text.as_deref().unwrap().trim();
        let edited: serde_json::Value = if ctx.is_bridge() {
            let path = format!(
                "{}/messages/{}/edit",
                ToolContext::chat_api_path(&account_id, &chat_jid),
                crate::web::percent_encode_str(message_id)
            );
            let raw = match ctx.bridge_post_json(&path, &serde_json::json!({ "text": text })) {
                Ok(s) => s,
                Err(e) => return ToolOutput::err(error::from_raw(&chat_jid, message_id, &e)),
            };
            serde_json::from_str::<serde_json::Value>(&raw)
                .ok()
                .and_then(|v| v.get("message").cloned())
                .unwrap_or_default()
        } else {
            match ctx
                .account_manager()
                .edit_chat_message(&account_id, &chat_jid, message_id, text)
                .await
            {
                Ok(m) => serde_json::to_value(m).unwrap_or_default(),
                Err(e) => return ToolOutput::err(error::from_anyhow(&chat_jid, message_id, &e)),
            }
        };
        let edited_ms = edited.get("edited_ms").and_then(serde_json::Value::as_i64);
        return ToolOutput::ok(output::format_edited(&account_id, &chat_jid, message_id, text, edited_ms));
    }

    if ctx.is_bridge() {
        let path = format!(
            "{}/messages/{}/action",
            ToolContext::chat_api_path(&account_id, &chat_jid),
            crate::web::percent_encode_str(message_id)
        );
        let body = serde_json::json!({
            "action": action,
            "emoji": args.emoji.as_deref().map(str::trim),
            "duration_seconds": args.duration_seconds,
        });
        if let Err(e) = ctx.bridge_post_json(&path, &body) {
            return ToolOutput::err(error::from_raw(&chat_jid, message_id, &e));
        }
        return ToolOutput::ok(output::format_action(
            &account_id,
            &chat_jid,
            message_id,
            action,
            args.emoji.as_deref().map(str::trim),
            args.duration_seconds,
        ));
    }

    let manager = ctx.account_manager();
    let res = match action {
        "react" => {
            manager
                .react_chat_message(&account_id, &chat_jid, message_id, args.emoji.as_deref().unwrap().trim())
                .await
                .map(|()| None)
        }
        "unreact" => manager
            .react_chat_message(&account_id, &chat_jid, message_id, "")
            .await
            .map(|()| None),
        "star" => manager
            .star_chat_message(&account_id, &chat_jid, message_id, true)
            .await
            .map(|()| None),
        "unstar" => manager
            .star_chat_message(&account_id, &chat_jid, message_id, false)
            .await
            .map(|()| None),
        "pin" => manager
            .pin_chat_message(&account_id, &chat_jid, message_id, args.duration_seconds)
            .await
            .map(Some),
        "unpin" => manager
            .unpin_chat_message(&account_id, &chat_jid, message_id)
            .await
            .map(|()| None),
        _ => unreachable!("validated above"),
    };
    match res {
        Ok(pin_secs) => ToolOutput::ok(output::format_action(
            &account_id,
            &chat_jid,
            message_id,
            action,
            args.emoji.as_deref().map(str::trim),
            pin_secs,
        )),
        Err(e) => ToolOutput::err(error::from_anyhow(&chat_jid, message_id, &e)),
    }
}
