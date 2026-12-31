//! Execution logic for `list_chat` (direct and bridge modes).

use crate::archive::ChatKind;
use crate::tools::{ToolContext, ToolOutput};

use super::{
    args::{ListChatArgs, ValidatedListChatArgs},
    error, output,
};

pub async fn execute(ctx: &ToolContext, args: ListChatArgs) -> ToolOutput {
    let ValidatedListChatArgs {
        kind,
        query,
        refresh,
        account_id,
    } = match args.validate() {
        Ok(v) => v,
        Err(msg) => return ToolOutput::err(msg),
    };

    let value: serde_json::Value = if ctx.is_bridge() {
        let mut qs = Vec::new();
        if let Some(acc) = account_id {
            qs.push(format!("account_id={}", crate::web::percent_encode_str(acc)));
        }
        if let Some(k) = kind {
            let name = match k {
                ChatKind::Group => "group",
                ChatKind::Personal => "personal",
            };
            qs.push(format!("kind={name}"));
        }
        if let Some(q) = query {
            qs.push(format!("query={}", crate::web::percent_encode_str(q)));
        }
        if refresh {
            qs.push("refresh=1".to_string());
        }
        let path = if qs.is_empty() {
            "/api/chats".to_string()
        } else {
            format!("/api/chats?{}", qs.join("&"))
        };
        let raw = match ctx.bridge_get(&path) {
            Ok(s) => s,
            Err(e) => return ToolOutput::err(error::from_raw(&e)),
        };
        match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return ToolOutput::err(error::from_raw(&e.to_string())),
        }
    } else {
        match ctx
            .account_manager()
            .list_chats(account_id, kind, query, refresh)
            .await
        {
            Ok(list) => match serde_json::to_value(list) {
                Ok(v) => v,
                Err(e) => return ToolOutput::err(error::from_raw(&e.to_string())),
            },
            Err(e) => return ToolOutput::err(error::from_anyhow(&e)),
        }
    };

    ToolOutput::ok(output::format_chats(&value, account_id))
}
