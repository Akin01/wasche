//! Execution logic for `search_message` (direct and bridge modes).

use crate::archive::{ChatKind, MessageSearchSort, SNIPPET_MATCH_END, SNIPPET_MATCH_START};
use crate::tools::{ToolContext, ToolOutput};

use super::{args::SearchMessageArgs, error, output};

pub async fn execute(ctx: &ToolContext, args: SearchMessageArgs) -> ToolOutput {
    let (query, raw_chat, kind, sort, limit, offset, account_id) = match args.validate() {
        Ok(v) => v,
        Err(msg) => return ToolOutput::err(msg),
    };

    let resolved_chat = if let Some(chat) = raw_chat {
        let acc = match ctx.resolve_account(account_id).await {
            Ok(id) => id,
            Err(e) => return ToolOutput::err(error::from_raw(query, &e)),
        };
        match ctx.resolve_chat_jid(&acc, chat).await {
            Ok(j) => Some(j),
            Err(e) => return ToolOutput::err(error::from_raw(query, &e)),
        }
    } else {
        None
    };

    let sort_str = match sort {
        MessageSearchSort::Relevance => "relevance",
        MessageSearchSort::Recent => "recent",
    };

    let page: serde_json::Value = if ctx.is_bridge() {
        let mut qs = vec![
            format!("q={}", crate::web::percent_encode_str(query)),
            format!("sort={sort_str}"),
            format!("limit={limit}"),
            format!("offset={offset}"),
        ];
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
        if let Some(jid) = resolved_chat.as_deref() {
            qs.push(format!("jid={}", crate::web::percent_encode_str(jid)));
        }
        let raw = match ctx.bridge_get(&format!("/api/chats/search?{}", qs.join("&"))) {
            Ok(s) => s,
            Err(e) => return ToolOutput::err(error::from_raw(query, &e)),
        };
        match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return ToolOutput::err(error::from_raw(query, &e.to_string())),
        }
    } else {
        let archive = ctx.sidecar().archive();
        match archive.search_chat_messages(
            query,
            account_id,
            kind,
            resolved_chat.as_deref(),
            sort,
            limit,
            offset,
        ) {
            Ok(p) => {
                let hits: Vec<serde_json::Value> = p
                    .hits
                    .into_iter()
                    .map(|mut h| {
                        h.snippet = h
                            .snippet
                            .replace([SNIPPET_MATCH_START, SNIPPET_MATCH_END], "**");
                        serde_json::to_value(h).unwrap_or_default()
                    })
                    .collect();
                serde_json::json!({ "hits": hits, "has_more": p.has_more })
            }
            Err(e) => return ToolOutput::err(error::from_anyhow(query, &e)),
        }
    };

    let scope = match (account_id, resolved_chat.as_deref()) {
        (Some(a), Some(c)) => format!("Account {a}, Chat {c}"),
        (Some(a), None) => format!("Account {a}"),
        (None, Some(c)) => format!("Chat {c}"),
        (None, None) => "All accounts".to_string(),
    };

    ToolOutput::ok(output::format_hits(query, sort_str, &scope, &page, offset))
}
