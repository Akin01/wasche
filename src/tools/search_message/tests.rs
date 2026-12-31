//! Unit tests for `search_message`.

use serde_json::json;

use super::args::SearchMessageArgs;
use super::output::format_hits;
use crate::archive::MessageSearchSort;

#[test]
fn validates_query_sort_and_limit_bounds() {
    assert!(SearchMessageArgs { query: "   ".into(), ..Default::default() }.validate().is_err());
    assert!(
        SearchMessageArgs {
            query: "venue".into(),
            limit: Some(101),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    let (_, _, _, sort, limit, offset, _) = SearchMessageArgs {
        query: "venue".into(),
        sort: Some("recent".into()),
        ..Default::default()
    }
    .validate()
    .unwrap();
    assert_eq!((sort, limit, offset), (MessageSearchSort::Recent, 30, 0));
}

#[test]
fn formats_empty_and_paginated_hits() {
    let empty = format_hits("venue", "relevance", "All accounts", &json!({ "hits": [] }), 0);
    assert!(empty.contains("=== Search Results (0) ==="));
    assert!(empty.contains("sync_history"));

    let hits = json!({
        "hits": [
            {
                "account_id": "work",
                "chat_jid": "120363@g.us",
                "chat_title": "Weekend Plans",
                "message_id": "M9",
                "from_me": false,
                "sender_name": "Maya",
                "timestamp_ms": 1_766_484_000_000_i64,
                "snippet": "The \u{2}venue\u{3} opens at six."
            }
        ],
        "has_more": true
    });
    let out = format_hits("venue", "relevance", "All accounts", &hits, 0);
    assert!(out.contains("Account: work | Chat ID: 120363@g.us (Weekend Plans) | Message ID: M9 | Maya"));
    assert!(out.contains("> The **venue** opens at six."));
    assert!(!out.contains('\u{2}'));
    assert!(!out.contains('\u{3}'));
    assert!(out.contains("Next offset: 1"));
}
