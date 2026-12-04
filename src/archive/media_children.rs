//! Photos and videos sent in HD, and motion photos, arrive as two messages: the standard photo
//! or video first, then a second message naming it (WhatsApp's `MessageAssociation`) that
//! carries the HD file or the motion video. The phone shows them as one message, so the
//! archive keeps the second message with the first one (its parent) instead of as a row.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use tracing::info;
use whatsapp_rust::prelude::MessageExt;
use whatsapp_rust::prelude::wa;
use whatsapp_rust::waproto::codec;

use super::group_chats::{ChatKind, chat_kind};
use super::read_state::now_ms;

/// What a second message adds to its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAssociation {
    /// The HD file of a photo.
    HdImage,
    /// The HD file of a video.
    HdVideo,
    /// The short video of a motion photo.
    MotionPhoto,
}

impl MediaAssociation {
    /// WhatsApp's `MessageAssociation.AssociationType` number, as stored.
    fn code(self) -> i64 {
        match self {
            Self::HdVideo => 5,
            Self::HdImage => 10,
            Self::MotionPhoto => 12,
        }
    }
}

/// Whether the stored message `m` has an HD file. 5 and 10 are the codes of
/// [`MediaAssociation::HdVideo`] and [`MediaAssociation::HdImage`].
pub(super) const HD_FLAG_SQL: &str = "EXISTS (SELECT 1 FROM chat_message_children ch
    WHERE ch.message_id = m.id AND ch.association IN (5, 10))";

/// Joins `hd`, the second message with the HD file of the stored message `m`, if it has one.
pub(super) const HD_JOIN: &str = "LEFT JOIN chat_message_children hd
    ON hd.message_id = m.id AND hd.association IN (5, 10)";

/// A second message: it completes the message `parent_id` of its chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildOf {
    pub association: MediaAssociation,
    pub parent_id: String,
}

/// The message `message` completes, when it is the second message of an HD photo or video or
/// of a motion photo. Album items name their album the same way but are messages of their own.
pub fn media_child_of(message: &wa::Message) -> Option<ChildOf> {
    use wa::message_association::AssociationType;
    [message, message.get_base_message()]
        .into_iter()
        .find_map(|m| {
            let link = m
                .message_context_info
                .as_option()?
                .message_association
                .as_option()?;
            let association = match link.association_type? {
                AssociationType::HD_IMAGE_DUAL_UPLOAD => MediaAssociation::HdImage,
                AssociationType::HD_VIDEO_DUAL_UPLOAD => MediaAssociation::HdVideo,
                AssociationType::MOTION_PHOTO => MediaAssociation::MotionPhoto,
                _ => return None,
            };
            let parent_id = link
                .parent_message_key
                .as_option()?
                .id
                .as_deref()
                .filter(|id| !id.is_empty())?;
            Some(ChildOf {
                association,
                parent_id: parent_id.to_string(),
            })
        })
}

/// The tables of second messages, created by [`migrate`].
const SCHEMA: &str = "
-- Second messages stored with their parent row.
CREATE TABLE chat_message_children (
    message_id  INTEGER NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE, -- the parent
    association INTEGER NOT NULL, -- MessageAssociation type: 5 HD video, 10 HD photo, 12 motion photo
    child_id    TEXT NOT NULL,    -- the second message's WhatsApp id
    raw         BLOB NOT NULL,    -- its encoded wa::Message
    PRIMARY KEY (message_id, association)
);
CREATE INDEX idx_chat_message_children_child ON chat_message_children (child_id);

-- Second messages that arrived before their parent (history pages and the offline queue list
-- the newer message first), stored with it when it arrives.
CREATE TABLE chat_message_pending_children (
    account_id  TEXT NOT NULL,
    chat_jid    TEXT NOT NULL,
    parent_id   TEXT NOT NULL,
    association INTEGER NOT NULL,
    child_id    TEXT NOT NULL,
    raw         BLOB NOT NULL,
    received_ms INTEGER NOT NULL,
    PRIMARY KEY (account_id, chat_jid, parent_id, association)
);";

/// Stores the second message `child_id` of chat `chat_jid` (encoded as `raw`) with its parent
/// when the parent is stored, else keeps it until the parent arrives. `true` when stored with
/// the parent; then call [`requote_chat`] once the batch is stored.
pub(super) fn store_child(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    child_id: &str,
    child: &ChildOf,
    raw: &[u8],
    now_ms: i64,
) -> Result<bool> {
    let parent: Option<i64> = conn
        .prepare_cached(
            "SELECT id FROM chat_messages
             WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3",
        )?
        .query_row(params![account_id, chat_jid, child.parent_id], |r| r.get(0))
        .optional()?;
    let Some(parent_row) = parent else {
        conn.prepare_cached(
            "INSERT INTO chat_message_pending_children
                (account_id, chat_jid, parent_id, association, child_id, raw, received_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT DO NOTHING",
        )?
        .execute(params![
            account_id,
            chat_jid,
            child.parent_id,
            child.association.code(),
            child_id,
            raw,
            now_ms
        ])?;
        return Ok(false);
    };
    attach(
        conn,
        account_id,
        chat_jid,
        parent_row,
        &child.parent_id,
        child.association.code(),
        child_id,
        raw,
    )?;
    Ok(true)
}

/// Stores with the new row `parent_row` (message `parent_id`) the second messages that arrived
/// before it. `true` when there were any; then call [`requote_chat`] once the batch is stored.
pub(super) fn adopt_pending(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    parent_row: i64,
    parent_id: &str,
) -> Result<bool> {
    let pending: Vec<(i64, String, Vec<u8>)> = conn
        .prepare_cached(
            "SELECT association, child_id, raw FROM chat_message_pending_children
             WHERE account_id = ?1 AND chat_jid = ?2 AND parent_id = ?3",
        )?
        .query_map(params![account_id, chat_jid, parent_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    if pending.is_empty() {
        return Ok(false);
    }
    for (association, child_id, raw) in pending {
        attach(
            conn,
            account_id,
            chat_jid,
            parent_row,
            parent_id,
            association,
            &child_id,
            &raw,
        )?;
    }
    conn.prepare_cached(
        "DELETE FROM chat_message_pending_children
         WHERE account_id = ?1 AND chat_jid = ?2 AND parent_id = ?3",
    )?
    .execute(params![account_id, chat_jid, parent_id])?;
    Ok(true)
}

/// Stores with their parents the waiting second messages of `chat_jid` whose parent is stored
/// now: after a LID chat moved into the phone-number chat, a parent may sit in one and its
/// second message wait in the other.
pub(super) fn adopt_stored_parents(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
) -> Result<()> {
    let parents: Vec<(i64, String)> = conn
        .prepare_cached(
            "SELECT DISTINCT m.id, m.message_id FROM chat_message_pending_children p
             JOIN chat_messages m ON m.account_id = p.account_id AND m.chat_jid = p.chat_jid
                AND m.message_id = p.parent_id
             WHERE p.account_id = ?1 AND p.chat_jid = ?2",
        )?
        .query_map(params![account_id, chat_jid], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (row, message_id) in &parents {
        adopt_pending(conn, account_id, chat_jid, *row, message_id)?;
    }
    if !parents.is_empty() {
        requote_chat(conn, account_id, chat_jid)?;
    }
    Ok(())
}

/// Stores a second message with its parent row, and moves its receipts to the parent (the
/// parent's own receipt of a member wins). A parent gaining its HD file is marked changed, so
/// `?changed_since` polls show its HD mark on a chat already open.
#[allow(clippy::too_many_arguments)]
fn attach(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    parent_row: i64,
    parent_id: &str,
    association: i64,
    child_id: &str,
    raw: &[u8],
) -> Result<()> {
    let added = conn
        .prepare_cached(
            "INSERT INTO chat_message_children (message_id, association, child_id, raw)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT DO NOTHING",
        )?
        .execute(params![parent_row, association, child_id, raw])?;
    let hd = [MediaAssociation::HdImage, MediaAssociation::HdVideo]
        .iter()
        .any(|a| a.code() == association);
    if added == 1 && hd {
        conn.prepare_cached("UPDATE chat_messages SET status_ms = ?2 WHERE id = ?1")?
            .execute(params![parent_row, now_ms()])?;
    }
    conn.prepare_cached(
        "UPDATE OR IGNORE chat_message_receipts SET message_id = ?4
         WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3",
    )?
    .execute(params![account_id, chat_jid, child_id, parent_id])?;
    conn.prepare_cached(
        "DELETE FROM chat_message_receipts
         WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3",
    )?
    .execute(params![account_id, chat_jid, child_id])?;
    Ok(())
}

/// Replies and reactions in chat `chat_jid` that name a stored second message name its parent
/// instead: one pass over the chat's rows.
pub(super) fn requote_chat(conn: &Connection, account_id: &str, chat_jid: &str) -> Result<()> {
    conn.prepare_cached(
        "UPDATE chat_messages SET quoted_id = coalesce(
            (SELECT p.message_id FROM chat_message_children ch
             JOIN chat_messages p ON p.id = ch.message_id
             WHERE ch.child_id = chat_messages.quoted_id
               AND p.account_id = ?1 AND p.chat_jid = ?2),
            quoted_id)
         WHERE account_id = ?1 AND chat_jid = ?2
           AND quoted_id IN (SELECT child_id FROM chat_message_children)",
    )?
    .execute(params![account_id, chat_jid])?;
    Ok(())
}

/// The id of the stored message `message_id` is the second message of, if it is one.
pub(super) fn parent_message_id(
    conn: &Connection,
    account_id: &str,
    chat_jid: &str,
    message_id: &str,
) -> Result<Option<String>> {
    conn.prepare_cached(
        "SELECT m.message_id FROM chat_message_children ch
         JOIN chat_messages m ON m.id = ch.message_id
         WHERE ch.child_id = ?3 AND m.account_id = ?1 AND m.chat_jid = ?2",
    )?
    .query_row(params![account_id, chat_jid, message_id], |r| r.get(0))
    .optional()
    .map_err(Into::into)
}

/// Creates the tables of second messages and, that first time, merges the second messages an
/// older archive stored as rows of their own into their parents, in one transaction: the
/// parent takes the second message's protobuf, receipts, reactions and quotes, and the row goes
/// with its search entry. A second message whose parent is not stored waits for it. The tables
/// existing means this ran.
pub(super) fn migrate(conn: &Connection) -> Result<()> {
    let done: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'chat_message_children')",
        [],
        |r| r.get(0),
    )?;
    if done {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(SCHEMA)?;
    // Second messages are photos and videos; reading only those keeps the scan short.
    let mut children = Vec::new();
    {
        let mut select = tx.prepare(
            "SELECT m.id, m.account_id, m.chat_jid, m.message_id, r.raw
             FROM chat_messages m JOIN chat_message_raw r ON r.message_id = m.id
             WHERE m.kind IN ('image', 'video')",
        )?;
        let mut rows = select.query([])?;
        while let Some(row) = rows.next()? {
            let raw = row.get_ref(4)?.as_blob()?;
            let Some(child) = codec::message_decode(raw)
                .ok()
                .and_then(|message| media_child_of(&message))
            else {
                continue;
            };
            children.push((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                child,
                raw.to_vec(),
            ));
        }
    }
    let now = now_ms();
    let mut merged = [0usize; 3];
    let mut waiting = 0;
    // Chats that got second messages, and personal chats that lost a row.
    let mut merged_in: HashSet<(&str, &str)> = HashSet::new();
    let mut personal: HashSet<(&str, &str)> = HashSet::new();
    for (row, account_id, chat_jid, message_id, child, raw) in &children {
        tx.execute("DELETE FROM chat_messages WHERE id = ?1", [row])?;
        if store_child(&tx, account_id, chat_jid, message_id, child, raw, now)? {
            merged[match child.association {
                MediaAssociation::HdImage => 0,
                MediaAssociation::HdVideo => 1,
                MediaAssociation::MotionPhoto => 2,
            }] += 1;
            merged_in.insert((account_id, chat_jid));
        } else {
            waiting += 1;
        }
        if chat_kind(chat_jid) == Some(ChatKind::Personal) {
            personal.insert((account_id, chat_jid));
        }
    }
    for (account_id, chat_jid) in merged_in {
        requote_chat(&tx, account_id, chat_jid)?;
    }
    // A removed row may have been its chat's newest message.
    for (account_id, jid) in personal {
        tx.execute(
            "UPDATE wa_personal_chats SET last_message_ms = coalesce(
                (SELECT MAX(m.timestamp_ms) FROM chat_messages m
                 WHERE m.account_id = ?1 AND m.chat_jid = ?2),
                last_message_ms)
             WHERE account_id = ?1 AND jid = ?2",
            params![account_id, jid],
        )?;
    }
    tx.commit()?;
    if !children.is_empty() {
        let [photos, videos, motion] = merged;
        info!(
            "Archive: stored {} second messages with their photo or video ({photos} HD photos, \
             {videos} HD videos, {motion} motion photos; {waiting} wait for theirs) in {} ms",
            children.len(),
            started.elapsed().as_millis()
        );
    }
    Ok(())
}

/// Drops second messages whose parent did not arrive within 30 days. Longer than receipts
/// wait: an older history page can bring a parent long after its second message.
pub(super) fn prune_pending(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM chat_message_pending_children WHERE received_ms < ?1",
        [now_ms() - 30 * 24 * 3600 * 1000],
    )?;
    Ok(())
}

/// Messages of HD photos and videos, motion photos and albums, for tests.
#[cfg(test)]
pub(crate) mod fixtures {
    use whatsapp_rust::prelude::wa;
    pub(crate) use whatsapp_rust::prelude::wa::message_association::AssociationType;
    use whatsapp_rust::waproto::protobuf::MessageField;

    /// A photo, or with `video` a video, captioned `caption` and stored on WhatsApp's servers
    /// at `path`.
    pub(crate) fn media(video: bool, caption: &str, path: &str) -> wa::Message {
        macro_rules! file {
            ($m:expr, $mime:expr) => {{
                let mut m = $m;
                m.mimetype = Some($mime.to_string());
                m.caption = Some(caption.to_string()).filter(|c| !c.is_empty());
                m.direct_path = Some(path.to_string());
                m.media_key = Some(vec![1; 32]);
                m.file_sha256 = Some(vec![2; 32]);
                m.file_enc_sha256 = Some(vec![3; 32]);
                m
            }};
        }
        let mut message = wa::Message::default();
        if video {
            message.video_message =
                MessageField::some(file!(wa::message::VideoMessage::default(), "video/mp4"));
        } else {
            message.image_message =
                MessageField::some(file!(wa::message::ImageMessage::default(), "image/jpeg"));
        }
        message
    }

    /// The message naming `parent_id` that carries `inner`, as `association` says.
    pub(crate) fn second(
        inner: wa::Message,
        association: AssociationType,
        parent_id: &str,
    ) -> wa::Message {
        let mut key = wa::MessageKey::default();
        key.id = Some(parent_id.to_string());
        let mut link = wa::MessageAssociation::default();
        link.association_type = Some(association);
        link.parent_message_key = MessageField::some(key);
        let mut context = wa::MessageContextInfo::default();
        context.message_association = MessageField::some(link);
        let mut wrapper = wa::message::FutureProofMessage::default();
        wrapper.message = MessageField::some(inner);
        let mut message = wa::Message::default();
        message.message_context_info = MessageField::some(context);
        message.associated_child_message = MessageField::some(wrapper);
        message
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{AssociationType, media, second};
    use super::*;
    use crate::archive::{
        Archive, ChatMessageRow, GroupChatOverview, MemberReceipt, MessageAround, MessageOrigin,
        MessageSearchSort, MessageStatus, ReceiptKind, shown_content, shown_message,
    };
    use whatsapp_rust::prelude::MessageBuilderExt;

    const GROUP: &str = "120363000000000001@g.us";
    const BUDI: &str = "628111@s.whatsapp.net";
    const SELF_PN: &str = "628999@s.whatsapp.net";

    /// The row `message` becomes, as the engine maps it.
    fn row(chat: &str, id: &str, ts: i64, from_me: bool, message: &wa::Message) -> ChatMessageRow {
        let shown = shown_content(shown_message(message)).unwrap();
        ChatMessageRow {
            chat_jid: chat.to_string(),
            message_id: id.to_string(),
            sender_jid: Some(if from_me { SELF_PN } else { BUDI }.to_string()),
            push_name: None,
            from_me,
            timestamp_ms: ts,
            kind: shown.kind,
            body: shown.body,
            file_name: shown.file_name,
            mime_type: shown.mime_type,
            thumbnail: shown.thumbnail,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            raw: Some(codec::message_to_vec(message)),
            origin: MessageOrigin::Live,
            status: from_me.then_some(MessageStatus::Sent),
            receipts: Vec::new(),
            child_of: media_child_of(message),
        }
    }

    fn photo(chat: &str, id: &str, ts: i64) -> ChatMessageRow {
        row(chat, id, ts, false, &media(false, "Beach day", "/sd"))
    }

    fn hd_photo(chat: &str, id: &str, parent: &str, ts: i64) -> ChatMessageRow {
        let hd = second(
            media(false, "Beach day", "/hd"),
            AssociationType::HD_IMAGE_DUAL_UPLOAD,
            parent,
        );
        row(chat, id, ts, false, &hd)
    }

    fn archive() -> Archive {
        let archive = Archive::in_memory().unwrap();
        archive
            .sync_group_chat_overviews(
                "work",
                &[GroupChatOverview {
                    jid: GROUP.to_string(),
                    subject: Some("Family".to_string()),
                    participant_count: Some(3),
                    ..Default::default()
                }],
                1,
            )
            .unwrap();
        archive
    }

    /// `(message id, hd)` of the chat's messages, newest first.
    fn shown(archive: &Archive, chat: &str) -> Vec<(String, bool)> {
        archive
            .list_chat_messages("work", chat, None, None, 50)
            .unwrap()
            .messages
            .into_iter()
            .map(|m| (m.message_id, m.hd))
            .collect()
    }

    fn count(archive: &Archive, table: &str) -> i64 {
        archive
            .conn
            .lock()
            .unwrap()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn search(archive: &Archive, query: &str) -> Vec<String> {
        archive
            .search_chat_messages(query, None, None, None, MessageSearchSort::Recent, 10, 0)
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.message_id)
            .collect()
    }

    /// The direct path of the HD photo the media endpoint gets for `id`.
    fn hd_path(archive: &Archive, chat: &str, id: &str) -> Option<String> {
        let hd = archive.chat_message_media("work", chat, id).unwrap()?.hd?;
        let message = codec::message_decode(&hd.raw).unwrap();
        shown_message(&message)
            .image_message
            .as_option()?
            .direct_path
            .clone()
    }

    #[test]
    fn test_hd_photo_is_one_message_with_its_hd_file() {
        let archive = archive();
        archive
            .insert_chat_messages("work", &[photo(GROUP, "P", 1_000)])
            .unwrap();
        // The HD file arrives two seconds later, as a message of its own.
        assert_eq!(
            archive
                .insert_chat_messages("work", &[hd_photo(GROUP, "C", "P", 3_000)])
                .unwrap(),
            0
        );

        assert_eq!(shown(&archive, GROUP), [("P".to_string(), true)]);
        let chat = &archive.group_chats(Some("work"), None).unwrap()[0];
        assert_eq!(
            (chat.message_count, chat.unread_count, chat.last_message_at),
            (1, 1, Some(1_000))
        );
        assert_eq!(search(&archive, "beach"), ["P"]);
        let media = archive
            .chat_message_media("work", GROUP, "P")
            .unwrap()
            .unwrap();
        assert_eq!(
            media.hd.as_ref().map(|hd| hd.message_id.as_str()),
            Some("C")
        );
        assert_eq!(hd_path(&archive, GROUP, "P").as_deref(), Some("/hd"));
        // The second message's id names the photo.
        assert_eq!(
            archive
                .chat_message_media("work", GROUP, "C")
                .unwrap()
                .map(|m| m.message_id),
            Some("P".to_string())
        );
        let around = archive
            .list_chat_messages_around("work", GROUP, MessageAround::MessageId("C"), 10)
            .unwrap();
        assert_eq!(around.anchor_id, Some(around.messages[0].id));
        // Marking the chat read acknowledges both messages WhatsApp delivered.
        let unread: Vec<_> = archive
            .unread_messages("work", GROUP)
            .unwrap()
            .into_iter()
            .map(|m| m.message_id)
            .collect();
        assert_eq!(unread, ["P", "C"]);
        // The same second message again (a history copy) changes nothing.
        archive
            .insert_chat_messages("work", &[hd_photo(GROUP, "C", "P", 3_000)])
            .unwrap();
        assert_eq!(count(&archive, "chat_message_children"), 1);
    }

    #[test]
    fn test_photo_gaining_its_hd_file_shows_in_changes_polls() {
        let archive = archive();
        archive
            .insert_chat_messages("work", &[photo(GROUP, "P", 1_000)])
            .unwrap();
        // The chat is open: its page is read before the HD file arrives.
        let since = archive
            .list_chat_messages("work", GROUP, None, None, 50)
            .unwrap()
            .now_ms;
        let changes = |since| -> Vec<(String, bool)> {
            archive
                .list_chat_message_changes("work", GROUP, since)
                .unwrap()
                .messages
                .into_iter()
                .map(|m| (m.message_id, m.hd))
                .collect()
        };
        assert!(changes(since).is_empty());

        archive
            .insert_chat_messages("work", &[hd_photo(GROUP, "C", "P", 3_000)])
            .unwrap();
        assert_eq!(changes(since), [("P".to_string(), true)]);
        // The same HD file again is no change.
        let later = archive
            .list_chat_message_changes("work", GROUP, since)
            .unwrap()
            .now_ms
            + 1;
        archive
            .insert_chat_messages("work", &[hd_photo(GROUP, "C", "P", 3_000)])
            .unwrap();
        assert!(changes(later).is_empty());
    }

    #[test]
    fn test_second_message_arriving_first_waits_for_its_parent() {
        let archive = archive();
        // A history page lists the newer message first, in one batch or across two.
        archive
            .insert_chat_messages(
                "work",
                &[
                    hd_photo(GROUP, "C1", "P1", 3_000),
                    photo(GROUP, "P1", 1_000),
                ],
            )
            .unwrap();
        archive
            .insert_chat_messages("work", &[hd_photo(GROUP, "C2", "P2", 6_000)])
            .unwrap();
        assert_eq!(shown(&archive, GROUP), [("P1".to_string(), true)]);
        assert_eq!(count(&archive, "chat_message_pending_children"), 1);

        assert_eq!(
            archive
                .insert_chat_messages("work", &[photo(GROUP, "P2", 5_000)])
                .unwrap(),
            1
        );
        assert_eq!(
            shown(&archive, GROUP),
            [("P2".to_string(), true), ("P1".to_string(), true)]
        );
        assert_eq!(count(&archive, "chat_message_pending_children"), 0);
        assert_eq!(hd_path(&archive, GROUP, "P2").as_deref(), Some("/hd"));
    }

    #[test]
    fn test_hd_video_motion_photo_and_album_items() {
        let archive = archive();
        let video = row(GROUP, "V", 1_000, false, &media(true, "Clip", "/sd-video"));
        let hd_video = row(
            GROUP,
            "VC",
            1_500,
            false,
            &second(
                media(true, "Clip", "/hd-video"),
                AssociationType::HD_VIDEO_DUAL_UPLOAD,
                "V",
            ),
        );
        let still = photo(GROUP, "M", 2_000);
        let motion = row(
            GROUP,
            "MC",
            2_100,
            false,
            &second(
                media(true, "", "/motion"),
                AssociationType::MOTION_PHOTO,
                "M",
            ),
        );
        // Album items name their album the same way, and each is a message of its own.
        let album_item = |id: &str, ts| {
            row(
                GROUP,
                id,
                ts,
                false,
                &second(
                    media(false, "", &format!("/{id}")),
                    AssociationType::MEDIA_ALBUM,
                    "ALBUM",
                ),
            )
        };
        archive
            .insert_chat_messages(
                "work",
                &[
                    video,
                    hd_video,
                    still,
                    motion,
                    album_item("A1", 3_000),
                    album_item("A2", 3_001),
                ],
            )
            .unwrap();

        assert_eq!(
            shown(&archive, GROUP),
            [
                ("A2".to_string(), false),
                ("A1".to_string(), false),
                ("M".to_string(), false),
                ("V".to_string(), true),
            ]
        );
        let video = archive
            .chat_message_media("work", GROUP, "V")
            .unwrap()
            .unwrap();
        assert_eq!(video.hd.map(|hd| hd.message_id), Some("VC".to_string()));
        // The motion video is kept with its photo, which the media endpoint still serves.
        let still = archive
            .chat_message_media("work", GROUP, "M")
            .unwrap()
            .unwrap();
        assert_eq!((still.kind.as_str(), still.hd), ("image", None));
        assert_eq!(count(&archive, "chat_message_children"), 2);
    }

    #[test]
    fn test_receipts_reactions_and_quotes_of_the_second_message_go_to_its_parent() {
        let archive = archive();
        let own = |id: &str, ts, message: &wa::Message| row(BUDI, id, ts, true, message);
        let hd = second(
            media(false, "", "/hd"),
            AssociationType::HD_IMAGE_DUAL_UPLOAD,
            "P",
        );
        let ids = |id: &str| vec![id.to_string()];
        // A receipt can arrive before its message.
        archive
            .apply_member_receipts("work", BUDI, BUDI, &ids("C"), ReceiptKind::Delivered, 2_000)
            .unwrap();
        archive
            .insert_chat_messages("work", &[own("P", 1_000, &media(false, "", "/sd"))])
            .unwrap();
        let mut reply = row(
            BUDI,
            "R",
            4_000,
            false,
            &wa::Message::text("nice".to_string()),
        );
        reply.quoted_id = Some("C".to_string());
        archive.insert_chat_messages("work", &[reply]).unwrap();
        // A history copy of the second message carries a receipt of its own.
        let mut second_copy = own("C", 1_500, &hd);
        second_copy.receipts = vec![MemberReceipt {
            member_jid: BUDI.to_string(),
            delivered_ms: None,
            read_ms: None,
            played_ms: Some(3_500),
        }];
        archive
            .insert_chat_messages("work", &[second_copy])
            .unwrap();
        archive
            .apply_member_receipts("work", BUDI, BUDI, &ids("C"), ReceiptKind::Read, 3_000)
            .unwrap();
        let mut reaction = row(BUDI, "X", 5_000, false, &wa::Message::text("x".to_string()));
        reaction.kind = "reaction";
        reaction.quoted_id = Some("C".to_string());
        archive.insert_chat_messages("work", &[reaction]).unwrap();

        let receipts = archive
            .message_receipts("work", BUDI, "P")
            .unwrap()
            .unwrap();
        assert_eq!(receipts.members.len(), 1);
        assert_eq!(
            (
                receipts.members[0].delivered_ms,
                receipts.members[0].read_ms,
                receipts.members[0].played_ms
            ),
            (Some(2_000), Some(3_000), Some(3_500))
        );
        assert_eq!(count(&archive, "chat_message_receipts"), 1);
        let page = archive
            .list_chat_messages("work", BUDI, None, None, 50)
            .unwrap();
        let quoted: Vec<_> = page
            .messages
            .iter()
            .map(|m| (m.message_id.as_str(), m.quoted_id.as_deref()))
            .collect();
        assert_eq!(quoted, [("X", Some("P")), ("R", Some("P")), ("P", None)]);
        assert_eq!(page.messages[2].status, Some(MessageStatus::Played));
    }

    /// An archive as an older version left it: every message a row of its own.
    fn archive_before_migration(rows: &[ChatMessageRow]) -> Archive {
        let archive = archive();
        {
            let conn = archive.conn.lock().unwrap();
            conn.execute_batch(
                "DROP TABLE chat_message_children; DROP TABLE chat_message_pending_children;",
            )
            .unwrap();
            let mut insert = conn
                .prepare(
                    "INSERT INTO chat_messages
                        (account_id, chat_jid, message_id, sender_jid, from_me, timestamp_ms,
                         kind, body, quoted_id, origin, status)
                     VALUES ('work', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'history', ?9)",
                )
                .unwrap();
            for r in rows {
                insert
                    .execute(params![
                        r.chat_jid,
                        r.message_id,
                        r.sender_jid,
                        r.from_me,
                        r.timestamp_ms,
                        r.kind,
                        r.body,
                        r.quoted_id,
                        r.status.map(MessageStatus::code),
                    ])
                    .unwrap();
                if let Some(raw) = &r.raw {
                    conn.execute(
                        "INSERT INTO chat_message_raw (message_id, raw) VALUES (?1, ?2)",
                        params![conn.last_insert_rowid(), raw],
                    )
                    .unwrap();
                }
            }
            conn.execute(
                "INSERT INTO wa_personal_chats (account_id, jid, last_message_ms, updated_at)
                 VALUES ('work', ?1, 9000, 1)",
                [BUDI],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO chat_message_receipts
                    (account_id, chat_jid, message_id, member_jid, read_ms)
                 VALUES ('work', ?1, 'BC', ?1, 9500)",
                [BUDI],
            )
            .unwrap();
        }
        archive
    }

    #[test]
    fn test_migration_merges_stored_second_messages_once() {
        let mut quote = row(
            GROUP,
            "Q",
            4_000,
            false,
            &wa::Message::text("wow".to_string()),
        );
        quote.quoted_id = Some("C".to_string());
        let own_hd = second(
            media(false, "", "/hd"),
            AssociationType::HD_IMAGE_DUAL_UPLOAD,
            "BP",
        );
        let archive = archive_before_migration(&[
            photo(GROUP, "P", 1_000),
            hd_photo(GROUP, "C", "P", 3_000),
            quote,
            // Its parent is not stored.
            hd_photo(GROUP, "LONE", "GONE", 5_000),
            row(BUDI, "BP", 8_000, true, &media(false, "", "/sd")),
            row(BUDI, "BC", 9_000, true, &own_hd),
        ]);
        assert_eq!(count(&archive, "chat_messages"), 6);
        assert_eq!(search(&archive, "beach").len(), 3);

        let migrate_again = || migrate(&archive.conn.lock().unwrap()).unwrap();
        migrate_again();

        assert_eq!(
            shown(&archive, GROUP),
            [("Q".to_string(), false), ("P".to_string(), true)]
        );
        assert_eq!(search(&archive, "beach"), ["P"]);
        assert_eq!(
            archive
                .chat_read_state("work", GROUP)
                .unwrap()
                .unwrap()
                .unread_count,
            2
        );
        let page = archive
            .list_chat_messages("work", GROUP, None, None, 50)
            .unwrap();
        assert_eq!(page.messages[0].quoted_id.as_deref(), Some("P"));
        assert_eq!(count(&archive, "chat_message_raw"), 3);
        assert_eq!(count(&archive, "chat_message_pending_children"), 1);
        // The personal chat's newest message is the photo now; its receipts moved to it.
        let budi = &archive.personal_chats(Some("work"), None).unwrap()[0];
        assert_eq!((budi.message_count, budi.last_message_at), (1, Some(8_000)));
        assert_eq!(
            archive
                .message_receipts("work", BUDI, "BP")
                .unwrap()
                .unwrap()
                .members[0]
                .read_ms,
            Some(9_500)
        );

        // Once is enough: a second run changes nothing.
        migrate_again();
        assert_eq!(count(&archive, "chat_messages"), 3);
        assert_eq!(count(&archive, "chat_message_children"), 2);

        // The waiting second message joins its parent when that arrives.
        archive
            .insert_chat_messages("work", &[photo(GROUP, "GONE", 4_500)])
            .unwrap();
        assert_eq!(count(&archive, "chat_message_pending_children"), 0);
        assert_eq!(hd_path(&archive, GROUP, "GONE").as_deref(), Some("/hd"));
    }
}
