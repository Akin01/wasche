//! WhatsApp group chats (`…@g.us`) per managed account: overviews, metadata, participants, and
//! the locally stored chat history shared with personal chats. Everything is keyed by
//! `account_id`, because membership and history belong to one linked number.

use anyhow::Result;
use base64::Engine as _;
use rusqlite::{OptionalExtension, ToSql, Transaction, params};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use whatsapp_rust::prelude::MessageExt;
use whatsapp_rust::prelude::wa;
use whatsapp_rust::waproto::codec;

use super::media_children::{self, ChildOf, HD_FILES_SQL, HD_FLAG_SQL};
use super::read_state::{
    self, HistoryReadState, MemberReceipt, MessageStatus, RECEIPT_COUNT_COLUMNS, ReceiptCounts,
    group_member_total, now_ms,
};
use super::{Archive, ArchiveError};

/// Why a number may not send to a group chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupSendBlock {
    /// The number left the group chat (it is no longer listed as participating).
    Left,
    /// The group chat is unknown for this number.
    NotParticipant,
    /// Only admins may send, and the number is a plain member.
    AnnouncementOnly,
}

impl GroupSendBlock {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::NotParticipant => "not_participant",
            Self::AnnouncementOnly => "announcement_only",
        }
    }
}

/// How a chat message reached the archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageOrigin {
    Live,
    History,
    Sent,
}

impl MessageOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::History => "history",
            Self::Sent => "sent",
        }
    }
}

/// The two kinds of chat stored in the archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatKind {
    /// A group chat (`…@g.us`).
    Group,
    /// A 1:1 chat with a person (`…@s.whatsapp.net`, or `…@lid` until resolved).
    Personal,
}

impl ChatKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "group" => Some(Self::Group),
            "personal" => Some(Self::Personal),
            _ => None,
        }
    }
}

/// The kind of chat a JID names, or `None` for JIDs that are not chats: status updates,
/// broadcast lists, newsletters, device JIDs (`user:device@…`) and anything else.
pub fn chat_kind(jid: &str) -> Option<ChatKind> {
    let (user, server) = jid.split_once('@')?;
    if user.is_empty() || user.contains(':') {
        return None;
    }
    match server {
        "g.us" => Some(ChatKind::Group),
        "s.whatsapp.net" | "lid" if user.bytes().all(|b| b.is_ascii_digit()) => {
            Some(ChatKind::Personal)
        }
        _ => None,
    }
}

/// One entry of the "groups this number participates in" list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupChatOverview {
    pub jid: String,
    pub subject: Option<String>,
    pub participant_count: Option<i64>,
    /// Community parent group.
    pub is_parent: bool,
    /// Parent community of a sub-group.
    pub parent_jid: Option<String>,
    /// `regular` | `announcement` | `general` for community sub-groups.
    pub subgroup_kind: Option<&'static str>,
}

/// Full group metadata as fetched from WhatsApp.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupChatMetadata {
    pub overview: GroupChatOverview,
    pub description: Option<String>,
    pub description_owner: Option<String>,
    pub description_time: Option<i64>,
    pub creator: Option<String>,
    pub creation_time: Option<i64>,
    pub is_announcement: bool,
    pub is_locked: bool,
    pub ephemeral_secs: Option<i64>,
    /// `member` | `admin` | `superadmin`; `None` when the number is not among the participants.
    pub self_role: Option<&'static str>,
}

/// A participant to store: canonical PN JID when resolvable, else the LID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupChatParticipantRow {
    pub jid: String,
    pub phone_number: Option<String>,
    /// `member` | `admin` | `superadmin`.
    pub role: &'static str,
}

/// What a history-sync conversation tells about its group chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupChatHistoryInfo {
    pub jid: String,
    pub subject: Option<String>,
    pub description: Option<String>,
    pub is_parent: bool,
    pub parent_jid: Option<String>,
    pub creator: Option<String>,
    pub creation_time: Option<i64>,
    pub participants: Vec<GroupChatParticipantRow>,
    pub self_role: Option<&'static str>,
}

/// A chat message to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessageRow {
    pub chat_jid: String,
    pub message_id: String,
    pub sender_jid: Option<String>,
    pub push_name: Option<String>,
    pub from_me: bool,
    pub timestamp_ms: i64,
    /// `text` | `image` | `video` | `audio` | `document` | `sticker` | `reaction` | `system` | `other`.
    pub kind: &'static str,
    pub body: Option<String>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub thumbnail: Option<Vec<u8>>,
    pub quoted_id: Option<String>,
    pub quoted_sender: Option<String>,
    pub quoted_body: Option<String>,
    /// The encoded `wa::Message`, so new kinds can be rendered later without a re-sync.
    pub raw: Option<Vec<u8>>,
    pub origin: MessageOrigin,
    /// Where an own message got to; `None` for incoming messages and when unknown. A message
    /// already stored takes it when it is further along.
    pub status: Option<MessageStatus>,
    /// Receipts of an own message (history syncs carry them).
    pub receipts: Vec<MemberReceipt>,
    /// Set on the second message of an HD photo or video (or a motion photo's video): it is
    /// stored with the message it names instead of as a row.
    pub child_of: Option<ChildOf>,
}

/// A group chat as listed in the tree.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct GroupChat {
    pub account_id: String,
    pub jid: String,
    pub subject: Option<String>,
    pub participant_count: Option<i64>,
    pub is_parent: bool,
    pub parent_jid: Option<String>,
    pub subgroup_kind: Option<String>,
    pub self_role: Option<String>,
    pub is_announcement: bool,
    pub avatar_url: Option<String>,
    pub left_at: Option<i64>,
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

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct GroupChatParticipant {
    pub jid: String,
    pub phone_number: Option<String>,
    pub role: String,
    pub display_name: Option<String>,
    pub is_self: bool,
}

/// A group chat with its metadata and members. `connected`, `send_block_reason` and
/// `fetch_error` describe the live state and are set by the caller.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct GroupChatDetail {
    #[serde(flatten)]
    pub chat: GroupChat,
    pub description: Option<String>,
    pub description_owner: Option<String>,
    pub description_owner_name: Option<String>,
    pub description_time: Option<i64>,
    pub creator: Option<String>,
    pub creator_name: Option<String>,
    pub creator_phone: Option<String>,
    pub creation_time: Option<i64>,
    pub is_locked: bool,
    pub ephemeral_secs: Option<i64>,
    pub parent_subject: Option<String>,
    pub metadata_fetched_at: Option<i64>,
    pub participants: Vec<GroupChatParticipant>,
    pub connected: bool,
    pub send_block_reason: Option<&'static str>,
    pub fetch_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatMessage {
    pub id: i64,
    pub message_id: String,
    pub sender_jid: Option<String>,
    pub sender_phone: Option<String>,
    pub sender_name: Option<String>,
    pub push_name: Option<String>,
    pub from_me: bool,
    pub timestamp_ms: i64,
    pub kind: String,
    pub body: Option<String>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    /// `data:image/jpeg;base64,…`
    pub thumbnail: Option<String>,
    pub quoted_id: Option<String>,
    pub quoted_sender: Option<String>,
    pub quoted_sender_name: Option<String>,
    pub quoted_body: Option<String>,
    pub origin: String,
    /// The link preview WhatsApp attached to a text message.
    pub link: Option<LinkPreview>,
    /// Where an own message got to; `None` for incoming messages and when unknown.
    pub status: Option<MessageStatus>,
    /// How many members got, read and played an own message of a group chat.
    pub receipts: Option<ReceiptCounts>,
    /// A photo or video sent in HD: its `media` is the HD file.
    pub hd: bool,
}

/// A text message's link preview, read from its stored protobuf.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct LinkPreview {
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// `data:image/jpeg;base64,…` when the preview image is embedded in the message.
    pub thumbnail: Option<String>,
    /// The preview image is on WhatsApp's CDN instead: fetch it from the message's
    /// `/preview` endpoint.
    pub remote_thumbnail: bool,
}

/// What the media endpoints need to fetch a stored message's attachment or preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredMedia {
    /// The stored message's WhatsApp id.
    pub message_id: String,
    pub kind: String,
    pub mime_type: Option<String>,
    pub thumbnail: Option<Vec<u8>>,
    pub raw: Option<Vec<u8>>,
    pub sender_jid: Option<String>,
    pub from_me: bool,
    /// The better-quality files of a photo or video sent in HD or original quality, best first.
    pub hd: Vec<HdMedia>,
}

/// The second message carrying the HD file of a stored photo or video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HdMedia {
    /// Its WhatsApp message id, which a re-upload request names.
    pub message_id: String,
    /// Its encoded `wa::Message`.
    pub raw: Vec<u8>,
}

fn jpeg_data_url(bytes: &[u8]) -> String {
    format!(
        "data:image/jpeg;base64,{}",
        base64::prelude::BASE64_STANDARD.encode(bytes)
    )
}

/// The link preview of an encoded text message, when it carries one with something to show.
fn link_preview(raw: &[u8]) -> Option<LinkPreview> {
    let message = codec::message_decode(raw).ok()?;
    let ext = shown_message(&message).extended_text_message.as_option()?;
    let non_empty = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
    let url = non_empty(&ext.matched_text)?;
    let preview = LinkPreview {
        url,
        title: non_empty(&ext.title),
        description: non_empty(&ext.description),
        thumbnail: ext
            .jpeg_thumbnail
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(jpeg_data_url),
        remote_thumbnail: ext
            .thumbnail_direct_path
            .as_deref()
            .is_some_and(|p| !p.is_empty()),
    };
    let has_card = preview.title.is_some()
        || preview.description.is_some()
        || preview.thumbnail.is_some()
        || preview.remote_thumbnail;
    has_card.then_some(preview)
}

/// The message a chat row shows: inside the wrappers `get_base_message` peels (device-sent,
/// ephemeral, view-once…) and the ones it leaves on: album items, animated stickers,
/// bot-forwarded text and wrapped polls.
pub fn shown_message(message: &wa::Message) -> &wa::Message {
    let mut current = message.get_base_message();
    while let Some(inner) = [
        &current.associated_child_message,
        &current.lottie_sticker_message,
        &current.bot_invoke_message,
        &current.poll_creation_message_v4,
    ]
    .into_iter()
    .find_map(|wrapper| wrapper.as_option().and_then(|w| w.message.as_option()))
    {
        current = inner.get_base_message();
    }
    current
}

/// What a chat row shows for a message: its kind, its text (or, for kinds the dashboard does not
/// render, a line naming what it is), file name, MIME type and embedded JPEG thumbnail.
#[derive(Debug, PartialEq, Eq)]
pub struct ShownContent {
    pub kind: &'static str,
    pub body: Option<String>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub thumbnail: Option<Vec<u8>>,
}

/// Classifies a message unwrapped by [`shown_message`]. `None` for messages a chat does not
/// show: protocol messages, bare sender-key envelopes, album headers (each album item arrives as
/// a message of its own), poll votes (encrypted for the poll's creator) and history notices.
pub fn shown_content(base: &wa::Message) -> Option<ShownContent> {
    if base.protocol_message.is_set()
        || base.album_message.is_set()
        || base.poll_update_message.is_set()
        || base.message_history_notice.is_set()
    {
        return None;
    }
    let clean = |s: Option<&str>| {
        s.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let content = |kind, body: Option<String>| ShownContent {
        kind,
        body,
        file_name: None,
        mime_type: None,
        thumbnail: None,
    };
    let text = clean(base.text_content().or_else(|| base.get_caption()));
    let media = |kind, mime: &Option<String>, thumbnail: &Option<Vec<u8>>| ShownContent {
        mime_type: clean(mime.as_deref()),
        thumbnail: thumbnail.clone().filter(|t| !t.is_empty()),
        ..content(kind, text.clone())
    };
    if let Some(m) = base.image_message.as_option() {
        return Some(media("image", &m.mimetype, &m.jpeg_thumbnail));
    }
    if let Some(m) = base.video_message.as_option() {
        return Some(media("video", &m.mimetype, &m.jpeg_thumbnail));
    }
    if let Some(m) = base.document_message.as_option() {
        return Some(ShownContent {
            file_name: clean(m.file_name.as_deref()).or_else(|| clean(m.title.as_deref())),
            ..media("document", &m.mimetype, &m.jpeg_thumbnail)
        });
    }
    if let Some(m) = base.audio_message.as_option() {
        return Some(media("audio", &m.mimetype, &None));
    }
    if let Some(m) = base.sticker_message.as_option() {
        return Some(media("sticker", &m.mimetype, &None));
    }
    if let Some(r) = base.reaction_message.as_option() {
        return Some(content("reaction", clean(r.text.as_deref())));
    }
    if text.is_some() {
        return Some(content("text", text));
    }
    if let Some(label) = unrendered_label(base) {
        return Some(content("other", Some(label)));
    }
    if is_bare_envelope(base) {
        return None;
    }
    Some(content("other", None))
}

/// A line naming a message the dashboard does not render (polls, contact cards, locations…),
/// with the name, question or options it carries.
fn unrendered_label(base: &wa::Message) -> Option<String> {
    let named = |what: &str, name: Option<&str>| match name.map(str::trim).filter(|n| !n.is_empty())
    {
        Some(name) => format!("{what}: {name}"),
        None => what.to_string(),
    };
    let poll = [
        &base.poll_creation_message,
        &base.poll_creation_message_v2,
        &base.poll_creation_message_v3,
        &base.poll_creation_message_v5,
        &base.poll_creation_message_v6,
    ]
    .into_iter()
    .find_map(|p| p.as_option());
    if let Some(p) = poll {
        let mut label = named("Poll", p.name.as_deref());
        for option in &p.options {
            if let Some(name) = option
                .option_name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
            {
                label.push_str("\n○ ");
                label.push_str(name);
            }
        }
        return Some(label);
    }
    if let Some(c) = base.contact_message.as_option() {
        return Some(named("Contact", c.display_name.as_deref()));
    }
    if let Some(c) = base.contacts_array_message.as_option() {
        let count = format!("{} contacts", c.contacts.len());
        return Some(named(
            "Contacts",
            c.display_name.as_deref().or(Some(&count)),
        ));
    }
    if let Some(l) = base.location_message.as_option() {
        return Some(named(
            "Location",
            l.name.as_deref().or(l.address.as_deref()),
        ));
    }
    if base.live_location_message.is_set() {
        return Some("Live location".to_string());
    }
    if let Some(e) = base.event_message.as_option() {
        return Some(named("Event", e.name.as_deref()));
    }
    if let Some(s) = base.sticker_pack_message.as_option() {
        return Some(named("Sticker pack", s.name.as_deref()));
    }
    if let Some(g) = base.group_invite_message.as_option() {
        return Some(named("Group invite", g.group_name.as_deref()));
    }
    None
}

/// A message carrying nothing but sender-key distribution / context metadata.
fn is_bare_envelope(message: &wa::Message) -> bool {
    let mut rest = message.clone();
    rest.sender_key_distribution_message = Default::default();
    rest.message_context_info = Default::default();
    codec::message_encoded_len(&rest) == 0
}

/// Brings the message tables of an archive to the current layout, in one transaction:
/// moves the protobuf column `raw` of older archives into `chat_message_raw`, drops the page
/// index that lacked `id`, and creates the full-text index (built from the stored messages)
/// with the triggers keeping it current. Steps already done are skipped.
pub(super) fn migrate_chat_messages(conn: &rusqlite::Connection) -> Result<()> {
    let has_raw_column: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('chat_messages') WHERE name = 'raw')",
        [],
        |r| r.get(0),
    )?;
    let has_fts: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'chat_messages_fts')",
        [],
        |r| r.get(0),
    )?;
    let tx = conn.unchecked_transaction()?;
    if has_raw_column {
        tx.execute_batch(
            "INSERT OR IGNORE INTO chat_message_raw (message_id, raw)
                SELECT id, raw FROM chat_messages WHERE raw IS NOT NULL;
             ALTER TABLE chat_messages DROP COLUMN raw;",
        )?;
    }
    tx.execute_batch("DROP INDEX IF EXISTS idx_chat_messages_chat_ts;")?;
    if !has_fts {
        tx.execute_batch(super::message_search::FTS_SCHEMA)?;
        tx.execute_batch("INSERT INTO chat_messages_fts (chat_messages_fts) VALUES ('rebuild');")?;
    }
    tx.commit()?;
    Ok(())
}

/// Reclassifies stored rows of kind `other` that [`shown_content`] now recognises: album items
/// and animated stickers become photos, videos and stickers, polls and contact cards get their
/// label, and rows a chat does not show (album headers, poll votes) are removed. Rows it still
/// cannot name are left as they are.
pub(super) fn reclassify_other_chat_messages(conn: &rusqlite::Connection) -> Result<()> {
    let rows: Vec<(i64, Vec<u8>)> = conn
        .prepare(
            "SELECT m.id, r.raw FROM chat_messages m
             JOIN chat_message_raw r ON r.message_id = m.id
             WHERE m.kind = 'other' AND m.body IS NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    for (id, raw) in rows {
        let Ok(message) = codec::message_decode(&raw) else {
            continue;
        };
        match shown_content(shown_message(&message)) {
            None => {
                tx.execute("DELETE FROM chat_messages WHERE id = ?1", [id])?;
            }
            Some(c) if c.kind == "other" && c.body.is_none() => {}
            Some(c) => {
                tx.execute(
                    "UPDATE chat_messages
                     SET kind = ?2, body = ?3, file_name = ?4, mime_type = ?5, thumbnail = ?6
                     WHERE id = ?1",
                    params![id, c.kind, c.body, c.file_name, c.mime_type, c.thumbnail],
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

/// Newest-first page of chat messages.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatMessagePage {
    pub messages: Vec<ChatMessage>,
    /// Same as `has_more_before`, kept for existing clients.
    pub has_more: bool,
    /// Messages older than the oldest returned one are stored locally.
    pub has_more_before: bool,
    /// Messages newer than the newest returned one are stored locally.
    pub has_more_after: bool,
    /// Row id of the message an `around` page is anchored on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_id: Option<i64>,
    /// The last on-demand history request of this chat; `None` when none was sent.
    pub history_sync: Option<ChatHistorySync>,
    /// The server clock when the page was read: the `changed_since` of the next poll.
    pub now_ms: i64,
}

/// Stored messages of a chat whose status, receipts or HD file changed since a poll, in row
/// order.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatMessageChanges {
    pub messages: Vec<ChatMessage>,
    /// The server clock when they were read: the `changed_since` of the next poll.
    pub now_ms: i64,
}

/// Most changed messages one `changed_since` poll returns.
const CHANGES_LIMIT: i64 = 500;

/// What a page around one message is anchored on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAround<'a> {
    /// A stored message, by its WhatsApp message id.
    MessageId(&'a str),
    /// The newest message at or before this unix-ms time, else the oldest one after it.
    Time(i64),
}

/// The last on-demand history request of a chat and the phone's answer to it.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatHistorySync {
    pub requested_at_ms: i64,
    /// When the phone answered the request; `None` while it has not.
    pub answered_at_ms: Option<i64>,
    /// New messages the answer stored.
    pub received: i64,
    /// What the phone said is left: `more_available` (ask again for older ones), `complete`
    /// or `no_access` (older messages exist but the phone does not share them).
    pub status: Option<String>,
}

/// The oldest stored message of a chat: the anchor of an on-demand history request.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct MessageAnchor {
    pub message_id: String,
    pub from_me: bool,
    pub timestamp_ms: i64,
}

/// `expr` trimmed, or NULL when it is blank or only a phone number (address-book entries saved
/// without a name), so the UI shows the masked number instead of the number in clear.
pub(super) fn shown_name_sql(expr: &str) -> String {
    format!("CASE WHEN TRIM({expr}, '+0123456789 -().') = '' THEN NULL ELSE TRIM({expr}) END")
}

/// Display name of a joined `contacts` row, with the precedence the contacts list uses.
pub(super) fn contact_name(alias: &str) -> String {
    format!(
        "COALESCE({}, {}, {})",
        shown_name_sql(&format!("{alias}.full_name")),
        shown_name_sql(&format!("{alias}.first_name")),
        shown_name_sql(&format!("{alias}.push_name"))
    )
}

const GROUP_CHAT_COLUMNS: &str = concat!(
    "g.account_id, g.jid, g.subject, g.participant_count, g.is_parent,
    g.parent_jid, g.subgroup_kind, g.self_role, g.is_announcement, g.avatar_url, g.left_at,
    g.updated_at,
    (SELECT MAX(m.timestamp_ms) FROM chat_messages m
        WHERE m.account_id = g.account_id AND m.chat_jid = g.jid),
    (SELECT COUNT(*) FROM chat_messages m
        WHERE m.account_id = g.account_id AND m.chat_jid = g.jid),
    g.read_upto_ms, g.marked_unread,
    (SELECT COUNT(*) FROM chat_messages m
        WHERE m.account_id = g.account_id AND m.chat_jid = g.jid
          AND m.timestamp_ms > COALESCE(g.read_upto_ms, -1) AND ",
    unread_message_filter!(),
    ")"
);

/// Number of columns `GROUP_CHAT_COLUMNS` selects.
const GROUP_CHAT_COLUMN_COUNT: usize = 17;

fn map_group_chat(row: &rusqlite::Row) -> rusqlite::Result<GroupChat> {
    Ok(GroupChat {
        account_id: row.get(0)?,
        jid: row.get(1)?,
        subject: row.get(2)?,
        participant_count: row.get(3)?,
        is_parent: row.get(4)?,
        parent_jid: row.get(5)?,
        subgroup_kind: row.get(6)?,
        self_role: row.get(7)?,
        is_announcement: row.get(8)?,
        avatar_url: row.get(9)?,
        left_at: row.get(10)?,
        updated_at: row.get(11)?,
        last_message_at: row.get(12)?,
        message_count: row.get(13)?,
        read_upto_ms: row.get(14)?,
        marked_unread: row.get(15)?,
        unread_count: row.get(16)?,
    })
}

/// `+<digits>` for a phone-number JID (`<digits>@s.whatsapp.net`).
pub(crate) fn phone_from_jid(jid: &str) -> Option<String> {
    let digits = jid.strip_suffix("@s.whatsapp.net")?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| format!("+{digits}"))
}

fn replace_participants(
    tx: &Transaction,
    account_id: &str,
    group_jid: &str,
    participants: &[GroupChatParticipantRow],
) -> Result<()> {
    tx.execute(
        "DELETE FROM wa_group_participants WHERE account_id = ?1 AND group_jid = ?2",
        params![account_id, group_jid],
    )?;
    let mut insert = tx.prepare_cached(
        "INSERT OR REPLACE INTO wa_group_participants
            (account_id, group_jid, participant_jid, phone_number, role)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for p in participants {
        insert.execute(params![
            account_id,
            group_jid,
            p.jid,
            p.phone_number,
            p.role
        ])?;
    }
    Ok(())
}

/// The table holding the list row (and on-demand history state) of a chat.
pub(super) fn chat_table(jid: &str) -> &'static str {
    match chat_kind(jid) {
        Some(ChatKind::Group) => "wa_group_chats",
        _ => "wa_personal_chats",
    }
}

fn history_sync_state(
    conn: &rusqlite::Connection,
    account_id: &str,
    jid: &str,
) -> Result<Option<ChatHistorySync>> {
    let state = conn
        .prepare_cached(&format!(
            "SELECT history_requested_at, history_answered_at, history_received, history_status
             FROM {}
             WHERE account_id = ?1 AND jid = ?2 AND history_requested_at IS NOT NULL",
            chat_table(jid)
        ))?
        .query_row(params![account_id, jid], |r| {
            Ok(ChatHistorySync {
                requested_at_ms: r.get(0)?,
                answered_at_ms: r.get(1)?,
                received: r.get(2)?,
                status: r.get(3)?,
            })
        })
        .optional()?;
    Ok(state)
}

// Conditions on `m` for [`ChatRows::fetch`], with their bound values as `?3` and `?4`.
const OLDER_THAN: &str = "AND m.timestamp_ms < ?3";
const AT_OR_OLDER_THAN: &str = "AND m.timestamp_ms <= ?3";
const NEWER_THAN: &str = "AND m.timestamp_ms > ?3";
const BETWEEN: &str = "AND m.timestamp_ms > ?3 AND m.timestamp_ms < ?4";
const SAME_TIME_OLDER: &str = "AND m.timestamp_ms = ?3 AND m.id < ?4";
const SAME_TIME_NEWER: &str = "AND m.timestamp_ms = ?3 AND m.id > ?4";

/// The row `m` of chat `?1`/`?2` that is message `?3`, or that message `?3` is the second
/// message of.
const MESSAGE_OR_PARENT: &str = "m.account_id = ?1 AND m.chat_jid = ?2 AND m.id IN (
    SELECT id FROM chat_messages WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3
    UNION ALL SELECT message_id FROM chat_message_children WHERE child_id = ?3)";

/// The stored messages of one chat. Every read walks `idx_chat_messages_page`, in either
/// direction, so none needs a sort step.
struct ChatRows<'a> {
    conn: &'a rusqlite::Connection,
    account_id: &'a str,
    chat_jid: &'a str,
    group: bool,
    /// Members of a group chat other than this number, when known.
    total: Option<i64>,
    /// The server clock when the read started, the `now_ms` it answers with.
    now_ms: i64,
}

/// The query of the messages of chat `?1`/`?2` matching `filter`, ordered by `order`, with
/// the limit bound as `?{limit_index}`; [`map_chat_message`] reads its rows.
fn message_sql(filter: &str, order: &str, limit_index: usize) -> String {
    format!(
        "SELECT m.id, m.message_id, m.sender_jid, m.push_name, m.from_me, m.timestamp_ms,
            m.kind, m.body, m.file_name, m.mime_type, m.thumbnail, m.quoted_id,
            m.quoted_sender, m.quoted_body, m.origin, {sender_name}, {quoted_name}, r.raw,
            m.status, {RECEIPT_COUNT_COLUMNS},
            CASE WHEN m.kind IN ('image', 'video') THEN {HD_FLAG_SQL} ELSE 0 END
         FROM chat_messages m
         LEFT JOIN contacts c ON c.id = m.sender_jid
         LEFT JOIN contacts q ON q.id = m.quoted_sender
         LEFT JOIN chat_message_raw r ON m.kind = 'text' AND r.message_id = m.id
         WHERE m.account_id = ?1 AND m.chat_jid = ?2 {filter}
         ORDER BY {order}
         LIMIT ?{limit_index}",
        sender_name = contact_name("c"),
        quoted_name = contact_name("q"),
    )
}

/// The query of [`ChatRows::fetch`] for `filter` with `arg_count` bound values.
fn fetch_sql(filter: &str, oldest_first: bool, arg_count: usize) -> String {
    let order = if oldest_first { "ASC" } else { "DESC" };
    message_sql(
        filter,
        &format!("m.timestamp_ms {order}, m.id {order}"),
        arg_count + 3,
    )
}

impl<'a> ChatRows<'a> {
    fn new(conn: &'a rusqlite::Connection, account_id: &'a str, chat_jid: &'a str) -> Result<Self> {
        let group = chat_kind(chat_jid) == Some(ChatKind::Group);
        Ok(Self {
            conn,
            account_id,
            chat_jid,
            group,
            total: if group {
                group_member_total(conn, account_id, chat_jid)?
            } else {
                None
            },
            now_ms: now_ms(),
        })
    }

    fn map(&self, r: &rusqlite::Row) -> rusqlite::Result<ChatMessage> {
        map_chat_message(r, self.group, self.total)
    }
}

impl ChatRows<'_> {
    /// Up to `limit` (-1: all) messages matching `filter` (one of the conditions above, or
    /// empty) with `args` bound to it, newest first or, with `oldest_first`, oldest first.
    fn fetch(
        &self,
        filter: &str,
        args: &[i64],
        oldest_first: bool,
        limit: i64,
    ) -> Result<Vec<ChatMessage>> {
        let sql = fetch_sql(filter, oldest_first, args.len());
        let mut values: Vec<&dyn ToSql> = Vec::with_capacity(args.len() + 3);
        values.push(&self.account_id);
        values.push(&self.chat_jid);
        values.extend(args.iter().map(|a| a as &dyn ToSql));
        values.push(&limit);
        let rows = self
            .conn
            .prepare_cached(&sql)?
            .query_map(values.as_slice(), |r| self.map(r))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Adds the messages sharing a timestamp with either end of `messages` (newest first)
    /// that it lacks, so a page never splits them.
    fn complete_timestamp_groups(&self, messages: &mut Vec<ChatMessage>) -> Result<()> {
        let (Some(newest), Some(oldest)) = (messages.first(), messages.last()) else {
            return Ok(());
        };
        let newer = self.fetch(
            SAME_TIME_NEWER,
            &[newest.timestamp_ms, newest.id],
            false,
            -1,
        )?;
        let older = self.fetch(
            SAME_TIME_OLDER,
            &[oldest.timestamp_ms, oldest.id],
            false,
            -1,
        )?;
        messages.extend(older);
        if !newer.is_empty() {
            messages.splice(0..0, newer);
        }
        Ok(())
    }

    /// Whether the chat has a message whose timestamp compares to `ts` by `op` (`<`, `>`…).
    fn any(&self, op: &str, ts: i64) -> Result<bool> {
        let exists = self
            .conn
            .prepare_cached(&format!(
                "SELECT EXISTS (SELECT 1 FROM chat_messages
                 WHERE account_id = ?1 AND chat_jid = ?2 AND timestamp_ms {op} ?3)"
            ))?
            .query_row(params![self.account_id, self.chat_jid, ts], |r| r.get(0))?;
        Ok(exists)
    }

    /// The page of `messages` (newest first). An empty page tells what lies beyond the
    /// `after`/`before` bounds it was asked for.
    fn page(
        &self,
        messages: Vec<ChatMessage>,
        after: Option<i64>,
        before: Option<i64>,
        anchor_id: Option<i64>,
    ) -> Result<ChatMessagePage> {
        let (has_more_before, has_more_after) = match (messages.last(), messages.first()) {
            (Some(oldest), Some(newest)) => (
                self.any("<", oldest.timestamp_ms)?,
                self.any(">", newest.timestamp_ms)?,
            ),
            _ => (
                after
                    .map(|a| self.any("<=", a))
                    .transpose()?
                    .unwrap_or(false),
                before
                    .map(|b| self.any(">=", b))
                    .transpose()?
                    .unwrap_or(false),
            ),
        };
        Ok(ChatMessagePage {
            messages,
            has_more: has_more_before,
            has_more_before,
            has_more_after,
            anchor_id,
            history_sync: history_sync_state(self.conn, self.account_id, self.chat_jid)?,
            now_ms: self.now_ms,
        })
    }

    /// Up to [`CHANGES_LIMIT`] messages whose status, receipts or HD file changed at or after
    /// `since_ms`, in row order.
    fn changed_since(&self, since_ms: i64) -> Result<ChatMessageChanges> {
        let messages = self
            .conn
            .prepare_cached(&message_sql("AND m.status_ms >= ?3", "m.id", 4))?
            .query_map(
                params![self.account_id, self.chat_jid, since_ms, CHANGES_LIMIT],
                |r| self.map(r),
            )?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ChatMessageChanges {
            messages,
            now_ms: self.now_ms,
        })
    }
}

/// A [`ChatMessage`] from a row of [`message_sql`], in a group chat (`group`) of `total` other
/// members or a personal chat.
fn map_chat_message(
    r: &rusqlite::Row,
    group: bool,
    total: Option<i64>,
) -> rusqlite::Result<ChatMessage> {
    let sender_jid: Option<String> = r.get(2)?;
    let push_name: Option<String> = r.get(3)?;
    let thumbnail: Option<Vec<u8>> = r.get(10)?;
    let from_me: bool = r.get(4)?;
    let (status, receipts) = if from_me {
        read_state::own_message_state(
            group,
            total,
            r.get::<_, Option<i64>>(18)?
                .and_then(MessageStatus::from_code),
            (r.get(19)?, r.get(20)?, r.get(21)?),
        )
    } else {
        (None, None)
    };
    Ok(ChatMessage {
        id: r.get(0)?,
        message_id: r.get(1)?,
        sender_phone: sender_jid.as_deref().and_then(phone_from_jid),
        sender_name: r
            .get::<_, Option<String>>(15)?
            .or_else(|| push_name.clone()),
        sender_jid,
        push_name,
        from_me,
        timestamp_ms: r.get(5)?,
        kind: r.get(6)?,
        body: r.get(7)?,
        file_name: r.get(8)?,
        mime_type: r.get(9)?,
        thumbnail: thumbnail.as_deref().map(jpeg_data_url),
        quoted_id: r.get(11)?,
        quoted_sender: r.get(12)?,
        quoted_body: r.get(13)?,
        origin: r.get(14)?,
        quoted_sender_name: r.get(16)?,
        link: r
            .get::<_, Option<Vec<u8>>>(17)?
            .as_deref()
            .and_then(link_preview),
        status,
        receipts,
        hd: r.get(22)?,
    })
}

/// Stores chat messages (a message already stored keeps its row) and their read state: the
/// status and receipts own messages carry (raising those of stored copies), and the read point
/// of chats this number wrote in, which a reply reads up to. Second messages of HD photos and
/// videos and of motion photos go with the message they name. Returns how many rows were new.
pub(super) fn insert_messages(
    tx: &Transaction,
    account_id: &str,
    rows: &[ChatMessageRow],
) -> Result<usize> {
    let mut insert = tx.prepare_cached(
        "INSERT INTO chat_messages
            (account_id, chat_jid, message_id, sender_jid, push_name, from_me, timestamp_ms, kind,
             body, file_name, mime_type, thumbnail, quoted_id, quoted_sender, quoted_body, origin,
             status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         ON CONFLICT(account_id, chat_jid, message_id) DO NOTHING",
    )?;
    let mut insert_raw =
        tx.prepare_cached("INSERT INTO chat_message_raw (message_id, raw) VALUES (?1, ?2)")?;
    let now = now_ms();
    let mut inserted = 0;
    // Per chat, the newest message this number wrote live or from here.
    let mut replied: HashMap<&str, i64> = HashMap::new();
    // Chats whose replies and reactions may name a second message stored with its parent now.
    let mut requote: HashSet<&str> = HashSet::new();
    for r in rows.iter().filter(|r| r.child_of.is_none()) {
        let status = r.status.filter(|_| r.from_me);
        // A reply or reaction naming the second message of an HD photo names the photo.
        let quoted_id = match r.quoted_id.as_deref() {
            Some(quoted) => Some(
                media_children::parent_message_id(tx, account_id, &r.chat_jid, quoted)?
                    .map_or(Cow::Borrowed(quoted), Cow::Owned),
            ),
            None => None,
        };
        let added = insert.execute(params![
            account_id,
            r.chat_jid,
            r.message_id,
            r.sender_jid,
            r.push_name,
            r.from_me,
            r.timestamp_ms,
            r.kind,
            r.body,
            r.file_name,
            r.mime_type,
            r.thumbnail,
            quoted_id,
            r.quoted_sender,
            r.quoted_body,
            r.origin.as_str(),
            status.map(MessageStatus::code),
        ])?;
        if added == 1 {
            let row = tx.last_insert_rowid();
            if let Some(raw) = &r.raw {
                insert_raw.execute(params![row, raw])?;
            }
            if matches!(r.kind, "image" | "video")
                && media_children::adopt_pending(tx, account_id, &r.chat_jid, row, &r.message_id)?
            {
                requote.insert(&r.chat_jid);
            }
        }
        inserted += added;
        if !r.from_me {
            continue;
        }
        // A copy of a stored message brings what the stored one lacks; both mark it changed.
        if added == 0
            && let Some(status) = status
        {
            read_state::raise_status(tx, account_id, &r.chat_jid, &r.message_id, status, now)?;
        }
        if !r.receipts.is_empty()
            && read_state::upsert_receipts(tx, account_id, &r.chat_jid, &r.message_id, &r.receipts)?
            && added == 0
        {
            read_state::touch_message(tx, account_id, &r.chat_jid, &r.message_id, now)?;
        }
        if r.origin != MessageOrigin::History {
            let newest = replied.entry(r.chat_jid.as_str()).or_insert(r.timestamp_ms);
            *newest = (*newest).max(r.timestamp_ms);
        }
    }
    // After the rows: a history page lists a second message before the message it names.
    for r in rows {
        let (Some(child), Some(raw)) = (&r.child_of, &r.raw) else {
            continue;
        };
        let stored = media_children::store_child(
            tx,
            account_id,
            &r.chat_jid,
            &r.message_id,
            child,
            raw,
            now,
        )?;
        if stored {
            requote.insert(&r.chat_jid);
        }
        // The receipts a history sync gives an own second message count for its parent. Until
        // the parent is stored they wait under the second message's id, and move with it.
        if r.from_me && !r.receipts.is_empty() {
            let id = if stored {
                &child.parent_id
            } else {
                &r.message_id
            };
            if read_state::upsert_receipts(tx, account_id, &r.chat_jid, id, &r.receipts)? && stored
            {
                read_state::touch_message(tx, account_id, &r.chat_jid, id, now)?;
            }
        }
    }
    for chat_jid in requote {
        media_children::requote_chat(tx, account_id, chat_jid)?;
    }
    touch_personal_chats(tx, account_id, rows)?;
    for (chat_jid, ts) in replied {
        read_state::mark_read_upto(tx, account_id, chat_jid, Some(ts))?;
    }
    Ok(inserted)
}

/// Keeps the list rows of the personal chats in `rows` current: creates missing ones, moves
/// `last_message_ms` forward and names a nameless chat after the newest incoming push name.
/// Second messages are left out: the message they name stands for them.
fn touch_personal_chats(tx: &Transaction, account_id: &str, rows: &[ChatMessageRow]) -> Result<()> {
    /// A personal chat's newest message, and its newest incoming message with a push name.
    struct Touched<'a> {
        last_ms: i64,
        push: Option<(i64, &'a str)>,
    }
    let mut chats: HashMap<&str, Touched> = HashMap::new();
    for r in rows
        .iter()
        .filter(|r| r.child_of.is_none() && chat_kind(&r.chat_jid) == Some(ChatKind::Personal))
    {
        let chat = chats.entry(r.chat_jid.as_str()).or_insert(Touched {
            last_ms: r.timestamp_ms,
            push: None,
        });
        chat.last_ms = chat.last_ms.max(r.timestamp_ms);
        if let Some(push) = r.push_name.as_deref().filter(|_| !r.from_me)
            && chat.push.is_none_or(|(ts, _)| r.timestamp_ms >= ts)
        {
            chat.push = Some((r.timestamp_ms, push));
        }
    }
    if chats.is_empty() {
        return Ok(());
    }
    let mut upsert = tx.prepare_cached(
        "INSERT INTO wa_personal_chats (account_id, jid, display_name, last_message_ms, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(account_id, jid) DO UPDATE SET
            display_name = coalesce(wa_personal_chats.display_name, excluded.display_name),
            last_message_ms = CASE
                WHEN wa_personal_chats.last_message_ms IS NULL
                    OR excluded.last_message_ms > wa_personal_chats.last_message_ms
                THEN excluded.last_message_ms ELSE wa_personal_chats.last_message_ms END,
            updated_at = excluded.updated_at",
    )?;
    let now = now_secs();
    for (jid, chat) in chats {
        let push = chat.push.map(|(_, p)| p);
        upsert.execute(params![account_id, jid, push, chat.last_ms, now])?;
    }
    Ok(())
}

pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

impl Archive {
    /// Stores the latest participating-groups list of an account: upserts every listed group
    /// (clearing `left_at`) and sets `left_at` on stored groups the list no longer contains.
    pub fn sync_group_chat_overviews(
        &self,
        account_id: &str,
        overviews: &[GroupChatOverview],
        now: i64,
    ) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO wa_group_chats
                    (account_id, jid, subject, participant_count, is_parent, parent_jid,
                     subgroup_kind, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(account_id, jid) DO UPDATE SET
                    subject = coalesce(excluded.subject, wa_group_chats.subject),
                    participant_count =
                        coalesce(excluded.participant_count, wa_group_chats.participant_count),
                    is_parent = excluded.is_parent,
                    parent_jid = excluded.parent_jid,
                    subgroup_kind = excluded.subgroup_kind,
                    left_at = NULL,
                    updated_at = excluded.updated_at",
            )?;
            for o in overviews {
                upsert.execute(params![
                    account_id,
                    o.jid,
                    o.subject,
                    o.participant_count,
                    o.is_parent,
                    o.parent_jid,
                    o.subgroup_kind,
                    now,
                ])?;
            }
            let listed: HashSet<&str> = overviews.iter().map(|o| o.jid.as_str()).collect();
            let present: Vec<String> = tx
                .prepare_cached(
                    "SELECT jid FROM wa_group_chats WHERE account_id = ?1 AND left_at IS NULL",
                )?
                .query_map(params![account_id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let mut mark_left = tx.prepare_cached(
                "UPDATE wa_group_chats SET left_at = ?3, updated_at = ?3
                 WHERE account_id = ?1 AND jid = ?2",
            )?;
            for jid in present.iter().filter(|j| !listed.contains(j.as_str())) {
                mark_left.execute(params![account_id, jid, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Stores freshly fetched metadata and replaces the group's participants.
    pub fn replace_group_chat_metadata(
        &self,
        account_id: &str,
        meta: &GroupChatMetadata,
        participants: &[GroupChatParticipantRow],
        now: i64,
    ) -> Result<()> {
        let o = &meta.overview;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO wa_group_chats
                (account_id, jid, subject, description, description_owner, description_time,
                 creator, creation_time, participant_count, is_announcement, is_locked,
                 ephemeral_secs, is_parent, parent_jid, subgroup_kind, self_role,
                 metadata_fetched_at, left_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                     NULL, ?17)
             ON CONFLICT(account_id, jid) DO UPDATE SET
                subject = excluded.subject,
                description = excluded.description,
                description_owner = excluded.description_owner,
                description_time = excluded.description_time,
                creator = excluded.creator,
                creation_time = excluded.creation_time,
                participant_count = excluded.participant_count,
                is_announcement = excluded.is_announcement,
                is_locked = excluded.is_locked,
                ephemeral_secs = excluded.ephemeral_secs,
                is_parent = excluded.is_parent,
                parent_jid = excluded.parent_jid,
                subgroup_kind = excluded.subgroup_kind,
                self_role = excluded.self_role,
                metadata_fetched_at = excluded.metadata_fetched_at,
                left_at = NULL,
                updated_at = excluded.updated_at",
            params![
                account_id,
                o.jid,
                o.subject,
                meta.description,
                meta.description_owner,
                meta.description_time,
                meta.creator,
                meta.creation_time,
                o.participant_count,
                meta.is_announcement,
                meta.is_locked,
                meta.ephemeral_secs,
                o.is_parent,
                o.parent_jid,
                o.subgroup_kind,
                meta.self_role,
                now,
            ],
        )?;
        replace_participants(&tx, account_id, &o.jid, participants)?;
        tx.commit()?;
        Ok(())
    }

    /// Stores one history-sync conversation: group subject/description/participants (only
    /// while no fresher fetched metadata exists), its messages and, when the conversation
    /// tells, its read state. Returns new messages stored.
    pub fn ingest_group_chat_history(
        &self,
        account_id: &str,
        info: &GroupChatHistoryInfo,
        messages: &[ChatMessageRow],
        read: Option<&HistoryReadState>,
        now: i64,
    ) -> Result<usize> {
        let participant_count =
            (!info.participants.is_empty()).then_some(info.participants.len() as i64);
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO wa_group_chats
                (account_id, jid, subject, description, creator, creation_time, is_parent,
                 parent_jid, self_role, participant_count, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(account_id, jid) DO UPDATE SET
                subject = CASE WHEN wa_group_chats.metadata_fetched_at IS NULL
                    THEN coalesce(excluded.subject, wa_group_chats.subject)
                    ELSE wa_group_chats.subject END,
                description = CASE WHEN wa_group_chats.metadata_fetched_at IS NULL
                    THEN coalesce(excluded.description, wa_group_chats.description)
                    ELSE wa_group_chats.description END,
                creator = coalesce(wa_group_chats.creator, excluded.creator),
                creation_time = coalesce(wa_group_chats.creation_time, excluded.creation_time),
                is_parent = max(wa_group_chats.is_parent, excluded.is_parent),
                parent_jid = coalesce(wa_group_chats.parent_jid, excluded.parent_jid),
                self_role = CASE WHEN wa_group_chats.metadata_fetched_at IS NULL
                    THEN coalesce(excluded.self_role, wa_group_chats.self_role)
                    ELSE wa_group_chats.self_role END,
                participant_count = CASE WHEN wa_group_chats.metadata_fetched_at IS NULL
                    THEN coalesce(excluded.participant_count, wa_group_chats.participant_count)
                    ELSE wa_group_chats.participant_count END,
                updated_at = excluded.updated_at",
            params![
                account_id,
                info.jid,
                info.subject,
                info.description,
                info.creator,
                info.creation_time,
                info.is_parent,
                info.parent_jid,
                info.self_role,
                participant_count,
                now,
            ],
        )?;
        let fetched: Option<i64> = tx.query_row(
            "SELECT metadata_fetched_at FROM wa_group_chats WHERE account_id = ?1 AND jid = ?2",
            params![account_id, info.jid],
            |r| r.get(0),
        )?;
        if fetched.is_none() && !info.participants.is_empty() {
            replace_participants(&tx, account_id, &info.jid, &info.participants)?;
        }
        let inserted = insert_messages(&tx, account_id, messages)?;
        if let Some(read) = read {
            read_state::apply_history_read_state(&tx, account_id, &info.jid, read)?;
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Applies a subject change. `false` when the group chat is not stored.
    pub fn apply_group_chat_subject(
        &self,
        account_id: &str,
        jid: &str,
        subject: &str,
        now: i64,
    ) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE wa_group_chats SET subject = ?3, updated_at = ?4
             WHERE account_id = ?1 AND jid = ?2",
            params![account_id, jid, subject, now],
        )?;
        Ok(changed > 0)
    }

    /// Applies a description change (`None` = deleted). `false` when the group chat is not stored.
    pub fn apply_group_chat_description(
        &self,
        account_id: &str,
        jid: &str,
        description: Option<&str>,
        owner: Option<&str>,
        time: Option<i64>,
        now: i64,
    ) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE wa_group_chats
             SET description = ?3, description_owner = ?4, description_time = ?5, updated_at = ?6
             WHERE account_id = ?1 AND jid = ?2",
            params![account_id, jid, description, owner, time, now],
        )?;
        Ok(changed > 0)
    }

    /// Marks the cached metadata stale so the next open refetches it. `false` when the group
    /// chat is not stored.
    pub fn mark_group_chat_stale(&self, account_id: &str, jid: &str) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE wa_group_chats SET metadata_fetched_at = NULL
             WHERE account_id = ?1 AND jid = ?2",
            params![account_id, jid],
        )?;
        Ok(changed > 0)
    }

    /// Adds a placeholder row for a group chat seen before it was listed. `true` when inserted.
    pub fn ensure_group_chat(&self, account_id: &str, jid: &str, now: i64) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let inserted = conn.execute(
            "INSERT OR IGNORE INTO wa_group_chats (account_id, jid, updated_at) VALUES (?1, ?2, ?3)",
            params![account_id, jid, now],
        )?;
        Ok(inserted > 0)
    }

    /// Stores chat messages; a message already stored (by any origin) is kept, and only takes
    /// the further status of own messages. Returns how many rows were new.
    pub fn insert_chat_messages(&self, account_id: &str, rows: &[ChatMessageRow]) -> Result<usize> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let inserted = insert_messages(&tx, account_id, rows)?;
        tx.commit()?;
        Ok(inserted)
    }

    /// Removes a stored chat message: an outgoing one whose send failed.
    pub fn delete_chat_message(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM chat_messages WHERE account_id = ?1 AND chat_jid = ?2 AND message_id = ?3",
            params![account_id, chat_jid, message_id],
        )?;
        Ok(())
    }

    /// Group chats of one account (or all), ordered by account, then subject (case-insensitive).
    /// `query` matches the subject or the JID.
    pub fn group_chats(
        &self,
        account_id: Option<&str>,
        query: Option<&str>,
    ) -> Result<Vec<GroupChat>> {
        let conn = self.conn.lock().unwrap();
        let pattern = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| format!("%{q}%"));
        let chats = conn
            .prepare_cached(&format!(
                "SELECT {GROUP_CHAT_COLUMNS} FROM wa_group_chats g
                 WHERE (?1 IS NULL OR g.account_id = ?1)
                   AND (?2 IS NULL OR g.subject LIKE ?2 OR g.jid LIKE ?2)
                 ORDER BY g.account_id, g.subject IS NULL, lower(g.subject), g.jid"
            ))?
            .query_map(params![account_id, pattern], map_group_chat)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(chats)
    }

    /// A group chat with metadata and participants, or `None` when it is not stored.
    /// `self_jids` are this number's own JIDs, used for `is_self`.
    pub fn get_group_chat_detail(
        &self,
        account_id: &str,
        jid: &str,
        self_jids: &[String],
    ) -> Result<Option<GroupChatDetail>> {
        let conn = self.conn.lock().unwrap();
        let c = GROUP_CHAT_COLUMN_COUNT;
        let detail = conn
            .prepare_cached(&format!(
                "SELECT {GROUP_CHAT_COLUMNS}, g.description, g.description_owner, {owner_name},
                    g.description_time, g.creator, {creator_name}, cr.phone_number,
                    g.creation_time, g.is_locked, g.ephemeral_secs,
                    (SELECT p.subject FROM wa_group_chats p
                        WHERE p.account_id = g.account_id AND p.jid = g.parent_jid),
                    g.metadata_fetched_at
                 FROM wa_group_chats g
                 LEFT JOIN contacts d ON d.id = g.description_owner
                 LEFT JOIN contacts cr ON cr.id = g.creator
                 WHERE g.account_id = ?1 AND g.jid = ?2",
                owner_name = contact_name("d"),
                creator_name = contact_name("cr"),
            ))?
            .query_row(params![account_id, jid], |r| {
                let creator: Option<String> = r.get(c + 4)?;
                let creator_phone = r
                    .get::<_, Option<String>>(c + 6)?
                    .or_else(|| creator.as_deref().and_then(phone_from_jid));
                Ok(GroupChatDetail {
                    chat: map_group_chat(r)?,
                    description: r.get(c)?,
                    description_owner: r.get(c + 1)?,
                    description_owner_name: r.get(c + 2)?,
                    description_time: r.get(c + 3)?,
                    creator,
                    creator_name: r.get(c + 5)?,
                    creator_phone,
                    creation_time: r.get(c + 7)?,
                    is_locked: r.get(c + 8)?,
                    ephemeral_secs: r.get(c + 9)?,
                    parent_subject: r.get(c + 10)?,
                    metadata_fetched_at: r.get(c + 11)?,
                    participants: Vec::new(),
                    connected: false,
                    send_block_reason: None,
                    fetch_error: None,
                })
            })
            .optional()?;
        let Some(mut detail) = detail else {
            return Ok(None);
        };
        detail.participants = conn
            .prepare_cached(&format!(
                "SELECT p.participant_jid, COALESCE(p.phone_number, c.phone_number), p.role,
                    {name} AS name
                 FROM wa_group_participants p
                 LEFT JOIN contacts c ON c.id = p.participant_jid
                 WHERE p.account_id = ?1 AND p.group_jid = ?2
                 ORDER BY CASE p.role WHEN 'superadmin' THEN 0 WHEN 'admin' THEN 1 ELSE 2 END,
                    name IS NULL, lower(name), p.participant_jid",
                name = contact_name("c"),
            ))?
            .query_map(params![account_id, jid], |r| {
                let jid: String = r.get(0)?;
                Ok(GroupChatParticipant {
                    is_self: self_jids.contains(&jid),
                    jid,
                    phone_number: r.get(1)?,
                    role: r.get(2)?,
                    display_name: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(detail))
    }

    /// When the metadata of a group chat was fetched: outer `None` = not stored,
    /// inner `None` = overview only (or marked stale).
    pub fn group_chat_fetched_at(
        &self,
        account_id: &str,
        jid: &str,
    ) -> Result<Option<Option<i64>>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT metadata_fetched_at FROM wa_group_chats WHERE account_id = ?1 AND jid = ?2",
            params![account_id, jid],
            |r| r.get(0),
        )
        .optional()
        .map_err(Into::into)
    }

    /// Newest-first page of a chat's stored messages. `before`/`after` are exclusive unix-ms
    /// bounds; with `after` the page holds the oldest messages newer than it, so paging forward
    /// leaves no gap. A page never splits messages sharing one timestamp, so `before = <oldest
    /// returned timestamp>` and `after = <newest returned timestamp>` continue without gaps.
    pub fn list_chat_messages(
        &self,
        account_id: &str,
        chat_jid: &str,
        before: Option<i64>,
        after: Option<i64>,
        limit: usize,
    ) -> Result<ChatMessagePage> {
        let conn = self.conn.lock().unwrap();
        let chat = ChatRows::new(&conn, account_id, chat_jid)?;
        let limit = limit as i64;
        let mut messages = match (before, after) {
            (None, None) => chat.fetch("", &[], false, limit)?,
            (Some(before), None) => chat.fetch(OLDER_THAN, &[before], false, limit)?,
            (None, Some(after)) => chat.fetch(NEWER_THAN, &[after], true, limit)?,
            (Some(before), Some(after)) => chat.fetch(BETWEEN, &[after, before], true, limit)?,
        };
        if after.is_some() {
            messages.reverse();
        }
        chat.complete_timestamp_groups(&mut messages)?;
        chat.page(messages, after, before, None)
    }

    /// Stored messages of a chat whose status, receipts or HD file changed at or after
    /// `since_ms` (unix ms), in row order, at most 500: what a poll needs to update the ticks
    /// and HD marks of messages it shows. Pass the `now_ms` of the previous answer.
    pub fn list_chat_message_changes(
        &self,
        account_id: &str,
        chat_jid: &str,
        since_ms: i64,
    ) -> Result<ChatMessageChanges> {
        let conn = self.conn.lock().unwrap();
        ChatRows::new(&conn, account_id, chat_jid)?.changed_since(since_ms)
    }

    /// A page of up to `limit` messages around an anchor, newest first: about half at or
    /// before the anchor and the rest after it, one side filling in where the other runs
    /// short (timestamp groups at either end are completed, as in [`Self::list_chat_messages`]).
    /// A message id naming the second message of an HD photo or video anchors on the photo or
    /// video. An unknown message id is [`ArchiveError::NotFound`]; an empty chat gives an empty
    /// page.
    pub fn list_chat_messages_around(
        &self,
        account_id: &str,
        chat_jid: &str,
        around: MessageAround,
        limit: usize,
    ) -> Result<ChatMessagePage> {
        let conn = self.conn.lock().unwrap();
        let chat = ChatRows::new(&conn, account_id, chat_jid)?;
        let anchor = match around {
            MessageAround::MessageId(message_id) => Some(
                conn.prepare_cached(&format!(
                    "SELECT m.id, m.timestamp_ms FROM chat_messages m WHERE {MESSAGE_OR_PARENT}"
                ))?
                .query_row(params![account_id, chat_jid, message_id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?
                .ok_or_else(|| ArchiveError::NotFound("Message not found".to_string()))?,
            ),
            MessageAround::Time(ms) => {
                let mut nearest = chat.fetch(AT_OR_OLDER_THAN, &[ms], false, 1)?;
                if nearest.is_empty() {
                    nearest = chat.fetch(NEWER_THAN, &[ms], true, 1)?;
                }
                nearest.first().map(|m| (m.id, m.timestamp_ms))
            }
        };
        let Some((anchor_id, anchor_ts)) = anchor else {
            return chat.page(Vec::new(), None, None, None);
        };
        let limit = limit.max(1);
        // Up to `limit` messages on each side, the anchor counted as older.
        let mut older = chat.fetch(
            SAME_TIME_OLDER,
            &[anchor_ts, anchor_id + 1],
            false,
            limit as i64,
        )?;
        if older.len() < limit {
            let rest = (limit - older.len()) as i64;
            older.extend(chat.fetch(OLDER_THAN, &[anchor_ts], false, rest)?);
        }
        let mut newer = chat.fetch(SAME_TIME_NEWER, &[anchor_ts, anchor_id], true, limit as i64)?;
        if newer.len() < limit {
            let rest = (limit - newer.len()) as i64;
            newer.extend(chat.fetch(NEWER_THAN, &[anchor_ts], true, rest)?);
        }
        let keep_older = older
            .len()
            .min(limit.div_ceil(2).max(limit.saturating_sub(newer.len())));
        older.truncate(keep_older);
        newer.truncate(limit - keep_older);
        newer.reverse();
        newer.append(&mut older);
        let mut messages = newer;
        chat.complete_timestamp_groups(&mut messages)?;
        chat.page(messages, None, None, Some(anchor_id))
    }

    /// A stored message's attachment metadata for the media endpoints. The second message of
    /// an HD photo or video names the photo or video.
    pub fn chat_message_media(
        &self,
        account_id: &str,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<StoredMedia>> {
        let conn = self.conn.lock().unwrap();
        let stored = conn
            .query_row(
                &format!(
                    "SELECT m.id, m.kind, m.mime_type, m.thumbnail, r.raw, m.sender_jid,
                        m.from_me, m.message_id
                     FROM chat_messages m
                     LEFT JOIN chat_message_raw r ON r.message_id = m.id
                     WHERE {MESSAGE_OR_PARENT}
                     LIMIT 1"
                ),
                params![account_id, chat_jid, message_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        StoredMedia {
                            kind: r.get(1)?,
                            mime_type: r.get(2)?,
                            thumbnail: r.get(3)?,
                            raw: r.get(4)?,
                            sender_jid: r.get(5)?,
                            from_me: r.get(6)?,
                            message_id: r.get(7)?,
                            hd: Vec::new(),
                        },
                    ))
                },
            )
            .optional()?;
        let Some((row, mut stored)) = stored else {
            return Ok(None);
        };
        stored.hd = conn
            .prepare_cached(HD_FILES_SQL)?
            .query_map([row], |r| {
                Ok(HdMedia {
                    message_id: r.get(0)?,
                    raw: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(stored))
    }

    /// The oldest stored message of a chat, the anchor for on-demand history requests.
    pub fn oldest_chat_message(
        &self,
        account_id: &str,
        chat_jid: &str,
    ) -> Result<Option<MessageAnchor>> {
        let conn = self.conn.lock().unwrap();
        conn.prepare_cached(
            "SELECT message_id, from_me, timestamp_ms FROM chat_messages
             WHERE account_id = ?1 AND chat_jid = ?2
             ORDER BY timestamp_ms ASC, id ASC LIMIT 1",
        )?
        .query_row(params![account_id, chat_jid], |r| {
            Ok(MessageAnchor {
                message_id: r.get(0)?,
                from_me: r.get(1)?,
                timestamp_ms: r.get(2)?,
            })
        })
        .optional()
        .map_err(Into::into)
    }

    /// Notes an on-demand history request sent at `at_ms`, clearing the previous answer.
    pub fn mark_history_requested(&self, account_id: &str, jid: &str, at_ms: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            &format!(
                "UPDATE {} SET history_requested_at = ?3, history_answered_at = NULL,
                    history_received = 0, history_status = NULL
                 WHERE account_id = ?1 AND jid = ?2",
                chat_table(jid)
            ),
            params![account_id, jid, at_ms],
        )?;
        Ok(())
    }

    /// Records one on-demand answer chunk: `received` new messages and the phone's
    /// end-of-history state. Chunks of one answer add up.
    pub fn record_history_answer(
        &self,
        account_id: &str,
        jid: &str,
        at_ms: i64,
        received: usize,
        status: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            &format!(
                "UPDATE {} SET history_answered_at = ?3,
                    history_received = history_received + ?4,
                    history_status = coalesce(?5, history_status)
                 WHERE account_id = ?1 AND jid = ?2",
                chat_table(jid)
            ),
            params![account_id, jid, at_ms, received as i64, status],
        )?;
        Ok(())
    }

    /// Cached avatar URL of a group chat.
    pub fn group_chat_avatar(&self, account_id: &str, jid: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let url = conn
            .query_row(
                "SELECT avatar_url FROM wa_group_chats WHERE account_id = ?1 AND jid = ?2",
                params![account_id, jid],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?;
        Ok(url.flatten())
    }

    pub fn set_group_chat_avatar(&self, account_id: &str, jid: &str, url: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE wa_group_chats SET avatar_url = ?3 WHERE account_id = ?1 AND jid = ?2",
            params![account_id, jid, url],
        )?;
        Ok(())
    }

    /// Whether the cached state forbids this number from sending to the group chat:
    /// unknown group, left, or announcement-only while the number is a plain member.
    pub fn group_send_block(&self, account_id: &str, jid: &str) -> Result<Option<GroupSendBlock>> {
        let conn = self.conn.lock().unwrap();
        let row = conn
            .query_row(
                "SELECT left_at, is_announcement, self_role FROM wa_group_chats
                 WHERE account_id = ?1 AND jid = ?2",
                params![account_id, jid],
                |r| {
                    Ok((
                        r.get::<_, Option<i64>>(0)?,
                        r.get::<_, bool>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()?;
        Ok(match row {
            None => Some(GroupSendBlock::NotParticipant),
            Some((Some(_), _, _)) => Some(GroupSendBlock::Left),
            Some((None, true, Some(role))) if role == "member" => {
                Some(GroupSendBlock::AnnouncementOnly)
            }
            Some(_) => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str = "120363000000000001@g.us";

    fn overview(jid: &str, subject: &str) -> GroupChatOverview {
        GroupChatOverview {
            jid: jid.to_string(),
            subject: Some(subject.to_string()),
            participant_count: Some(3),
            ..Default::default()
        }
    }

    fn message(id: &str, ts: i64, origin: MessageOrigin) -> ChatMessageRow {
        ChatMessageRow {
            chat_jid: GROUP.to_string(),
            message_id: id.to_string(),
            sender_jid: Some("628111@s.whatsapp.net".to_string()),
            push_name: Some("Budi".to_string()),
            from_me: false,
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
            origin,
            status: None,
            receipts: Vec::new(),
            child_of: None,
        }
    }

    fn member(jid: &str, role: &'static str) -> GroupChatParticipantRow {
        GroupChatParticipantRow {
            jid: jid.to_string(),
            phone_number: phone_from_jid(jid),
            role,
        }
    }

    fn count(archive: &Archive, table: &str) -> i64 {
        archive
            .conn
            .lock()
            .unwrap()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn test_live_and_history_copies_of_a_message_store_one_row() {
        let archive = Archive::in_memory().unwrap();
        archive
            .sync_group_chat_overviews("work", &[overview(GROUP, "Family")], 1)
            .unwrap();
        let live = message("ABC", 5_000, MessageOrigin::Live);
        assert_eq!(archive.insert_chat_messages("work", &[live]).unwrap(), 1);

        let mut history = message("ABC", 5_000, MessageOrigin::History);
        history.body = Some("history copy".to_string());
        let info = GroupChatHistoryInfo {
            jid: GROUP.to_string(),
            subject: Some("Family (history)".to_string()),
            participants: vec![member("628111@s.whatsapp.net", "admin")],
            self_role: Some("admin"),
            ..Default::default()
        };
        let older = message("OLD", 1_000, MessageOrigin::History);
        assert_eq!(
            archive
                .ingest_group_chat_history("work", &info, &[history, older], None, 2)
                .unwrap(),
            1
        );

        let page = archive
            .list_chat_messages("work", GROUP, None, None, 50)
            .unwrap();
        let ids: Vec<_> = page
            .messages
            .iter()
            .map(|m| m.message_id.as_str())
            .collect();
        assert_eq!(ids, ["ABC", "OLD"]);
        assert_eq!(page.messages[0].origin, "live");
        assert_eq!(page.messages[0].body.as_deref(), Some("body ABC"));
        // Overview-only rows take history metadata; fetched metadata wins over it later.
        let detail = archive
            .get_group_chat_detail("work", GROUP, &[])
            .unwrap()
            .unwrap();
        assert_eq!(detail.chat.subject.as_deref(), Some("Family (history)"));
        assert_eq!(detail.chat.self_role.as_deref(), Some("admin"));
        assert_eq!(detail.participants.len(), 1);
        assert_eq!(
            archive.oldest_chat_message("work", GROUP).unwrap(),
            Some(MessageAnchor {
                message_id: "OLD".to_string(),
                from_me: false,
                timestamp_ms: 1_000,
            })
        );
    }

    #[test]
    fn test_phone_only_contact_names_are_not_display_names() {
        let archive = Archive::in_memory().unwrap();
        archive
            .sync_group_chat_overviews("work", &[overview(GROUP, "Family")], 1)
            .unwrap();
        let contact = |id: &str, full_name: &str| crate::archive::Contact {
            id: id.to_string(),
            full_name: Some(full_name.to_string()),
            first_name: None,
            push_name: None,
            phone_number: phone_from_jid(id),
            avatar_url: None,
            updated_at: 1,
            groups: Vec::new(),
        };
        archive
            .upsert_contact(&contact("628111@s.whatsapp.net", "+62 811-1"))
            .unwrap();
        archive
            .upsert_contact(&contact("628222@s.whatsapp.net", "Siti 2"))
            .unwrap();
        let info = GroupChatHistoryInfo {
            jid: GROUP.to_string(),
            participants: vec![
                member("628111@s.whatsapp.net", "member"),
                member("628222@s.whatsapp.net", "member"),
            ],
            ..Default::default()
        };
        archive
            .ingest_group_chat_history(
                "work",
                &info,
                &[message("A", 1, MessageOrigin::Live)],
                None,
                2,
            )
            .unwrap();

        let detail = archive
            .get_group_chat_detail("work", GROUP, &[])
            .unwrap()
            .unwrap();
        let name_of = |jid: &str| {
            detail
                .participants
                .iter()
                .find(|p| p.jid == jid)
                .unwrap()
                .display_name
                .clone()
        };
        assert_eq!(name_of("628111@s.whatsapp.net"), None);
        assert_eq!(name_of("628222@s.whatsapp.net").as_deref(), Some("Siti 2"));
        let page = archive
            .list_chat_messages("work", GROUP, None, None, 50)
            .unwrap();
        assert_eq!(page.messages[0].sender_name.as_deref(), Some("Budi"));
    }

    #[test]
    fn test_overview_sync_marks_left_groups_and_lists_counts() {
        let archive = Archive::in_memory().unwrap();
        let other = "120363000000000002@g.us";
        archive
            .sync_group_chat_overviews(
                "work",
                &[overview(GROUP, "beta"), overview(other, "Alpha")],
                1,
            )
            .unwrap();
        archive
            .insert_chat_messages("work", &[message("A", 10, MessageOrigin::Live)])
            .unwrap();
        archive
            .sync_group_chat_overviews("work", &[overview(other, "Alpha")], 2)
            .unwrap();

        let chats = archive.group_chats(Some("work"), None).unwrap();
        let subjects: Vec<_> = chats
            .iter()
            .map(|c| c.subject.as_deref().unwrap())
            .collect();
        assert_eq!(subjects, ["Alpha", "beta"]);
        assert_eq!(chats[0].left_at, None);
        assert_eq!(chats[1].left_at, Some(2));
        assert_eq!(chats[1].message_count, 1);
        assert_eq!(chats[1].last_message_at, Some(10));
        assert_eq!(archive.group_chats(None, Some("alp")).unwrap().len(), 1);

        // Listed again: back in.
        archive
            .sync_group_chat_overviews("work", &[overview(GROUP, "beta")], 3)
            .unwrap();
        assert_eq!(archive.group_send_block("work", GROUP).unwrap(), None);
    }

    #[test]
    fn test_rename_and_remove_account_cover_chats() {
        let archive = Archive::in_memory().unwrap();
        archive.add_managed_account("work", 1).unwrap();
        archive.add_managed_account("sales", 1).unwrap();
        let meta = GroupChatMetadata {
            overview: overview(GROUP, "Family"),
            self_role: Some("member"),
            ..Default::default()
        };
        for account in ["work", "sales"] {
            archive
                .replace_group_chat_metadata(
                    account,
                    &meta,
                    &[
                        member("628111@s.whatsapp.net", "superadmin"),
                        member("628222@s.whatsapp.net", "member"),
                    ],
                    1,
                )
                .unwrap();
            let mut personal = message("P", 20, MessageOrigin::Sent);
            personal.chat_jid = "628333@s.whatsapp.net".to_string();
            archive
                .insert_chat_messages(account, &[message("A", 10, MessageOrigin::Live), personal])
                .unwrap();
        }

        archive.rename_managed_account("work", "office").unwrap();
        assert!(archive.group_chats(Some("work"), None).unwrap().is_empty());
        let detail = archive
            .get_group_chat_detail("office", GROUP, &[])
            .unwrap()
            .unwrap();
        assert_eq!(detail.participants.len(), 2);
        assert_eq!(detail.chat.message_count, 1);
        let personal = archive.personal_chats(Some("office"), None).unwrap();
        assert_eq!(personal.len(), 1);
        assert_eq!(personal[0].message_count, 1);
        assert!(
            archive
                .personal_chats(Some("work"), None)
                .unwrap()
                .is_empty()
        );

        archive.remove_managed_account("office").unwrap();
        assert!(
            archive
                .group_chats(Some("office"), None)
                .unwrap()
                .is_empty()
        );
        assert_eq!(count(&archive, "wa_group_chats"), 1);
        assert_eq!(count(&archive, "wa_group_participants"), 2);
        assert_eq!(count(&archive, "wa_personal_chats"), 1);
        assert_eq!(count(&archive, "chat_messages"), 2);
    }

    /// An encoded text message linking https://example.com/a, with a preview card when `title`
    /// is given.
    fn text_with_link(text: &str, title: Option<&str>) -> Vec<u8> {
        use whatsapp_rust::waproto::protobuf;
        let mut ext = wa::message::ExtendedTextMessage::default();
        ext.text = Some(text.to_string());
        ext.matched_text = Some("https://example.com/a".to_string());
        ext.title = title.map(str::to_string);
        ext.jpeg_thumbnail = title.map(|_| vec![0xFF, 0xD8]);
        let mut message = wa::Message::default();
        message.extended_text_message = protobuf::MessageField::some(ext);
        codec::message_to_vec(&message)
    }

    #[test]
    fn test_link_previews_come_from_the_stored_message() {
        let archive = Archive::in_memory().unwrap();
        let text_with = text_with_link;
        let mut card = message("CARD", 2_000, MessageOrigin::Live);
        card.raw = Some(text_with("see https://example.com/a", Some("Example")));
        let mut bare = message("BARE", 1_000, MessageOrigin::Live);
        bare.raw = Some(text_with("https://example.com/a", None));
        archive.insert_chat_messages("work", &[card, bare]).unwrap();

        let page = archive
            .list_chat_messages("work", GROUP, None, None, 50)
            .unwrap();
        assert_eq!(
            page.messages[0].link,
            Some(LinkPreview {
                url: "https://example.com/a".to_string(),
                title: Some("Example".to_string()),
                description: None,
                thumbnail: Some(jpeg_data_url(&[0xFF, 0xD8])),
                remote_thumbnail: false,
            })
        );
        // A bare URL has no card to show; the body links it instead.
        assert_eq!(page.messages[1].link, None);
    }

    #[test]
    fn test_stored_other_messages_are_reclassified() {
        use whatsapp_rust::prelude::wa;
        use whatsapp_rust::waproto::protobuf;
        let archive = Archive::in_memory().unwrap();
        let wrapped = |inner: wa::Message| {
            let mut wrapper = wa::message::FutureProofMessage::default();
            wrapper.message = protobuf::MessageField::some(inner);
            protobuf::MessageField::some(wrapper)
        };
        let stored = |id: &str, ts: i64, content: wa::Message| {
            let mut row = message(id, ts, MessageOrigin::History);
            row.kind = "other";
            row.body = None;
            row.raw = Some(codec::message_to_vec(&content));
            row
        };

        let mut image = wa::message::ImageMessage::default();
        image.mimetype = Some("image/jpeg".to_string());
        image.caption = Some("Day one".to_string());
        let mut photo = wa::Message::default();
        photo.image_message = protobuf::MessageField::some(image);
        let mut album_item = wa::Message::default();
        album_item.associated_child_message = wrapped(photo);

        let mut album = wa::Message::default();
        album.album_message = protobuf::MessageField::some(Default::default());
        let mut vote = wa::Message::default();
        vote.poll_update_message = protobuf::MessageField::some(Default::default());

        let mut poll = wa::message::PollCreationMessage::default();
        poll.name = Some("Meetup day?".to_string());
        for day in ["Saturday", " ", "Sunday"] {
            let mut option = wa::message::poll_creation_message::Option::default();
            option.option_name = Some(day.to_string());
            poll.options.push(option);
        }
        let mut poll_message = wa::Message::default();
        poll_message.poll_creation_message_v3 = protobuf::MessageField::some(poll);

        let mut unknown = wa::Message::default();
        unknown.keep_in_chat_message = protobuf::MessageField::some(Default::default());

        archive
            .insert_chat_messages(
                "work",
                &[
                    stored("ITEM", 5_000, album_item),
                    stored("ALBUM", 4_000, album),
                    stored("VOTE", 3_000, vote),
                    stored("POLL", 2_000, poll_message),
                    stored("UNKNOWN", 1_000, unknown),
                ],
            )
            .unwrap();
        reclassify_other_chat_messages(&archive.conn.lock().unwrap()).unwrap();

        let page = archive
            .list_chat_messages("work", GROUP, None, None, 50)
            .unwrap();
        let shown: Vec<_> = page
            .messages
            .iter()
            .map(|m| (m.message_id.as_str(), m.kind.as_str(), m.body.as_deref()))
            .collect();
        // Album headers and poll votes are gone; the album item is the photo it carries.
        assert_eq!(
            shown,
            [
                ("ITEM", "image", Some("Day one")),
                (
                    "POLL",
                    "other",
                    Some("Poll: Meetup day?\n○ Saturday\n○ Sunday")
                ),
                ("UNKNOWN", "other", None),
            ]
        );
    }

    #[test]
    fn test_history_sync_answer_follows_the_latest_request() {
        let archive = Archive::in_memory().unwrap();
        archive
            .sync_group_chat_overviews("work", &[overview(GROUP, "Family")], 1)
            .unwrap();
        let state = || {
            archive
                .list_chat_messages("work", GROUP, None, None, 50)
                .unwrap()
                .history_sync
        };
        assert_eq!(state(), None);

        archive
            .mark_history_requested("work", GROUP, 1_000)
            .unwrap();
        archive
            .record_history_answer("work", GROUP, 2_000, 3, Some("more_available"))
            .unwrap();
        archive
            .record_history_answer("work", GROUP, 2_500, 2, None)
            .unwrap();
        assert_eq!(
            state(),
            Some(ChatHistorySync {
                requested_at_ms: 1_000,
                answered_at_ms: Some(2_500),
                received: 5,
                status: Some("more_available".to_string()),
            })
        );

        // A new request forgets the previous answer until the phone answers it.
        archive
            .mark_history_requested("work", GROUP, 3_000)
            .unwrap();
        assert_eq!(
            state(),
            Some(ChatHistorySync {
                requested_at_ms: 3_000,
                answered_at_ms: None,
                received: 0,
                status: None,
            })
        );
    }

    #[test]
    fn test_chat_message_paging() {
        let archive = Archive::in_memory().unwrap();
        // Two messages share t=2000: a page must not split them.
        let rows: Vec<_> = [
            ("m1", 1_000),
            ("m2", 2_000),
            ("m3", 2_000),
            ("m4", 3_000),
            ("m5", 4_000),
        ]
        .into_iter()
        .map(|(id, ts)| message(id, ts, MessageOrigin::History))
        .collect();
        archive.insert_chat_messages("work", &rows).unwrap();
        let ids = |page: &ChatMessagePage| -> Vec<String> {
            page.messages.iter().map(|m| m.message_id.clone()).collect()
        };

        let first = archive
            .list_chat_messages("work", GROUP, None, None, 2)
            .unwrap();
        assert_eq!(ids(&first), ["m5", "m4"]);
        assert!(first.has_more);

        let second = archive
            .list_chat_messages("work", GROUP, Some(3_000), None, 1)
            .unwrap();
        assert_eq!(ids(&second), ["m3", "m2"]);
        assert!(second.has_more);

        let last = archive
            .list_chat_messages("work", GROUP, Some(2_000), None, 50)
            .unwrap();
        assert_eq!(ids(&last), ["m1"]);
        assert!(!last.has_more);

        let newer = archive
            .list_chat_messages("work", GROUP, None, Some(2_000), 50)
            .unwrap();
        assert_eq!(ids(&newer), ["m5", "m4"]);
        assert!(newer.has_more);
        assert_eq!(newer.messages[0].sender_phone.as_deref(), Some("+628111"));
        assert_eq!(newer.messages[0].sender_name.as_deref(), Some("Budi"));

        let empty = archive
            .list_chat_messages("work", GROUP, Some(1_000), None, 50)
            .unwrap();
        assert!(empty.messages.is_empty());
        assert!(!empty.has_more);
    }

    #[test]
    fn test_group_send_block_reasons() {
        let archive = Archive::in_memory().unwrap();
        assert_eq!(
            archive.group_send_block("work", GROUP).unwrap(),
            Some(GroupSendBlock::NotParticipant)
        );

        let mut meta = GroupChatMetadata {
            overview: overview(GROUP, "News"),
            is_announcement: true,
            self_role: Some("member"),
            ..Default::default()
        };
        archive
            .replace_group_chat_metadata("work", &meta, &[], 1)
            .unwrap();
        assert_eq!(
            archive.group_send_block("work", GROUP).unwrap(),
            Some(GroupSendBlock::AnnouncementOnly)
        );

        meta.self_role = Some("admin");
        archive
            .replace_group_chat_metadata("work", &meta, &[], 2)
            .unwrap();
        assert_eq!(archive.group_send_block("work", GROUP).unwrap(), None);

        archive.sync_group_chat_overviews("work", &[], 3).unwrap();
        assert_eq!(
            archive.group_send_block("work", GROUP).unwrap(),
            Some(GroupSendBlock::Left)
        );
    }

    fn page_ids(page: &ChatMessagePage) -> Vec<&str> {
        page.messages
            .iter()
            .map(|m| m.message_id.as_str())
            .collect()
    }

    /// Ten messages m1…m10, one per second from t=1000.
    fn store_ten_messages(archive: &Archive) {
        let rows: Vec<_> = (1..=10)
            .map(|i| message(&format!("m{i}"), i * 1_000, MessageOrigin::History))
            .collect();
        archive.insert_chat_messages("work", &rows).unwrap();
    }

    #[test]
    fn test_pages_report_more_on_both_sides() {
        let archive = Archive::in_memory().unwrap();
        store_ten_messages(&archive);
        let list = |before, after, limit| {
            archive
                .list_chat_messages("work", GROUP, before, after, limit)
                .unwrap()
        };

        let latest = list(None, None, 3);
        assert_eq!(page_ids(&latest), ["m10", "m9", "m8"]);
        assert!(latest.has_more_before && latest.has_more && !latest.has_more_after);
        assert_eq!(latest.anchor_id, None);

        let older = list(Some(4_000), None, 2);
        assert_eq!(page_ids(&older), ["m3", "m2"]);
        assert!(older.has_more_before && older.has_more_after);

        // `after` pages hold the oldest messages newer than it, so paging forward misses none.
        let first = list(None, Some(0), 3);
        assert_eq!(page_ids(&first), ["m3", "m2", "m1"]);
        assert!(!first.has_more_before && !first.has_more && first.has_more_after);
        let mut seen = Vec::new();
        let mut after = 0;
        loop {
            let page = list(None, Some(after), 3);
            seen.extend(page_ids(&page).into_iter().rev().map(str::to_string));
            if !page.has_more_after {
                break;
            }
            after = page.messages[0].timestamp_ms;
        }
        let all: Vec<String> = (1..=10).map(|i| format!("m{i}")).collect();
        assert_eq!(seen, all);

        let between = list(Some(8_000), Some(2_000), 2);
        assert_eq!(page_ids(&between), ["m4", "m3"]);
        assert!(between.has_more_before && between.has_more_after);

        // An empty page tells what lies beyond the bounds it was asked for.
        let past_newest = list(None, Some(10_000), 5);
        assert!(past_newest.messages.is_empty());
        assert!(past_newest.has_more_before && !past_newest.has_more_after);
        let before_oldest = list(Some(1_000), None, 5);
        assert!(before_oldest.messages.is_empty());
        assert!(!before_oldest.has_more_before && before_oldest.has_more_after);
    }

    #[test]
    fn test_pages_around_a_message() {
        let archive = Archive::in_memory().unwrap();
        store_ten_messages(&archive);
        let around = |anchor, limit| {
            archive
                .list_chat_messages_around("work", GROUP, anchor, limit)
                .unwrap()
        };
        let row_id = |page: &ChatMessagePage, id: &str| {
            page.messages
                .iter()
                .find(|m| m.message_id == id)
                .map(|m| m.id)
        };

        let middle = around(MessageAround::MessageId("m5"), 4);
        assert_eq!(page_ids(&middle), ["m7", "m6", "m5", "m4"]);
        assert_eq!(middle.anchor_id, row_id(&middle, "m5"));
        assert!(middle.has_more_before && middle.has_more && middle.has_more_after);
        let odd = around(MessageAround::MessageId("m5"), 3);
        assert_eq!(page_ids(&odd), ["m6", "m5", "m4"]);

        // At either end of the chat, the other side fills the page.
        let newest = around(MessageAround::MessageId("m10"), 4);
        assert_eq!(page_ids(&newest), ["m10", "m9", "m8", "m7"]);
        assert!(newest.has_more_before && !newest.has_more_after);
        let oldest = around(MessageAround::MessageId("m1"), 4);
        assert_eq!(page_ids(&oldest), ["m4", "m3", "m2", "m1"]);
        assert!(!oldest.has_more_before && !oldest.has_more && oldest.has_more_after);
        assert_eq!(oldest.anchor_id, row_id(&oldest, "m1"));

        // By time: the last message at or before it, else the first one after it.
        let at = around(MessageAround::Time(5_500), 3);
        assert_eq!(page_ids(&at), ["m6", "m5", "m4"]);
        assert_eq!(at.anchor_id, row_id(&at, "m5"));
        let early = around(MessageAround::Time(10), 2);
        assert_eq!(page_ids(&early), ["m2", "m1"]);
        assert_eq!(early.anchor_id, row_id(&early, "m1"));
        let late = around(MessageAround::Time(99_000), 2);
        assert_eq!(page_ids(&late), ["m10", "m9"]);
        assert_eq!(late.anchor_id, row_id(&late, "m10"));

        let err = archive
            .list_chat_messages_around("work", GROUP, MessageAround::MessageId("nope"), 4)
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ArchiveError>(),
            Some(ArchiveError::NotFound(_))
        ));
        assert_eq!(err.to_string(), "Message not found");
        let empty = archive
            .list_chat_messages_around(
                "work",
                "120363000000000009@g.us",
                MessageAround::Time(5_000),
                4,
            )
            .unwrap();
        assert!(empty.messages.is_empty());
        assert!(!empty.has_more_before && !empty.has_more_after);
        assert_eq!(empty.anchor_id, None);
    }

    #[test]
    fn test_pages_keep_same_time_messages_together() {
        let archive = Archive::in_memory().unwrap();
        // m2, m3 and m4 share t=2000.
        let rows: Vec<_> = [
            ("m1", 1_000),
            ("m2", 2_000),
            ("m3", 2_000),
            ("m4", 2_000),
            ("m5", 3_000),
        ]
        .into_iter()
        .map(|(id, ts)| message(id, ts, MessageOrigin::History))
        .collect();
        archive.insert_chat_messages("work", &rows).unwrap();

        let forward = archive
            .list_chat_messages("work", GROUP, None, Some(1_000), 1)
            .unwrap();
        assert_eq!(page_ids(&forward), ["m4", "m3", "m2"]);
        assert!(forward.has_more_before && forward.has_more_after);

        let around = archive
            .list_chat_messages_around("work", GROUP, MessageAround::MessageId("m3"), 1)
            .unwrap();
        assert_eq!(page_ids(&around), ["m4", "m3", "m2"]);
        assert!(around.has_more_before && around.has_more_after);
    }

    #[test]
    fn test_page_queries_walk_the_page_index() {
        let archive = Archive::in_memory().unwrap();
        let conn = archive.conn.lock().unwrap();
        let one = 1_i64;
        for (filter, arg_count, oldest_first) in [
            ("", 0, false),
            (OLDER_THAN, 1, false),
            (AT_OR_OLDER_THAN, 1, false),
            (NEWER_THAN, 1, true),
            (BETWEEN, 2, true),
            (SAME_TIME_OLDER, 2, false),
            (SAME_TIME_NEWER, 2, true),
        ] {
            let sql = format!(
                "EXPLAIN QUERY PLAN {}",
                fetch_sql(filter, oldest_first, arg_count)
            );
            let mut values: Vec<&dyn ToSql> = vec![&"work", &GROUP];
            values.extend(std::iter::repeat_n(&one as &dyn ToSql, arg_count + 1));
            let plan = conn
                .prepare(&sql)
                .unwrap()
                .query_map(values.as_slice(), |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap()
                .join("\n");
            assert!(plan.contains("idx_chat_messages_page"), "{filter}: {plan}");
            assert!(!plan.contains("TEMP B-TREE"), "{filter}: {plan}");
        }
    }

    #[test]
    fn test_migration_moves_raw_out_of_chat_messages() {
        // The message table as archives stored it before `chat_message_raw`.
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE chat_messages (
                id            INTEGER PRIMARY KEY AUTOINCREMENT,
                account_id    TEXT NOT NULL,
                chat_jid      TEXT NOT NULL,
                message_id    TEXT NOT NULL,
                sender_jid    TEXT,
                push_name     TEXT,
                from_me       INTEGER NOT NULL,
                timestamp_ms  INTEGER NOT NULL,
                kind          TEXT NOT NULL,
                body          TEXT,
                file_name     TEXT,
                mime_type     TEXT,
                thumbnail     BLOB,
                quoted_id     TEXT,
                quoted_sender TEXT,
                quoted_body   TEXT,
                raw           BLOB,
                origin        TEXT NOT NULL CHECK (origin IN ('live','history','sent')),
                UNIQUE (account_id, chat_jid, message_id)
             );
             CREATE INDEX idx_chat_messages_chat_ts
                ON chat_messages (account_id, chat_jid, timestamp_ms DESC);",
        )
        .unwrap();
        let insert = "INSERT INTO chat_messages
                (account_id, chat_jid, message_id, from_me, timestamp_ms, kind, body, raw, origin)
             VALUES ('work', ?1, ?2, 0, ?3, 'text', ?4, ?5, 'live')";
        let card = "see https://example.com/a";
        conn.execute(
            insert,
            params![
                GROUP,
                "CARD",
                2_000,
                card,
                text_with_link(card, Some("Example"))
            ],
        )
        .unwrap();
        conn.execute(
            insert,
            params![GROUP, "PLAIN", 1_000, "plain words", None::<Vec<u8>>],
        )
        .unwrap();

        conn.execute_batch(crate::archive::SCHEMA).unwrap();
        migrate_chat_messages(&conn).unwrap();
        read_state::migrate(&conn).unwrap();
        media_children::migrate(&conn).unwrap();
        // Opening the archive again finds nothing left to do.
        migrate_chat_messages(&conn).unwrap();
        read_state::migrate(&conn).unwrap();
        media_children::migrate(&conn).unwrap();

        let names = |sql: &str| -> Vec<String> {
            conn.prepare(sql)
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let columns = names("SELECT name FROM pragma_table_info('chat_messages')");
        assert!(!columns.iter().any(|c| c == "raw"), "{columns:?}");
        let indexes = names(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'chat_messages'",
        );
        assert!(indexes.iter().any(|i| i == "idx_chat_messages_page"));
        assert!(!indexes.iter().any(|i| i == "idx_chat_messages_chat_ts"));

        let archive = Archive {
            conn: std::sync::Arc::new(std::sync::Mutex::new(conn)),
        };
        assert_eq!(count(&archive, "chat_message_raw"), 1);
        let page = archive
            .list_chat_messages("work", GROUP, None, None, 50)
            .unwrap();
        assert_eq!(page_ids(&page), ["CARD", "PLAIN"]);
        let title = page.messages[0]
            .link
            .as_ref()
            .and_then(|l| l.title.as_deref());
        assert_eq!(title, Some("Example"));
        let media = archive
            .chat_message_media("work", GROUP, "CARD")
            .unwrap()
            .unwrap();
        assert!(media.raw.is_some());

        // Messages stored before the migration are searchable.
        archive
            .sync_group_chat_overviews("work", &[overview(GROUP, "Family")], 1)
            .unwrap();
        let hits = archive
            .search_chat_messages(
                "plain",
                None,
                None,
                None,
                crate::archive::MessageSearchSort::Relevance,
                10,
                0,
            )
            .unwrap()
            .hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_id, "PLAIN");

        // Deleting a message deletes its stored protobuf.
        archive
            .conn
            .lock()
            .unwrap()
            .execute("DELETE FROM chat_messages WHERE message_id = 'CARD'", [])
            .unwrap();
        assert_eq!(count(&archive, "chat_message_raw"), 0);
    }
}
