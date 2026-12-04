//! Full-text search over stored chat messages: an FTS5 index of `chat_messages.body` and
//! `file_name` (external content, so the text is stored once), kept current by triggers.

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::group_chats::{ChatKind, contact_name, shown_name_sql};
use super::{Archive, ArchiveError};

/// The index and the triggers that keep it in step with `chat_messages`. Created once by the
/// archive migration, which then builds the index from the stored messages.
pub(super) const FTS_SCHEMA: &str = "
CREATE VIRTUAL TABLE chat_messages_fts USING fts5(
    body, file_name,
    content = 'chat_messages', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER chat_messages_fts_insert AFTER INSERT ON chat_messages BEGIN
    INSERT INTO chat_messages_fts (rowid, body, file_name)
        VALUES (new.id, new.body, new.file_name);
END;
CREATE TRIGGER chat_messages_fts_delete AFTER DELETE ON chat_messages BEGIN
    INSERT INTO chat_messages_fts (chat_messages_fts, rowid, body, file_name)
        VALUES ('delete', old.id, old.body, old.file_name);
END;
CREATE TRIGGER chat_messages_fts_update AFTER UPDATE OF body, file_name ON chat_messages BEGIN
    INSERT INTO chat_messages_fts (chat_messages_fts, rowid, body, file_name)
        VALUES ('delete', old.id, old.body, old.file_name);
    INSERT INTO chat_messages_fts (rowid, body, file_name)
        VALUES (new.id, new.body, new.file_name);
END;
";

/// Marks the start of a matched term in [`MessageSearchHit::snippet`].
pub const SNIPPET_MATCH_START: char = '\u{2}';
/// Marks the end of a matched term in [`MessageSearchHit::snippet`].
pub const SNIPPET_MATCH_END: char = '\u{3}';

/// Words of context a snippet shows around the matches.
const SNIPPET_TOKENS: i64 = 16;

/// One message matching a search.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct MessageSearchHit {
    pub account_id: String,
    pub chat_jid: String,
    pub chat_kind: ChatKind,
    /// Group subject or the person's name, as the chat lists show it; `None` when unknown.
    pub chat_title: Option<String>,
    pub message_id: String,
    /// The message's row id (`id` of the chat message pages).
    pub row_id: i64,
    pub timestamp_ms: i64,
    pub from_me: bool,
    pub sender_name: Option<String>,
    /// Plain text around the match: each matched term between [`SNIPPET_MATCH_START`] and
    /// [`SNIPPET_MATCH_END`], `…` where the text was cut.
    pub snippet: String,
}

/// One page of search hits, in the order the search asked for.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct MessageSearchPage {
    pub hits: Vec<MessageSearchHit>,
    /// More hits follow this page.
    pub has_more: bool,
}

/// The order of search hits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageSearchSort {
    /// Best match (bm25) first, newest first among equal matches.
    #[default]
    Relevance,
    /// Newest message first.
    Recent,
}

impl MessageSearchSort {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "relevance" => Some(Self::Relevance),
            "recent" => Some(Self::Recent),
            _ => None,
        }
    }
}

/// The FTS5 query for what the user typed: each word a quoted prefix term, all of them
/// required. Quoting keeps FTS5 operators and quotes in the input literal. Words without a
/// letter or digit are dropped; `None` when none is left.
fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" AND "))
}

impl Archive {
    /// Messages matching `query` in the chats the chat lists show, in `sort` order.
    /// `account_id`, `kind` and `chat_jid` narrow the search. A query shorter than 2
    /// characters, or without a letter or digit, is [`ArchiveError::Invalid`].
    #[allow(clippy::too_many_arguments)]
    pub fn search_chat_messages(
        &self,
        query: &str,
        account_id: Option<&str>,
        kind: Option<ChatKind>,
        chat_jid: Option<&str>,
        sort: MessageSearchSort,
        limit: usize,
        offset: usize,
    ) -> Result<MessageSearchPage> {
        let query = query.trim();
        if query.chars().count() < 2 {
            return Err(ArchiveError::Invalid(
                "Search text must be at least 2 characters".to_string(),
            )
            .into());
        }
        let Some(fts) = fts_query(query) else {
            return Err(
                ArchiveError::Invalid("Search text needs a letter or a digit".to_string()).into(),
            );
        };
        let conn = self.conn.lock().unwrap();
        // The inner query ranks and cuts the page; names are looked up for that page only.
        // Newest-first skips bm25: the rank is only needed to order by relevance.
        let (score, inner_order, outer_order) = match sort {
            MessageSearchSort::Relevance => (
                "bm25(chat_messages_fts)",
                "score, m.timestamp_ms DESC, m.id DESC",
                "h.score, h.timestamp_ms DESC, h.id DESC",
            ),
            MessageSearchSort::Recent => (
                "0",
                "m.timestamp_ms DESC, m.id DESC",
                "h.timestamp_ms DESC, h.id DESC",
            ),
        };
        let sql = format!(
            "SELECT h.account_id, h.chat_jid, h.is_group, h.subject,
                COALESCE({full_name}, {first_name}, {chat_name}, {push_name}),
                h.message_id, h.id, h.timestamp_ms, h.from_me, {sender_name}, h.push_name
             FROM (
                SELECT m.id, m.account_id, m.chat_jid, m.message_id, m.timestamp_ms, m.from_me,
                    m.sender_jid, m.push_name, g.jid IS NOT NULL AS is_group, g.subject,
                    p.display_name, {score} AS score
                FROM chat_messages_fts
                JOIN chat_messages m ON m.id = chat_messages_fts.rowid
                LEFT JOIN wa_group_chats g ON g.account_id = m.account_id AND g.jid = m.chat_jid
                LEFT JOIN wa_personal_chats p
                    ON p.account_id = m.account_id AND p.jid = m.chat_jid
                WHERE chat_messages_fts MATCH ?1
                  AND (g.jid IS NOT NULL OR p.jid IS NOT NULL)
                  AND (?2 IS NULL OR m.account_id = ?2)
                  AND (?3 IS NULL OR (g.jid IS NOT NULL) = ?3)
                  AND (?4 IS NULL OR m.chat_jid = ?4)
                ORDER BY {inner_order}
                LIMIT ?5 OFFSET ?6
             ) h
             LEFT JOIN contacts pc ON NOT h.is_group AND pc.id = h.chat_jid
             LEFT JOIN contacts c ON c.id = h.sender_jid
             ORDER BY {outer_order}",
            full_name = shown_name_sql("pc.full_name"),
            first_name = shown_name_sql("pc.first_name"),
            chat_name = shown_name_sql("h.display_name"),
            push_name = shown_name_sql("pc.push_name"),
            sender_name = contact_name("c"),
        );
        let groups_only = kind.map(|k| k == ChatKind::Group);
        let mut hits = conn
            .prepare_cached(&sql)?
            .query_map(
                params![
                    fts,
                    account_id,
                    groups_only,
                    chat_jid,
                    limit as i64 + 1,
                    offset as i64
                ],
                |r| {
                    let is_group: bool = r.get(2)?;
                    Ok(MessageSearchHit {
                        account_id: r.get(0)?,
                        chat_jid: r.get(1)?,
                        chat_kind: if is_group {
                            ChatKind::Group
                        } else {
                            ChatKind::Personal
                        },
                        chat_title: if is_group { r.get(3)? } else { r.get(4)? },
                        message_id: r.get(5)?,
                        row_id: r.get(6)?,
                        timestamp_ms: r.get(7)?,
                        from_me: r.get(8)?,
                        sender_name: r.get::<_, Option<String>>(9)?.or(r.get(10)?),
                        snippet: String::new(),
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let has_more = hits.len() > limit;
        hits.truncate(limit);
        // Snippets cost a read and a tokenisation of the message: only for the page shown.
        let mut snippet = conn.prepare_cached(
            "SELECT snippet(chat_messages_fts, -1, ?3, ?4, '…', ?5) FROM chat_messages_fts
             WHERE chat_messages_fts MATCH ?1 AND rowid = ?2",
        )?;
        for hit in &mut hits {
            hit.snippet = snippet
                .query_row(
                    params![
                        fts,
                        hit.row_id,
                        SNIPPET_MATCH_START.to_string(),
                        SNIPPET_MATCH_END.to_string(),
                        SNIPPET_TOKENS
                    ],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
                .unwrap_or_default();
        }
        Ok(MessageSearchPage { hits, has_more })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{ChatMessageRow, Contact, GroupChatOverview, MessageOrigin};

    const GROUP: &str = "120363000000000001@g.us";
    const BUDI: &str = "628111@s.whatsapp.net";
    const BUDI_LID: &str = "99001@lid";

    fn message(chat: &str, id: &str, ts: i64, body: &str) -> ChatMessageRow {
        ChatMessageRow {
            chat_jid: chat.to_string(),
            message_id: id.to_string(),
            sender_jid: Some(BUDI.to_string()),
            push_name: Some("budi".to_string()),
            from_me: false,
            timestamp_ms: ts,
            kind: "text",
            body: Some(body.to_string()),
            file_name: None,
            mime_type: None,
            thumbnail: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            raw: None,
            origin: MessageOrigin::Live,
            status: None,
            receipts: Vec::new(),
            child_of: None,
            deleted: None,
            edited_ms: None,
        }
    }

    /// An archive where account `work` has the group "Family" and Budi is a named contact.
    fn archive_with_chats() -> Archive {
        let archive = Archive::in_memory().unwrap();
        archive
            .sync_group_chat_overviews(
                "work",
                &[GroupChatOverview {
                    jid: GROUP.to_string(),
                    subject: Some("Family".to_string()),
                    ..Default::default()
                }],
                1,
            )
            .unwrap();
        archive
            .upsert_contact(&Contact {
                id: BUDI.to_string(),
                full_name: Some("Budi".to_string()),
                first_name: None,
                push_name: None,
                phone_number: Some("+628111".to_string()),
                avatar_url: None,
                updated_at: 1,
                groups: Vec::new(),
            })
            .unwrap();
        archive
    }

    fn found(archive: &Archive, query: &str) -> Vec<String> {
        archive
            .search_chat_messages(query, None, None, None, MessageSearchSort::Relevance, 50, 0)
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.message_id)
            .collect()
    }

    fn execute(archive: &Archive, sql: &str) {
        archive.conn.lock().unwrap().execute(sql, []).unwrap();
    }

    #[test]
    fn test_search_matches_every_word_as_a_prefix() {
        let archive = archive_with_chats();
        archive
            .insert_chat_messages(
                "work",
                &[
                    message(GROUP, "g1", 1_000, "Meeting tomorrow at the café"),
                    message(GROUP, "g2", 2_000, "meeting moved"),
                    message(BUDI, "p1", 3_000, "See you tomorrow"),
                ],
            )
            .unwrap();

        assert_eq!(found(&archive, "meet tom"), ["g1"]);
        assert_eq!(found(&archive, "  CAFE "), ["g1"]);
        assert_eq!(found(&archive, "\"tomorrow\""), found(&archive, "tomorrow"));
        let mut tomorrow = found(&archive, "tomorrow");
        tomorrow.sort();
        assert_eq!(tomorrow, ["g1", "p1"]);
        assert!(found(&archive, "meet nothing").is_empty());

        let page = archive
            .search_chat_messages(
                "meet tom",
                None,
                None,
                None,
                MessageSearchSort::Relevance,
                10,
                0,
            )
            .unwrap();
        assert!(!page.has_more);
        let hit = &page.hits[0];
        assert_eq!(hit.account_id, "work");
        assert_eq!(hit.chat_jid, GROUP);
        assert_eq!(hit.chat_kind, ChatKind::Group);
        assert_eq!(hit.chat_title.as_deref(), Some("Family"));
        assert_eq!(hit.sender_name.as_deref(), Some("Budi"));
        assert!(!hit.from_me);
        assert_eq!(hit.timestamp_ms, 1_000);
        assert_eq!(
            hit.snippet,
            "\u{2}Meeting\u{3} \u{2}tomorrow\u{3} at the café"
        );
        let listed = archive
            .list_chat_messages("work", GROUP, None, None, 50)
            .unwrap();
        let row = listed.messages.iter().find(|m| m.message_id == "g1");
        assert_eq!(row.map(|m| m.id), Some(hit.row_id));

        let personal = archive
            .search_chat_messages("see", None, None, None, MessageSearchSort::Relevance, 10, 0)
            .unwrap();
        assert_eq!(personal.hits[0].chat_kind, ChatKind::Personal);
        assert_eq!(personal.hits[0].chat_title.as_deref(), Some("Budi"));
    }

    #[test]
    fn test_search_follows_inserts_updates_and_deletes() {
        let archive = archive_with_chats();
        archive
            .insert_chat_messages("work", &[message(GROUP, "g1", 1_000, "original words")])
            .unwrap();
        assert_eq!(found(&archive, "original"), ["g1"]);

        execute(
            &archive,
            "UPDATE chat_messages SET body = 'edited text', file_name = 'report.pdf'",
        );
        assert!(found(&archive, "original").is_empty());
        assert_eq!(found(&archive, "edited"), ["g1"]);
        assert_eq!(found(&archive, "report"), ["g1"]);

        execute(&archive, "DELETE FROM chat_messages");
        assert!(found(&archive, "edited").is_empty());
        assert!(found(&archive, "report").is_empty());
    }

    #[test]
    fn test_search_text_is_taken_literally() {
        let archive = archive_with_chats();
        archive
            .insert_chat_messages("work", &[message(GROUP, "g1", 1_000, "fish OR chips")])
            .unwrap();
        for query in [
            "\"unclosed",
            "NEAR(fish chips)",
            "body:fish",
            "fish* -chips ^or",
            "'fish' (chips",
            "fish\"\"chips",
        ] {
            assert!(
                archive
                    .search_chat_messages(
                        query,
                        None,
                        None,
                        None,
                        MessageSearchSort::Relevance,
                        10,
                        0
                    )
                    .is_ok(),
                "{query}"
            );
        }
        // Operators typed by the user are words to find.
        assert_eq!(found(&archive, "fish OR chips"), ["g1"]);
        assert!(found(&archive, "fish NOT chips").is_empty());

        for query in ["", "a", "  b  ", "-- **", "\"\""] {
            let err = archive
                .search_chat_messages(query, None, None, None, MessageSearchSort::Relevance, 10, 0)
                .unwrap_err();
            assert!(
                matches!(
                    err.downcast_ref::<ArchiveError>(),
                    Some(ArchiveError::Invalid(_))
                ),
                "{query}: {err}"
            );
        }
    }

    #[test]
    fn test_search_filters_and_pages() {
        let archive = archive_with_chats();
        archive
            .sync_group_chat_overviews(
                "sales",
                &[GroupChatOverview {
                    jid: GROUP.to_string(),
                    subject: Some("Family".to_string()),
                    ..Default::default()
                }],
                1,
            )
            .unwrap();
        archive
            .insert_chat_messages(
                "work",
                &[
                    message(GROUP, "work-group", 1_000, "invoice sent"),
                    message(BUDI, "work-budi", 2_000, "invoice sent"),
                    // A group the chat lists do not show.
                    message("120363000000000009@g.us", "hidden", 3_000, "invoice sent"),
                ],
            )
            .unwrap();
        archive
            .insert_chat_messages(
                "sales",
                &[message(GROUP, "sales-group", 4_000, "invoice sent")],
            )
            .unwrap();

        let search = |account, kind, chat, limit, offset| -> (Vec<String>, bool) {
            let page = archive
                .search_chat_messages(
                    "invoice",
                    account,
                    kind,
                    chat,
                    MessageSearchSort::Relevance,
                    limit,
                    offset,
                )
                .unwrap();
            (
                page.hits.into_iter().map(|h| h.message_id).collect(),
                page.has_more,
            )
        };
        // Equal matches come newest first.
        assert_eq!(
            search(None, None, None, 10, 0),
            (
                vec![
                    "sales-group".into(),
                    "work-budi".into(),
                    "work-group".into()
                ],
                false
            )
        );
        assert_eq!(
            search(Some("work"), None, None, 10, 0).0,
            ["work-budi", "work-group"]
        );
        assert_eq!(
            search(Some("work"), Some(ChatKind::Group), None, 10, 0).0,
            ["work-group"]
        );
        assert_eq!(
            search(None, Some(ChatKind::Personal), None, 10, 0).0,
            ["work-budi"]
        );
        assert_eq!(
            search(Some("work"), None, Some(GROUP), 10, 0).0,
            ["work-group"]
        );
        assert_eq!(
            search(None, None, None, 2, 0),
            (vec!["sales-group".into(), "work-budi".into()], true)
        );
        assert_eq!(
            search(None, None, None, 2, 2),
            (vec!["work-group".into()], false)
        );
    }

    #[test]
    fn test_search_sorts_by_relevance_or_recency() {
        let archive = archive_with_chats();
        archive
            .insert_chat_messages(
                "work",
                &[
                    message(GROUP, "best", 1_000, "invoice invoice"),
                    message(
                        GROUP,
                        "mid",
                        2_000,
                        "the invoice for the march order is here",
                    ),
                    message(
                        GROUP,
                        "new",
                        3_000,
                        "invoice sent today with a note on delivery",
                    ),
                    // Same time as `new`, stored after it.
                    message(BUDI, "tie", 3_000, "a copy of the invoice for the shop"),
                ],
            )
            .unwrap();
        let search = |sort, limit, offset| -> (Vec<String>, bool) {
            let page = archive
                .search_chat_messages("invoice", None, None, None, sort, limit, offset)
                .unwrap();
            (
                page.hits.into_iter().map(|h| h.message_id).collect(),
                page.has_more,
            )
        };

        assert_eq!(search(MessageSearchSort::Relevance, 10, 0).0[0], "best");
        assert_eq!(
            search(MessageSearchSort::Recent, 10, 0).0,
            ["tie", "new", "mid", "best"]
        );
        assert_eq!(
            search(MessageSearchSort::Recent, 2, 0),
            (vec!["tie".into(), "new".into()], true)
        );
        assert_eq!(
            search(MessageSearchSort::Recent, 2, 2),
            (vec!["mid".into(), "best".into()], false)
        );
        let in_chat = archive
            .search_chat_messages(
                "invoice",
                Some("work"),
                None,
                Some(GROUP),
                MessageSearchSort::Recent,
                10,
                0,
            )
            .unwrap();
        let ids: Vec<_> = in_chat.hits.iter().map(|h| h.message_id.as_str()).collect();
        assert_eq!(ids, ["new", "mid", "best"]);
        assert!(in_chat.hits[0].snippet.contains("\u{2}invoice\u{3}"));

        assert_eq!(
            MessageSearchSort::parse(" recent "),
            Some(MessageSearchSort::Recent)
        );
        assert_eq!(
            MessageSearchSort::parse("relevance"),
            Some(MessageSearchSort::Relevance)
        );
        assert_eq!(MessageSearchSort::parse("oldest"), None);
    }

    #[test]
    fn test_snippets_mark_matches_and_cuts() {
        let archive = archive_with_chats();
        let words: Vec<String> = (1..=40).map(|i| format!("word{i}")).collect();
        let mut long = words.clone();
        long[29] = "needle".to_string();
        archive
            .insert_chat_messages("work", &[message(GROUP, "long", 1_000, &long.join(" "))])
            .unwrap();
        let hit = archive
            .search_chat_messages(
                "needle",
                None,
                None,
                None,
                MessageSearchSort::Relevance,
                10,
                0,
            )
            .unwrap()
            .hits
            .remove(0);
        assert!(hit.snippet.contains("\u{2}needle\u{3}"), "{}", hit.snippet);
        assert!(hit.snippet.starts_with('…'), "{}", hit.snippet);
        assert!(!hit.snippet.contains("word1 "), "{}", hit.snippet);
    }

    #[test]
    fn test_merged_lid_chat_stays_searchable() {
        let archive = archive_with_chats();
        archive
            .insert_chat_messages(
                "work",
                &[message(BUDI_LID, "l1", 1_000, "hello from the lid")],
            )
            .unwrap();
        assert!(archive.merge_personal_chat("work", BUDI_LID, BUDI).unwrap());

        let hits = archive
            .search_chat_messages(
                "hello lid",
                None,
                None,
                None,
                MessageSearchSort::Relevance,
                10,
                0,
            )
            .unwrap()
            .hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].chat_jid, BUDI);
        assert_eq!(hits[0].chat_title.as_deref(), Some("Budi"));
    }
}
