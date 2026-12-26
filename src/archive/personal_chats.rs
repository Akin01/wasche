//! Personal (1:1) WhatsApp chats per managed account: the chat list kept beside
//! `chat_messages`, a chat's contact details, and the merge of a LID chat into the
//! phone-number chat of the same person.

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::Archive;
use super::group_chats::{
    ChatMessageRow, GroupChat, GroupChatDetail, insert_messages, phone_from_jid, shown_name_sql,
};
use super::media_children;
use super::message_changes;
use super::read_state::{self, HistoryReadState};

/// A personal chat as listed in the tree.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct PersonalChat {
    pub account_id: String,
    /// Canonical JID: `<digits>@s.whatsapp.net`, or `…@lid` while it is not resolved.
    pub jid: String,
    /// `+<digits>` when known.
    pub phone_number: Option<String>,
    /// Contact name, else the name the chat carried in a history sync or a push name.
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    /// Newest stored message, unix milliseconds.
    pub last_message_at: Option<i64>,
    pub message_count: i64,
    pub updated_at: i64,
    /// Incoming messages newer than the read point (reactions and history notices aside).
    pub unread_count: i64,
    /// Marked unread here or on the phone.
    pub marked_unread: bool,
    /// Incoming messages newer than this (unix ms) are unread; `None`: all of them are.
    pub read_upto_ms: Option<i64>,
}

/// A contact group the person of a personal chat belongs to.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatContactGroup {
    pub id: i64,
    pub name: String,
    pub color: Option<String>,
}

/// A personal chat with its contact details. `connected` and `send_block_reason` describe the
/// live state and are set by the caller.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct PersonalChatDetail {
    #[serde(flatten)]
    pub chat: PersonalChat,
    pub contact_groups: Vec<ChatContactGroup>,
    pub connected: bool,
    /// `offline` while the account is not connected.
    pub send_block_reason: Option<&'static str>,
}

/// One entry of the chat list, tagged with its `kind`.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatListItem {
    Group(GroupChat),
    Personal(PersonalChat),
}

/// A chat's detail, tagged with its `kind`.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatDetail {
    Group(Box<GroupChatDetail>),
    Personal(Box<PersonalChatDetail>),
}

/// Columns of a personal chat. `key` is the alias providing `account_id` and `jid`, `p` the
/// joined `wa_personal_chats` row and `c` the joined `contacts` row.
fn personal_chat_columns(key: &str) -> String {
    format!(
        "{key}.account_id, {key}.jid, c.phone_number,
        COALESCE({}, {}, {}, {}) AS name,
        c.avatar_url, p.last_message_ms,
        (SELECT COUNT(*) FROM chat_messages m
            WHERE m.account_id = {key}.account_id AND m.chat_jid = {key}.jid),
        COALESCE(p.updated_at, 0), p.read_upto_ms, COALESCE(p.marked_unread, 0),
        (SELECT COUNT(*) FROM chat_messages m
            WHERE m.account_id = {key}.account_id AND m.chat_jid = {key}.jid
              AND m.timestamp_ms > COALESCE(p.read_upto_ms, -1) AND {})",
        shown_name_sql("c.full_name"),
        shown_name_sql("c.first_name"),
        shown_name_sql("p.display_name"),
        shown_name_sql("c.push_name"),
        unread_message_filter!(),
    )
}

fn map_personal_chat(row: &rusqlite::Row) -> rusqlite::Result<PersonalChat> {
    let jid: String = row.get(1)?;
    Ok(PersonalChat {
        account_id: row.get(0)?,
        phone_number: phone_from_jid(&jid).or(row.get(2)?),
        jid,
        name: row.get(3)?,
        avatar_url: row.get(4)?,
        last_message_at: row.get(5)?,
        message_count: row.get(6)?,
        updated_at: row.get(7)?,
        read_upto_ms: row.get(8)?,
        marked_unread: row.get(9)?,
        unread_count: row.get(10)?,
    })
}

impl Archive {
    /// Personal chats of one account (or all), newest message first. `query` matches the
    /// shown name, the JID or the phone number. Chats that only hold `system` notices
    /// (such as WhatsApp's `e2e encrypted` or business privacy stubs) are excluded so
    /// history sync does not fill the list with empty ghost chats.
    pub fn personal_chats(
        &self,
        account_id: Option<&str>,
        query: Option<&str>,
    ) -> Result<Vec<PersonalChat>> {
        let conn = self.conn.lock().unwrap();
        let pattern = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| format!("%{q}%"));
        let chats = conn
            .prepare_cached(&format!(
                "SELECT * FROM (
                    SELECT {columns}
                    FROM wa_personal_chats p
                    LEFT JOIN contacts c ON c.id = p.jid
                    WHERE (?1 IS NULL OR p.account_id = ?1)
                      AND EXISTS (
                          SELECT 1 FROM chat_messages m
                          WHERE m.account_id = p.account_id
                            AND m.chat_jid = p.jid
                            AND m.kind <> 'system'
                      )
                 )
                 WHERE (?2 IS NULL OR name LIKE ?2 OR jid LIKE ?2 OR phone_number LIKE ?2)
                 ORDER BY last_message_ms IS NULL, last_message_ms DESC, jid",
                columns = personal_chat_columns("p"),
            ))?
            .query_map(params![account_id, pattern], map_personal_chat)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(chats)
    }

    /// A personal chat with the contact groups of its person. A chat with nothing stored yet
    /// is returned empty (no messages, `updated_at` 0).
    pub fn get_personal_chat_detail(
        &self,
        account_id: &str,
        jid: &str,
    ) -> Result<PersonalChatDetail> {
        let conn = self.conn.lock().unwrap();
        let chat = conn
            .prepare_cached(&format!(
                "SELECT {columns}
                 FROM (SELECT ?1 AS account_id, ?2 AS jid) k
                 LEFT JOIN wa_personal_chats p ON p.account_id = k.account_id AND p.jid = k.jid
                 LEFT JOIN contacts c ON c.id = k.jid",
                columns = personal_chat_columns("k"),
            ))?
            .query_row(params![account_id, jid], map_personal_chat)?;
        let contact_groups = conn
            .prepare_cached(
                "SELECT g.id, g.name, g.color FROM contact_group_members gm
                 JOIN contact_groups g ON g.id = gm.group_id
                 WHERE gm.contact_id = ?1
                 ORDER BY lower(g.name), g.id",
            )?
            .query_map(params![jid], |r| {
                Ok(ChatContactGroup {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(PersonalChatDetail {
            chat,
            contact_groups,
            connected: false,
            send_block_reason: None,
        })
    }

    /// Stores one history-sync personal conversation: its messages, `name` (the name the phone
    /// gave the chat) as the chat's display name and, when the conversation tells, its read
    /// state. Returns new messages stored.
    pub fn ingest_personal_chat_history(
        &self,
        account_id: &str,
        jid: &str,
        name: Option<&str>,
        messages: &[ChatMessageRow],
        read: Option<&HistoryReadState>,
    ) -> Result<usize> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let inserted = insert_messages(&tx, account_id, messages)?;
        if let Some(name) = name {
            tx.execute(
                "UPDATE wa_personal_chats SET display_name = ?3 WHERE account_id = ?1 AND jid = ?2",
                params![account_id, jid, name],
            )?;
        }
        if let Some(read) = read {
            read_state::apply_history_read_state(&tx, account_id, jid, read)?;
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Personal chats of an account still keyed by a LID (no phone number known yet).
    pub fn lid_personal_chats(&self, account_id: &str) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let jids = conn
            .prepare_cached(
                "SELECT jid FROM wa_personal_chats WHERE account_id = ?1 AND jid LIKE '%@lid'",
            )?
            .query_map(params![account_id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(jids)
    }

    /// Moves the LID chat `lid_jid` into the phone-number chat `pn_jid` of the same person, in
    /// one transaction: its messages (a message stored under both keeps the phone-number copy)
    /// with their receipts and second messages (HD files, motion videos), the LID as sender or
    /// quoted sender of those messages, and its list row (name, newest message, read state and
    /// history request state fill what the phone-number row lacks). `false` when no LID chat
    /// is stored.
    pub fn merge_personal_chat(
        &self,
        account_id: &str,
        lid_jid: &str,
        pn_jid: &str,
    ) -> Result<bool> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let exists = tx
            .query_row(
                "SELECT 1 FROM wa_personal_chats WHERE account_id = ?1 AND jid = ?2",
                params![account_id, lid_jid],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !exists {
            return Ok(false);
        }
        let now = super::group_chats::now_secs();
        tx.execute(
            "UPDATE OR IGNORE chat_messages SET chat_jid = ?3 WHERE account_id = ?1 AND chat_jid = ?2",
            params![account_id, lid_jid, pn_jid],
        )?;
        // What is left are copies of messages already stored under the phone number; their
        // second messages go to those.
        tx.execute(
            "INSERT OR IGNORE INTO chat_message_children (message_id, association, child_id, raw)
             SELECT p.id, ch.association, ch.child_id, ch.raw
             FROM chat_messages l
             JOIN chat_message_children ch ON ch.message_id = l.id
             JOIN chat_messages p ON p.account_id = l.account_id AND p.chat_jid = ?3
                AND p.message_id = l.message_id
             WHERE l.account_id = ?1 AND l.chat_jid = ?2",
            params![account_id, lid_jid, pn_jid],
        )?;
        tx.execute(
            "DELETE FROM chat_messages WHERE account_id = ?1 AND chat_jid = ?2",
            params![account_id, lid_jid],
        )?;
        // Second messages and changes waiting for a message follow it.
        for table in [
            "chat_message_pending_children",
            "chat_message_pending_changes",
        ] {
            tx.execute(
                &format!(
                    "UPDATE OR IGNORE {table} SET chat_jid = ?3
                     WHERE account_id = ?1 AND chat_jid = ?2"
                ),
                params![account_id, lid_jid, pn_jid],
            )?;
            tx.execute(
                &format!("DELETE FROM {table} WHERE account_id = ?1 AND chat_jid = ?2"),
                params![account_id, lid_jid],
            )?;
        }
        tx.execute(
            "UPDATE chat_messages SET sender_jid = ?3
             WHERE account_id = ?1 AND chat_jid = ?3 AND sender_jid = ?2",
            params![account_id, lid_jid, pn_jid],
        )?;
        tx.execute(
            "UPDATE chat_messages SET quoted_sender = ?3
             WHERE account_id = ?1 AND chat_jid = ?3 AND quoted_sender = ?2",
            params![account_id, lid_jid, pn_jid],
        )?;
        // Receipts follow their messages, and the person's receipts their phone number.
        tx.execute(
            "UPDATE OR IGNORE chat_message_receipts SET chat_jid = ?3
             WHERE account_id = ?1 AND chat_jid = ?2",
            params![account_id, lid_jid, pn_jid],
        )?;
        tx.execute(
            "DELETE FROM chat_message_receipts WHERE account_id = ?1 AND chat_jid = ?2",
            params![account_id, lid_jid],
        )?;
        tx.execute(
            "UPDATE OR IGNORE chat_message_receipts SET member_jid = ?3
             WHERE account_id = ?1 AND chat_jid = ?3 AND member_jid = ?2",
            params![account_id, lid_jid, pn_jid],
        )?;
        tx.execute(
            "DELETE FROM chat_message_receipts
             WHERE account_id = ?1 AND chat_jid = ?3 AND member_jid = ?2",
            params![account_id, lid_jid, pn_jid],
        )?;
        // A second message or a change waiting in one chat for a message stored in the other.
        media_children::adopt_stored_parents(&tx, account_id, pn_jid)?;
        message_changes::apply_stored_pending(&tx, account_id, pn_jid)?;
        let keep_pn = |column: &str| {
            format!(
                "{column} = CASE WHEN wa_personal_chats.history_requested_at IS NULL
                    THEN excluded.{column} ELSE wa_personal_chats.{column} END"
            )
        };
        tx.execute(
            &format!(
                "INSERT INTO wa_personal_chats
                    (account_id, jid, display_name, last_message_ms, history_requested_at,
                     history_answered_at, history_received, history_status, read_upto_ms,
                     marked_unread, updated_at)
                 SELECT account_id, ?3, display_name, last_message_ms, history_requested_at,
                     history_answered_at, history_received, history_status, read_upto_ms,
                     marked_unread, ?4
                 FROM wa_personal_chats WHERE account_id = ?1 AND jid = ?2
                 ON CONFLICT(account_id, jid) DO UPDATE SET
                    display_name = coalesce(wa_personal_chats.display_name, excluded.display_name),
                    last_message_ms = max(
                        coalesce(wa_personal_chats.last_message_ms, excluded.last_message_ms),
                        coalesce(excluded.last_message_ms, wa_personal_chats.last_message_ms)),
                    read_upto_ms = max(
                        coalesce(wa_personal_chats.read_upto_ms, excluded.read_upto_ms),
                        coalesce(excluded.read_upto_ms, wa_personal_chats.read_upto_ms)),
                    marked_unread = max(wa_personal_chats.marked_unread, excluded.marked_unread),
                    {}, {}, {}, {},
                    updated_at = excluded.updated_at",
                keep_pn("history_answered_at"),
                keep_pn("history_received"),
                keep_pn("history_status"),
                keep_pn("history_requested_at"),
            ),
            params![account_id, lid_jid, pn_jid, now],
        )?;
        tx.execute(
            "DELETE FROM wa_personal_chats WHERE account_id = ?1 AND jid = ?2",
            params![account_id, lid_jid],
        )?;
        tx.commit()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{Contact, MessageOrigin};

    const BUDI: &str = "628111@s.whatsapp.net";
    const BUDI_LID: &str = "99001@lid";
    const SITI: &str = "628222@s.whatsapp.net";

    fn message(chat: &str, id: &str, ts: i64, from_me: bool, push: Option<&str>) -> ChatMessageRow {
        ChatMessageRow {
            chat_jid: chat.to_string(),
            message_id: id.to_string(),
            sender_jid: Some(
                if from_me {
                    "628999@s.whatsapp.net"
                } else {
                    chat
                }
                .to_string(),
            ),
            push_name: push.map(str::to_string),
            from_me,
            timestamp_ms: ts,
            kind: "text",
            body: Some(format!("body {id}")),
            file_name: None,
            mime_type: None,
            thumbnail: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            raw: None,
            origin: if from_me {
                MessageOrigin::Sent
            } else {
                MessageOrigin::Live
            },
            status: None,
            receipts: Vec::new(),
            child_of: None,
            deleted: None,
            edited_ms: None,
        }
    }

    fn contact(id: &str, full_name: Option<&str>, push_name: Option<&str>) -> Contact {
        Contact {
            id: id.to_string(),
            full_name: full_name.map(str::to_string),
            first_name: None,
            push_name: push_name.map(str::to_string),
            phone_number: phone_from_jid(id),
            avatar_url: None,
            updated_at: 1,
            groups: Vec::new(),
        }
    }

    fn message_ids(archive: &Archive, chat: &str) -> Vec<String> {
        archive
            .list_chat_messages("work", chat, None, None, 50)
            .unwrap()
            .messages
            .into_iter()
            .map(|m| m.message_id)
            .collect()
    }

    #[test]
    fn test_personal_chats_are_listed_newest_first_with_names() {
        let archive = Archive::in_memory().unwrap();
        archive
            .insert_chat_messages(
                "work",
                &[
                    message(BUDI, "B1", 1_000, false, Some("budi push")),
                    // A sent message (campaign or composer) opens the chat too.
                    message(SITI, "S1", 3_000, true, None),
                    message(BUDI, "B2", 2_000, true, None),
                    message("120363000000000001@g.us", "G1", 9_000, false, Some("x")),
                ],
            )
            .unwrap();

        let chats = archive.personal_chats(Some("work"), None).unwrap();
        let listed: Vec<_> = chats
            .iter()
            .map(|c| {
                (
                    c.jid.as_str(),
                    c.name.as_deref(),
                    c.last_message_at,
                    c.message_count,
                )
            })
            .collect();
        assert_eq!(
            listed,
            [
                (SITI, None, Some(3_000), 1),
                (BUDI, Some("budi push"), Some(2_000), 2),
            ]
        );
        assert_eq!(chats[1].phone_number.as_deref(), Some("+628111"));

        // The contact's own name wins over the chat's push name; a phone-only name does not.
        archive
            .upsert_contact(&contact(BUDI, Some("Budi Santoso"), None))
            .unwrap();
        archive
            .upsert_contact(&contact(SITI, Some("+62 822"), None))
            .unwrap();
        let chats = archive.personal_chats(None, Some("santoso")).unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].name.as_deref(), Some("Budi Santoso"));
        assert_eq!(
            archive.personal_chats(None, Some("628222")).unwrap()[0].name,
            None
        );
        assert!(
            archive
                .personal_chats(Some("sales"), None)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn test_personal_chat_detail_lists_contact_groups() {
        let archive = Archive::in_memory().unwrap();
        archive
            .insert_chat_messages("work", &[message(BUDI, "B1", 1_000, false, None)])
            .unwrap();
        let vip = archive
            .create_contact_group("VIP", None, Some("#53bdeb"), 1)
            .unwrap();
        let leads = archive
            .create_contact_group("leads", None, None, 1)
            .unwrap();
        archive.upsert_contact(&contact(BUDI, None, None)).unwrap();
        for group in [&vip, &leads] {
            archive
                .add_contacts_to_group(group.id, &[BUDI.to_string()], 1)
                .unwrap();
        }

        let detail = archive.get_personal_chat_detail("work", BUDI).unwrap();
        assert_eq!(detail.chat.message_count, 1);
        assert_eq!(
            detail.contact_groups,
            [
                ChatContactGroup {
                    id: leads.id,
                    name: "leads".to_string(),
                    color: None,
                },
                ChatContactGroup {
                    id: vip.id,
                    name: "VIP".to_string(),
                    color: Some("#53bdeb".to_string()),
                },
            ]
        );

        // Nothing stored yet: an empty chat, not an error.
        let empty = archive.get_personal_chat_detail("work", SITI).unwrap();
        assert_eq!(empty.chat.message_count, 0);
        assert_eq!(empty.chat.last_message_at, None);
        assert_eq!(empty.chat.phone_number.as_deref(), Some("+628222"));
        assert!(empty.contact_groups.is_empty());
    }

    #[test]
    fn test_lid_chat_merges_into_phone_number_chat_without_duplicates() {
        let archive = Archive::in_memory().unwrap();
        let mut quoted = message(BUDI_LID, "L2", 2_000, true, None);
        quoted.quoted_sender = Some(BUDI_LID.to_string());
        archive
            .insert_chat_messages(
                "work",
                &[
                    message(BUDI_LID, "L1", 1_000, false, Some("Budi")),
                    quoted,
                    // Stored under both keys: the phone-number copy is kept.
                    message(BUDI_LID, "BOTH", 3_000, false, Some("Budi")),
                ],
            )
            .unwrap();
        archive
            .mark_history_requested("work", BUDI_LID, 5_000)
            .unwrap();
        let mut both = message(BUDI, "BOTH", 3_000, false, None);
        both.body = Some("phone-number copy".to_string());
        archive
            .insert_chat_messages("work", &[both, message(BUDI, "P1", 4_000, false, None)])
            .unwrap();
        assert_eq!(archive.lid_personal_chats("work").unwrap(), [BUDI_LID]);

        assert!(archive.merge_personal_chat("work", BUDI_LID, BUDI).unwrap());
        assert!(!archive.merge_personal_chat("work", BUDI_LID, BUDI).unwrap());

        assert_eq!(message_ids(&archive, BUDI), ["P1", "BOTH", "L2", "L1"]);
        assert!(message_ids(&archive, BUDI_LID).is_empty());
        let page = archive
            .list_chat_messages("work", BUDI, None, None, 50)
            .unwrap();
        let by_id = |id: &str| page.messages.iter().find(|m| m.message_id == id).unwrap();
        assert_eq!(by_id("BOTH").body.as_deref(), Some("phone-number copy"));
        assert_eq!(by_id("L1").sender_jid.as_deref(), Some(BUDI));
        assert_eq!(by_id("L2").quoted_sender.as_deref(), Some(BUDI));
        assert_eq!(page.history_sync.unwrap().requested_at_ms, 5_000);

        let chats = archive.personal_chats(Some("work"), None).unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].jid, BUDI);
        assert_eq!(chats[0].name.as_deref(), Some("Budi"));
        assert_eq!(chats[0].last_message_at, Some(4_000));
        assert_eq!(chats[0].message_count, 4);
        assert!(archive.lid_personal_chats("work").unwrap().is_empty());
    }

    #[test]
    fn test_history_name_wins_over_push_name() {
        let archive = Archive::in_memory().unwrap();
        archive
            .insert_chat_messages("work", &[message(BUDI, "B1", 1_000, false, Some("push"))])
            .unwrap();
        let inserted = archive
            .ingest_personal_chat_history(
                "work",
                BUDI,
                Some("Budi (phone book)"),
                &[
                    message(BUDI, "B0", 500, false, None),
                    message(BUDI, "B1", 1_000, false, None),
                ],
                None,
            )
            .unwrap();
        assert_eq!(inserted, 1);
        let chats = archive.personal_chats(Some("work"), None).unwrap();
        assert_eq!(chats[0].name.as_deref(), Some("Budi (phone book)"));
        assert_eq!(chats[0].last_message_at, Some(1_000));

        // A conversation without stored messages does not open a chat.
        archive
            .ingest_personal_chat_history("work", SITI, Some("Siti"), &[], None)
            .unwrap();
        assert_eq!(archive.personal_chats(None, None).unwrap().len(), 1);
    }

    #[test]
    fn test_personal_chats_hides_system_only_stub_chats() {
        let archive = Archive::in_memory().unwrap();
        let mut stub_only = message("217965966442743@lid", "SYS1", 5_000, true, None);
        stub_only.kind = "system";
        stub_only.body = Some("e2e encrypted".to_string());

        let mut real_chat_sys = message(BUDI, "SYS2", 2_000, true, None);
        real_chat_sys.kind = "system";
        real_chat_sys.body = Some("e2e encrypted".to_string());

        let mut biz_stub = message("30185046978786@lid", "SYS3", 4_000, true, None);
        biz_stub.kind = "system";
        biz_stub.body = Some("biz privacy mode to fb: ChatGPT".to_string());

        archive
            .insert_chat_messages(
                "work",
                &[
                    stub_only,
                    biz_stub,
                    real_chat_sys,
                    message(BUDI, "M1", 1_000, false, Some("Budi")),
                ],
            )
            .unwrap();

        let chats = archive.personal_chats(Some("work"), None).unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].jid, BUDI);
        assert_eq!(chats[0].message_count, 2);
    }
}
