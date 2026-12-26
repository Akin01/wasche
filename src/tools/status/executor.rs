//! Execution logic for `status` (works in both direct and bridge modes).

use std::collections::BTreeMap;

use crate::account::AccountSummary;
use crate::tools::{ToolContext, ToolOutput};

use super::{args::StatusArgs, error, output};

pub async fn execute(ctx: &ToolContext, args: StatusArgs) -> ToolOutput {
    let filter_id = match args.validate() {
        Ok(id) => id,
        Err(msg) => return ToolOutput::err(msg),
    };

    let (accounts, contact_counts) = if ctx.is_bridge() {
        let accounts_raw = match ctx.bridge_get("/api/accounts") {
            Ok(s) => s,
            Err(e) => return ToolOutput::err(error::from_raw(&e)),
        };
        let accounts: Vec<AccountSummary> = match serde_json::from_str(&accounts_raw) {
            Ok(v) => v,
            Err(e) => return ToolOutput::err(error::from_raw(&e.to_string())),
        };
        let counts = fetch_bridge_contact_counts(ctx);
        (accounts, counts)
    } else {
        let accounts = ctx.account_manager().list_accounts().await;
        let counts = ctx
            .sidecar()
            .archive()
            .contact_counts_by_account()
            .unwrap_or_default()
            .into_iter()
            .collect();
        (accounts, counts)
    };

    if let Some(target) = filter_id {
        let Some(account) = accounts.into_iter().find(|a| a.account_id == target) else {
            return ToolOutput::err(error::account_not_found(target));
        };
        return ToolOutput::ok(output::format_status(&[account], &contact_counts));
    }

    ToolOutput::ok(output::format_status(&accounts, &contact_counts))
}

fn fetch_bridge_contact_counts(ctx: &ToolContext) -> BTreeMap<String, usize> {
    let Ok(raw) = ctx.bridge_get("/api/contacts/accounts") else {
        return BTreeMap::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return BTreeMap::new();
    };
    val.get("accounts")
        .or_else(|| val.as_array().map(|_| &val))
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = item.get("account_id")?.as_str()?.to_string();
                    let count = item
                        .get("count")
                        .or_else(|| item.get("contact_count"))?
                        .as_u64()? as usize;
                    Some((id, count))
                })
                .collect()
        })
        .unwrap_or_default()
}
