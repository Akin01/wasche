//! Execution logic for `list_contact` (direct and bridge modes).

use crate::tools::{ToolContext, ToolOutput};

use super::args::{ListContactArgs, ValidatedListContact};
use super::{error, output};

pub async fn execute(ctx: &ToolContext, args: ListContactArgs) -> ToolOutput {
    let req = match args.validate() {
        Ok(r) => r,
        Err(msg) => return ToolOutput::err(msg),
    };

    match req {
        ValidatedListContact::Groups => {
            let groups = if ctx.is_bridge() {
                let raw = match ctx.bridge_get("/api/contact-groups") {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(&e)),
                };
                match serde_json::from_str::<serde_json::Value>(&raw) {
                    Ok(v) => v,
                    Err(e) => return ToolOutput::err(error::from_raw(&e.to_string())),
                }
            } else {
                match ctx.sidecar().archive().list_contact_groups() {
                    Ok(list) => serde_json::json!({ "groups": list }),
                    Err(e) => return ToolOutput::err(error::from_raw(&e.to_string())),
                }
            };
            ToolOutput::ok(output::format_groups(&groups))
        }
        ValidatedListContact::Contacts {
            query,
            group_id,
            group_name,
            limit,
            offset,
            account_id,
        } => {
            let resolved_group_id = if group_id.is_some() || group_name.is_some() {
                match ctx.resolve_contact_group_id(group_id, group_name) {
                    Ok(id) => Some(id),
                    Err(e) => return ToolOutput::err(error::from_raw(&e)),
                }
            } else {
                None
            };

            let (contacts, total): (serde_json::Value, usize) = if ctx.is_bridge() {
                let mut qs = vec![format!("limit={limit}"), format!("offset={offset}")];
                if let Some(q) = query {
                    qs.push(format!("q={}", crate::web::percent_encode_str(q)));
                }
                if let Some(acc) = account_id {
                    qs.push(format!("account_id={}", crate::web::percent_encode_str(acc)));
                }
                if let Some(gid) = resolved_group_id {
                    qs.push(format!("group_id={gid}"));
                }
                let raw = match ctx.bridge_get(&format!("/api/contacts?{}", qs.join("&"))) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(&e)),
                };
                let val: serde_json::Value = match serde_json::from_str(&raw) {
                    Ok(v) => v,
                    Err(e) => return ToolOutput::err(error::from_raw(&e.to_string())),
                };
                let total = val
                    .get("total")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize;
                (val, total)
            } else {
                let archive = ctx.sidecar().archive();
                let list = match archive.list_contacts(account_id, query, resolved_group_id, limit, offset) {
                    Ok(c) => c,
                    Err(e) => return ToolOutput::err(error::from_raw(&e.to_string())),
                };
                let total = archive
                    .get_contacts_count(account_id, query, resolved_group_id)
                    .unwrap_or(list.len());
                (serde_json::json!({ "contacts": list }), total)
            };

            ToolOutput::ok(output::format_contacts(&contacts, total, offset))
        }
    }
}
