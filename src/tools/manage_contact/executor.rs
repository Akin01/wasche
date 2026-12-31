//! Execution logic for `manage_contact` (contacts + local contact segments).

use crate::archive::{ContactImportEntry, ContactImportOptions};
use crate::import::{ColumnOverrides, parse_file};
use crate::pacing::normalize_phone_number;
use crate::tools::shared::{configured_upload_roots, invalid_field, validate_upload_path};
use crate::tools::{ToolContext, ToolOutput};

use super::args::ManageContactArgs;
use super::{error, output};

pub async fn execute(ctx: &ToolContext, args: ManageContactArgs) -> ToolOutput {
    let action = match args.validate() {
        Ok(a) => a,
        Err(msg) => return ToolOutput::err(msg),
    };

    match action {
        "sync" => {
            let acc = args.account_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let count = if ctx.is_bridge() {
                let body = match acc {
                    Some(id) => serde_json::json!({ "account_id": id }),
                    None => serde_json::json!({}),
                };
                match ctx.bridge_post_json("/api/contacts/sync", &body) {
                    Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                        .ok()
                        .and_then(|v| v.get("synced").or_else(|| v.get("count")).and_then(serde_json::Value::as_u64))
                        .unwrap_or(0) as usize,
                    Err(e) => return ToolOutput::err(error::from_raw(acc, &e)),
                }
            } else {
                let res = match acc {
                    Some(id) => ctx.account_manager().sync_account_contacts(Some(id)).await,
                    None => ctx.account_manager().sync_all_contacts().await,
                };
                match res {
                    Ok(c) => c,
                    Err(e) => return ToolOutput::err(error::from_anyhow(acc, &e)),
                }
            };
            ToolOutput::ok(output::format_simple(
                "Contact Sync",
                "sync",
                &format!("Synced contacts: {count}"),
            ))
        }
        "get_avatar" => {
            let raw_contact = args.contact.as_deref().unwrap().trim();
            let target_jid = normalize_phone_number(raw_contact)
                .map(|(_, jid)| jid)
                .unwrap_or_else(|| raw_contact.to_string());
            let url: Option<String> = if ctx.is_bridge() {
                let path = format!(
                    "/api/contacts/{}/avatar",
                    crate::web::percent_encode_str(&target_jid)
                );
                match ctx.bridge_get(&path) {
                    Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                        .ok()
                        .and_then(|v| v.get("avatar_url").and_then(serde_json::Value::as_str).map(ToString::to_string)),
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&target_jid), &e)),
                }
            } else {
                match ctx.account_manager().get_contact_avatar_url(&target_jid).await {
                    Ok(u) => u,
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&target_jid), &e)),
                }
            };
            ToolOutput::ok(output::format_avatar(&target_jid, url.as_deref()))
        }
        "update" => {
            let raw_contact = args.contact.as_deref().unwrap().trim();
            let name = args.name.as_deref().unwrap().trim();
            if ctx.is_bridge() {
                let path = format!(
                    "/api/contacts/{}",
                    crate::web::percent_encode_str(raw_contact)
                );
                if let Err(e) = ctx.bridge_put_json(&path, &serde_json::json!({ "name": name })) {
                    return ToolOutput::err(error::from_raw(Some(raw_contact), &e));
                }
            } else if let Err(e) = ctx
                .sidecar()
                .archive()
                .update_contact_name(raw_contact, name)
            {
                return ToolOutput::err(error::from_anyhow(Some(raw_contact), &e));
            }
            ToolOutput::ok(output::format_updated(raw_contact, name))
        }
        "delete" => {
            let ids: Vec<String> = args
                .contacts
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let (deleted, unresolved) = if ctx.is_bridge() {
                let raw = match ctx.bridge_post_json(
                    "/api/contacts/delete",
                    &serde_json::json!({ "contact_ids": ids }),
                ) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
                };
                let val: serde_json::Value = match serde_json::from_str(&raw) {
                    Ok(v) => v,
                    Err(e) => return ToolOutput::err(error::from_raw(None, &e.to_string())),
                };
                (
                    val["deleted"].as_u64().unwrap_or(0) as usize,
                    serde_json::from_value::<Vec<String>>(val["unresolved"].clone()).unwrap_or_default(),
                )
            } else {
                match ctx.sidecar().archive().delete_contacts(&ids) {
                    Ok(res) => (res.deleted, res.unresolved),
                    Err(e) => return ToolOutput::err(error::from_anyhow(None, &e)),
                }
            };
            ToolOutput::ok(output::format_batch("Contacts Deleted", "delete", deleted, &unresolved))
        }
        "import" => {
            let entries: Vec<ContactImportEntry> = if let Some(raw_path) = args.file_path.as_deref() {
                let roots = configured_upload_roots();
                let path = match validate_upload_path("manage_contact", "file_path", raw_path, roots.as_deref()) {
                    Ok(p) => p,
                    Err(msg) => return ToolOutput::err(msg),
                };
                let sheet = match parse_file(
                    &path,
                    ColumnOverrides {
                        phone_column: args.phone_column.as_deref(),
                        name_column: args.name_column.as_deref(),
                    },
                ) {
                    Ok(s) => s,
                    Err(e) => {
                        return ToolOutput::err(invalid_field(
                            "manage_contact",
                            format!("Could not parse spreadsheet: {e}"),
                            Some(raw_path),
                            Some("Pass a valid .csv, .xlsx, or .xls file and verify phone_column/name_column."),
                        ));
                    }
                };
                sheet.contact_entries()
            } else {
                args.contacts
                    .unwrap_or_default()
                    .into_iter()
                    .map(|raw| ContactImportEntry {
                        phone_number: raw,
                        name: None,
                    })
                    .collect()
            };

            let group_id = if args.group_id.is_some() || args.group_name.is_some() {
                match ctx.resolve_contact_group_id(args.group_id.as_deref(), args.group_name.as_deref()) {
                    Ok(id) => Some(id),
                    Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
                }
            } else {
                None
            };

            let (imported, skipped, group_label) = if ctx.is_bridge() {
                let items: Vec<serde_json::Value> = entries
                    .iter()
                    .map(|e| serde_json::json!({ "phone_number": e.phone_number, "name": e.name }))
                    .collect();
                let body = serde_json::json!({
                    "contacts": items,
                    "default_country_code": args.default_country_code,
                    "account_id": args.account_id,
                    "group_id": group_id,
                    "new_group_name": args.new_group_name,
                });
                let raw = match ctx.bridge_post_json("/api/contacts/import", &body) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
                };
                let val: serde_json::Value = match serde_json::from_str(&raw) {
                    Ok(v) => v,
                    Err(e) => return ToolOutput::err(error::from_raw(None, &e.to_string())),
                };
                let imported = val["imported"].as_u64().unwrap_or(0) as usize;
                let skipped = val["invalid"].as_array().map(Vec::len).unwrap_or(0);
                let label = val
                    .get("group")
                    .and_then(|g| g.get("name"))
                    .and_then(serde_json::Value::as_str)
                    .map(ToString::to_string);
                (imported, skipped, label)
            } else {
                let options = ContactImportOptions {
                    default_country_code: args.default_country_code,
                    account_id: args.account_id,
                    group_id,
                    new_group_name: args.new_group_name,
                };
                match ctx
                    .sidecar()
                    .archive()
                    .import_contacts(&entries, &options, ToolContext::now_secs())
                {
                    Ok(res) => (
                        res.imported,
                        res.invalid.len(),
                        res.group.map(|g| format!("{} ({})", g.name, g.id)),
                    ),
                    Err(e) => return ToolOutput::err(error::from_anyhow(None, &e)),
                }
            };
            ToolOutput::ok(output::format_import(imported, skipped, group_label.as_deref()))
        }
        "create_group" => {
            let name = args.group_name.as_deref().unwrap().trim();
            let (id, gname) = if ctx.is_bridge() {
                let body = serde_json::json!({
                    "name": name,
                    "description": args.description,
                    "color": args.color,
                });
                let raw = match ctx.bridge_post_json("/api/contact-groups", &body) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(Some(name), &e)),
                };
                let val: serde_json::Value = match serde_json::from_str(&raw) {
                    Ok(v) => v,
                    Err(e) => return ToolOutput::err(error::from_raw(Some(name), &e.to_string())),
                };
                (
                    val["group"]["id"].as_i64().unwrap_or(0),
                    val["group"]["name"].as_str().unwrap_or(name).to_string(),
                )
            } else {
                match ctx.sidecar().archive().create_contact_group(
                    name,
                    args.description.as_deref(),
                    args.color.as_deref(),
                    ToolContext::now_secs(),
                ) {
                    Ok(g) => (g.id, g.name),
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(name), &e)),
                }
            };
            ToolOutput::ok(output::format_simple(
                "Contact Group Created",
                "create_group",
                &format!("Group: {gname} ({id})"),
            ))
        }
        "update_group" => {
            let gid = match ctx.resolve_contact_group_id(args.group_id.as_deref(), args.group_name.as_deref()) {
                Ok(id) => id,
                Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
            };
            let label = if ctx.is_bridge() {
                let body = serde_json::json!({
                    "name": args.new_group_name,
                    "description": args.description,
                    "color": args.color,
                });
                let raw = match ctx.bridge_put_json(&format!("/api/contact-groups/{gid}"), &body) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&gid.to_string()), &e)),
                };
                serde_json::from_str::<serde_json::Value>(&raw)
                    .ok()
                    .and_then(|v| v["group"]["name"].as_str().map(ToString::to_string))
                    .unwrap_or_else(|| gid.to_string())
            } else {
                match ctx.sidecar().archive().update_contact_group(
                    gid,
                    args.new_group_name.as_deref(),
                    args.description.as_deref(),
                    args.color.as_deref(),
                    ToolContext::now_secs(),
                ) {
                    Ok(g) => g.name,
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&gid.to_string()), &e)),
                }
            };
            ToolOutput::ok(output::format_simple(
                "Contact Group Updated",
                "update_group",
                &format!("Group: {label} ({gid})"),
            ))
        }
        "delete_group" => {
            let gid = match ctx.resolve_contact_group_id(args.group_id.as_deref(), args.group_name.as_deref()) {
                Ok(id) => id,
                Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
            };
            if ctx.is_bridge() {
                if let Err(e) = ctx.bridge_delete(&format!("/api/contact-groups/{gid}")) {
                    return ToolOutput::err(error::from_raw(Some(&gid.to_string()), &e));
                }
            } else if let Err(e) = ctx.sidecar().archive().delete_contact_group(gid) {
                return ToolOutput::err(error::from_anyhow(Some(&gid.to_string()), &e));
            }
            ToolOutput::ok(output::format_simple(
                "Contact Group Deleted",
                "delete_group",
                &format!("Group ID: {gid} (contacts were kept)"),
            ))
        }
        "add_to_group" | "remove_from_group" => {
            let adding = action == "add_to_group";
            let gid = match ctx.resolve_contact_group_id(args.group_id.as_deref(), args.group_name.as_deref()) {
                Ok(id) => id,
                Err(e) => return ToolOutput::err(error::from_raw(None, &e)),
            };
            let contacts: Vec<String> = args
                .contacts
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect();
            let (changed, unresolved) = if ctx.is_bridge() {
                let path = if adding {
                    format!("/api/contact-groups/{gid}/members")
                } else {
                    format!("/api/contact-groups/{gid}/members/delete")
                };
                let raw = match ctx.bridge_post_json(&path, &serde_json::json!({ "contact_ids": contacts })) {
                    Ok(s) => s,
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&gid.to_string()), &e)),
                };
                let val: serde_json::Value = match serde_json::from_str(&raw) {
                    Ok(v) => v,
                    Err(e) => return ToolOutput::err(error::from_raw(Some(&gid.to_string()), &e.to_string())),
                };
                (
                    val[if adding { "added" } else { "removed" }].as_u64().unwrap_or(0) as usize,
                    serde_json::from_value::<Vec<String>>(val["unresolved"].clone()).unwrap_or_default(),
                )
            } else {
                let archive = ctx.sidecar().archive();
                let res = if adding {
                    archive.add_contacts_to_group(gid, &contacts, ToolContext::now_secs())
                } else {
                    archive.remove_contacts_from_group(gid, &contacts, ToolContext::now_secs())
                };
                match res {
                    Ok(c) => (c.changed, c.unresolved),
                    Err(e) => return ToolOutput::err(error::from_anyhow(Some(&gid.to_string()), &e)),
                }
            };
            ToolOutput::ok(output::format_group_members(action, gid, changed, &unresolved))
        }
        _ => unreachable!("validated above"),
    }
}
