//! Execution logic for `manage_group_member` (direct and bridge modes).

use crate::tools::{ToolContext, ToolOutput};
use crate::whatsapp::GroupMemberOutcome;

use super::{args::ManageGroupMemberArgs, error, output};

pub async fn execute(ctx: &ToolContext, args: ManageGroupMemberArgs) -> ToolOutput {
    let (chat_id, action, members) = match args.validate() {
        Ok(v) => v,
        Err(msg) => return ToolOutput::err(msg),
    };
    let account_id = match ctx.resolve_account(args.account_id.as_deref()).await {
        Ok(id) => id,
        Err(e) => return ToolOutput::err(error::from_raw(chat_id, &e)),
    };
    let member_list: Vec<String> = members.into_iter().map(ToString::to_string).collect();

    let outcomes: Vec<GroupMemberOutcome> = if ctx.is_bridge() {
        let path = format!("{}/members", ToolContext::chat_api_path(&account_id, chat_id));
        let body = serde_json::json!({
            "action": action.as_str(),
            "member_ids": member_list,
        });
        let raw = match ctx.bridge_post_json(&path, &body) {
            Ok(s) => s,
            Err(e) => return ToolOutput::err(error::from_raw(chat_id, &e)),
        };
        serde_json::from_str::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| serde_json::from_value(v["outcomes"].clone()).ok())
            .unwrap_or_default()
    } else {
        match ctx
            .account_manager()
            .manage_group_members(&account_id, chat_id, action, &member_list)
            .await
        {
            Ok(o) => o,
            Err(e) => return ToolOutput::err(error::from_anyhow(chat_id, &e)),
        }
    };

    ToolOutput::ok(output::format_outcomes(&account_id, chat_id, action.as_str(), &outcomes))
}
