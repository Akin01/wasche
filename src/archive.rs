//! Persistent SQLite storage for campaigns, recipient queues, and contacts.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::pacing::{
    invalid_phone_reason, normalize_phone_number, normalize_phone_number_with_default,
    parse_country_code,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tracing::warn;

/// What makes a stored message (`m`) count as unread once it is newer than its chat's read
/// point: incoming, and neither a reaction nor a history notice, which WhatsApp does not count
/// either. A macro so `concat!` can splice it into SQL constants.
macro_rules! unread_message_filter {
    () => {
        "m.from_me = 0 AND m.kind NOT IN ('reaction', 'system')"
    };
}

mod full_history_sync;
mod group_chats;
mod history_sync_progress;
mod media_children;
mod message_changes;
mod message_search;
mod personal_chats;
mod read_state;

pub use full_history_sync::{
    FULL_SYNC_ANSWER_TIMEOUT_MS, FullHistorySync, FullSyncResponse, FullSyncState,
};
pub use group_chats::{
    ChatHistorySync, ChatKind, ChatMessage, ChatMessageChanges, ChatMessagePage, ChatMessageRow,
    GroupChat, GroupChatDetail, GroupChatHistoryInfo, GroupChatMetadata, GroupChatOverview,
    GroupChatParticipant, GroupChatParticipantRow, GroupSendBlock, HdMedia, MessageAnchor,
    MessageAround, MessageOrigin, ShownContent, StoredMedia, chat_kind, shown_content,
    shown_message,
};
pub use history_sync_progress::{HistorySyncRun, HistorySyncRunState};
#[cfg(test)]
pub(crate) use media_children::fixtures as media_fixtures;
pub use media_children::{ChildOf, MediaAssociation, media_child_of};
pub use message_changes::{ChangeAuthor, ChangeKind, Deletion, MessageChange, MessageTarget};
pub use message_search::{
    MessageSearchHit, MessageSearchPage, MessageSearchSort, SNIPPET_MATCH_END, SNIPPET_MATCH_START,
};
pub use personal_chats::{
    ChatContactGroup, ChatDetail, ChatListItem, PersonalChat, PersonalChatDetail,
};
pub use read_state::{
    ChatReadState, HistoryReadState, LatestMessage, MemberReceipt, MessageReceiptMember,
    MessageReceipts, MessageStatus, ReceiptCounts, ReceiptKind, UnreadMessage,
};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS broadcast_campaigns (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id TEXT NOT NULL DEFAULT 'default',
    name TEXT NOT NULL,
    template_body TEXT NOT NULL,
    attachment_path TEXT,
    status TEXT NOT NULL DEFAULT 'draft',
    total_count INTEGER NOT NULL DEFAULT 0,
    sent_count INTEGER NOT NULL DEFAULT 0,
    failed_count INTEGER NOT NULL DEFAULT 0,
    min_delay_secs INTEGER NOT NULL DEFAULT 25,
    max_delay_secs INTEGER NOT NULL DEFAULT 90,
    scheduled_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS broadcast_recipients (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    campaign_id INTEGER NOT NULL REFERENCES broadcast_campaigns(id) ON DELETE CASCADE,
    jid TEXT NOT NULL,
    phone_number TEXT NOT NULL,
    display_name TEXT,
    custom_fields_json TEXT,
    status TEXT NOT NULL DEFAULT 'queued',
    error_reason TEXT,
    retry_count INTEGER NOT NULL DEFAULT 0,
    max_retries INTEGER NOT NULL DEFAULT 2,
    claimed_at INTEGER,
    claimed_by TEXT,
    outbound_stanza_id TEXT,
    scheduled_at INTEGER,
    sent_at INTEGER,
    is_new INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_broadcast_recipients_queue 
    ON broadcast_recipients (campaign_id, status);

CREATE TABLE IF NOT EXISTS contacts (
    id TEXT PRIMARY KEY,
    full_name TEXT,
    first_name TEXT,
    push_name TEXT,
    phone_number TEXT,
    avatar_url TEXT,
    is_custom_name INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_contacts_search 
    ON contacts (full_name, phone_number);

CREATE TABLE IF NOT EXISTS managed_accounts (
    account_id TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,
    link_history_days INTEGER   -- days of history asked for when the number is linked; NULL: default
);

CREATE TABLE IF NOT EXISTS account_contacts (
    account_id TEXT NOT NULL,
    contact_id TEXT NOT NULL,
    phone_number TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, contact_id)
);

CREATE INDEX IF NOT EXISTS idx_account_contacts_acc 
    ON account_contacts (account_id);
CREATE TABLE IF NOT EXISTS broadcast_campaign_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    campaign_id INTEGER NOT NULL REFERENCES broadcast_campaigns(id) ON DELETE CASCADE,
    run_number INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'running',
    total_count INTEGER NOT NULL DEFAULT 0,
    sent_count INTEGER NOT NULL DEFAULT 0,
    failed_count INTEGER NOT NULL DEFAULT 0,
    started_at INTEGER NOT NULL,
    completed_at INTEGER
);

CREATE TABLE IF NOT EXISTS broadcast_delivery_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    campaign_id INTEGER NOT NULL REFERENCES broadcast_campaigns(id) ON DELETE CASCADE,
    run_id INTEGER REFERENCES broadcast_campaign_runs(id) ON DELETE CASCADE,
    recipient_id INTEGER,
    jid TEXT NOT NULL,
    phone_number TEXT NOT NULL,
    display_name TEXT,
    status TEXT NOT NULL,
    error_reason TEXT,
    message_id TEXT,
    sender_account TEXT,
    timestamp INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_broadcast_runs_camp 
    ON broadcast_campaign_runs (campaign_id, run_number);

CREATE INDEX IF NOT EXISTS idx_delivery_logs_run 
    ON broadcast_delivery_logs (run_id);

CREATE TABLE IF NOT EXISTS contact_groups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    description TEXT,
    color TEXT,
    created_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
    updated_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now'))
);

CREATE TABLE IF NOT EXISTS contact_group_members (
    group_id INTEGER NOT NULL REFERENCES contact_groups(id) ON DELETE CASCADE,
    contact_id TEXT NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
    PRIMARY KEY (group_id, contact_id)
);

CREATE INDEX IF NOT EXISTS idx_group_members_contact ON contact_group_members(contact_id);

CREATE TABLE IF NOT EXISTS wa_group_chats (
    account_id          TEXT NOT NULL,
    jid                 TEXT NOT NULL,
    subject             TEXT,
    description         TEXT,
    description_owner   TEXT,
    description_time    INTEGER,
    creator             TEXT,
    creation_time       INTEGER,
    participant_count   INTEGER,
    is_announcement     INTEGER NOT NULL DEFAULT 0,
    is_locked           INTEGER NOT NULL DEFAULT 0,
    ephemeral_secs      INTEGER,
    is_parent           INTEGER NOT NULL DEFAULT 0,
    parent_jid          TEXT,
    subgroup_kind       TEXT,
    self_role           TEXT,
    avatar_url          TEXT,
    metadata_fetched_at INTEGER,
    left_at             INTEGER,
    history_requested_at INTEGER,                   -- ms; last on-demand history request
    history_answered_at INTEGER,                    -- ms; the phone's answer to it, if any
    history_received    INTEGER NOT NULL DEFAULT 0, -- new messages in that answer
    history_status      TEXT,                       -- end-of-history state of that answer
    read_upto_ms        INTEGER,                    -- incoming messages newer than this are unread; NULL: all are
    marked_unread       INTEGER NOT NULL DEFAULT 0, -- marked unread here or on the phone
    updated_at          INTEGER NOT NULL,
    PRIMARY KEY (account_id, jid)
);

CREATE TABLE IF NOT EXISTS wa_group_participants (
    account_id      TEXT NOT NULL,
    group_jid       TEXT NOT NULL,
    participant_jid TEXT NOT NULL,
    phone_number    TEXT,
    role            TEXT NOT NULL CHECK (role IN ('member','admin','superadmin')),
    PRIMARY KEY (account_id, group_jid, participant_jid),
    FOREIGN KEY (account_id, group_jid) REFERENCES wa_group_chats(account_id, jid)
        ON UPDATE CASCADE ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS chat_messages (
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
    origin        TEXT NOT NULL CHECK (origin IN ('live','history','sent')),
    status        INTEGER, -- own messages: see read_state::MessageStatus; NULL when unknown
    status_ms     INTEGER, -- when the status, the receipts, the HD file, the deletion or an edit of this message last changed
    deleted       TEXT CHECK (deleted IN ('sender', 'admin')), -- deleted for everyone, by whom; content erased
    edited_ms     INTEGER, -- when the newest edit of its text or caption that is applied was made
    UNIQUE (account_id, chat_jid, message_id)
);

-- Pages walk a chat newest first by (timestamp_ms, id): this order needs no sort step.
CREATE INDEX IF NOT EXISTS idx_chat_messages_page
    ON chat_messages (account_id, chat_jid, timestamp_ms DESC, id DESC);

-- The stored protobuf of a message (link previews, media keys), kept apart so page scans
-- do not read it.
CREATE TABLE IF NOT EXISTS chat_message_raw (
    message_id INTEGER PRIMARY KEY REFERENCES chat_messages(id) ON DELETE CASCADE,
    raw        BLOB NOT NULL
);

CREATE TABLE IF NOT EXISTS wa_personal_chats (
    account_id           TEXT NOT NULL,
    jid                  TEXT NOT NULL,   -- canonical: <digits>@s.whatsapp.net, or …@lid until resolved
    display_name         TEXT,            -- history sync conversation name, else a push name
    last_message_ms      INTEGER,         -- newest stored message, for sorting
    history_requested_at INTEGER,                   -- ms; last on-demand history request
    history_answered_at  INTEGER,                   -- ms; the phone's answer to it, if any
    history_received     INTEGER NOT NULL DEFAULT 0, -- new messages in that answer
    history_status       TEXT,                       -- end-of-history state of that answer
    read_upto_ms         INTEGER,                    -- incoming messages newer than this are unread; NULL: all are
    marked_unread        INTEGER NOT NULL DEFAULT 0, -- marked unread here or on the phone
    updated_at           INTEGER NOT NULL,
    PRIMARY KEY (account_id, jid)
);

CREATE INDEX IF NOT EXISTS idx_personal_chats_recent
    ON wa_personal_chats (account_id, last_message_ms DESC);

-- Who got, read and played this number's own messages, one row per member (the person of a
-- personal chat, or each member of a group chat). Keyed by the message's WhatsApp id rather
-- than its row, so a receipt that arrives before its message is kept for it.
CREATE TABLE IF NOT EXISTS chat_message_receipts (
    account_id   TEXT NOT NULL,
    chat_jid     TEXT NOT NULL,
    message_id   TEXT NOT NULL,
    member_jid   TEXT NOT NULL,
    delivered_ms INTEGER,
    read_ms      INTEGER,
    played_ms    INTEGER,
    PRIMARY KEY (account_id, chat_jid, message_id, member_jid)
) WITHOUT ROWID;
";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BroadcastCampaign {
    pub id: i64,
    pub account_id: String,
    pub name: String,
    pub template_body: String,
    pub attachment_path: Option<String>,
    pub status: String,
    pub total_count: i64,
    pub sent_count: i64,
    pub failed_count: i64,
    #[serde(default)]
    pub total_sent_all_runs: Option<i64>,
    pub min_delay_secs: u32,
    pub max_delay_secs: u32,
    pub scheduled_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Recipients added once the campaign already had targets, not yet sent to by a run.
    #[serde(default)]
    pub new_count: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BroadcastRecipient {
    pub id: i64,
    pub campaign_id: i64,
    pub jid: String,
    pub phone_number: String,
    pub display_name: Option<String>,
    pub custom_fields_json: Option<String>,
    pub status: String,
    pub error_reason: Option<String>,
    pub retry_count: u32,
    pub max_retries: u32,
    pub claimed_at: Option<i64>,
    pub outbound_stanza_id: Option<String>,
    pub scheduled_at: Option<i64>,
    pub sent_at: Option<i64>,
    /// Added once the campaign already had targets; cleared when a run sends to it or it fails.
    #[serde(default)]
    pub is_new: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewRecipient {
    pub jid: String,
    pub phone_number: String,
    pub display_name: Option<String>,
    pub custom_fields_json: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CampaignAttachment {
    pub file_name: String,
    pub file_path: String,
    pub mime_type: String,
    pub file_size: u64,
    pub thumbnail_path: Option<String>,
    #[serde(default)]
    pub send_as: Option<String>,
}

pub fn parse_campaign_attachments(attachment_path: Option<&str>) -> Vec<CampaignAttachment> {
    let Some(raw) = attachment_path else {
        return Vec::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[') {
        if let Ok(list) = serde_json::from_str::<Vec<CampaignAttachment>>(trimmed) {
            return list;
        }
    }
    let p = std::path::Path::new(trimmed);
    let file_name = p
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    let file_size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "txt" => "text/plain",
        "csv" => "text/csv",
        _ => "application/octet-stream",
    }
    .to_string();
    let thumb_p = p.with_extension("thumb.jpg");
    let thumbnail_path = if thumb_p.exists() {
        Some(thumb_p.to_string_lossy().to_string())
    } else {
        None
    };

    vec![CampaignAttachment {
        file_name,
        file_path: trimmed.to_string(),
        mime_type: mime,
        file_size,
        thumbnail_path,
        send_as: None,
    }]
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub full_name: Option<String>,
    pub first_name: Option<String>,
    pub push_name: Option<String>,
    pub phone_number: Option<String>,
    pub avatar_url: Option<String>,
    pub updated_at: i64,
    /// Contact groups this contact belongs to (filled by list/get queries).
    #[serde(default)]
    pub groups: Vec<GroupTag>,
}

/// Archive failures that callers surface as distinct HTTP statuses / tool errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    /// The referenced group, campaign, or account does not exist (404).
    NotFound(String),
    /// A uniqueness rule was violated, e.g. a duplicate group name (409).
    Conflict(String),
    /// The request itself is invalid, e.g. a blank group name (400).
    Invalid(String),
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(msg) | Self::Conflict(msg) | Self::Invalid(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ArchiveError {}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactGroup {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    /// Chosen color as `#rrggbb`; `None` lets the dashboard pick one from the group id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub member_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupTag {
    pub id: i64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Result of adding or removing group members.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupMembershipChange {
    /// Memberships actually inserted or deleted.
    pub changed: usize,
    /// References that matched no contact and could not be read as a phone number.
    pub unresolved: Vec<String>,
}

/// Result of deleting contacts from the archive.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactDeletion {
    /// Contacts removed from the archive.
    pub deleted: usize,
    /// References that matched no contact.
    pub unresolved: Vec<String>,
}

/// One contact to import: a raw phone number and an optional name.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactImportEntry {
    pub phone_number: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ContactImportOptions {
    /// Dialing code (e.g. "62") applied to trunk-prefixed local numbers such as `0812...`.
    pub default_country_code: Option<String>,
    /// Managed account to link every imported contact to (`account_contacts`).
    pub account_id: Option<String>,
    /// Existing group to add every imported contact to.
    pub group_id: Option<i64>,
    /// Group to create and add every imported contact to (exclusive with `group_id`).
    pub new_group_name: Option<String>,
}

/// A rejected phone number; `row` is the 0-based index into the submitted list.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct InvalidPhoneEntry {
    pub row: usize,
    pub phone: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactImportResult {
    pub imported: usize,
    pub invalid: Vec<InvalidPhoneEntry>,
    pub group: Option<ContactGroup>,
}

/// Result of queueing campaign recipients.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AddRecipientsOutcome {
    /// Recipients newly queued (duplicates already in the campaign are skipped).
    pub added: usize,
    /// Contacts newly created in the contacts archive by auto-seeding.
    pub seeded: usize,
}

const GROUP_SELECT: &str = "SELECT g.id, g.name, g.description,
        (SELECT COUNT(*) FROM contact_group_members m WHERE m.group_id = g.id),
        g.created_at, g.updated_at, g.color
     FROM contact_groups g";

const CONTACT_COLUMNS: &str =
    "c.id, c.full_name, c.first_name, c.push_name, c.phone_number, c.avatar_url, c.updated_at";

const CAMPAIGN_SELECT: &str = "SELECT id, account_id, name, template_body, attachment_path, status,
        total_count, sent_count, failed_count, min_delay_secs,
        max_delay_secs, scheduled_at, created_at, updated_at,
        (SELECT COALESCE(SUM(r.sent_count), broadcast_campaigns.sent_count)
         FROM broadcast_campaign_runs r
         WHERE r.campaign_id = broadcast_campaigns.id) AS total_sent_all_runs,
        (SELECT COUNT(*) FROM broadcast_recipients n
         WHERE n.campaign_id = broadcast_campaigns.id AND n.is_new = 1) AS new_count
     FROM broadcast_campaigns";

const RECIPIENT_COLUMNS: &str = "id, campaign_id, jid, phone_number, display_name,
        custom_fields_json, status, error_reason, retry_count, max_retries,
        claimed_at, outbound_stanza_id, scheduled_at, sent_at, is_new";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CampaignRun {
    pub id: i64,
    pub campaign_id: i64,
    pub run_number: i64,
    pub status: String,
    pub total_count: i64,
    pub sent_count: i64,
    pub failed_count: i64,
    pub started_at: i64,
    pub completed_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeliveryLog {
    pub id: i64,
    pub campaign_id: i64,
    pub run_id: Option<i64>,
    pub recipient_id: Option<i64>,
    pub jid: String,
    pub phone_number: String,
    pub display_name: Option<String>,
    pub status: String,
    pub error_reason: Option<String>,
    pub message_id: Option<String>,
    pub sender_account: Option<String>,
    pub timestamp: i64,
}

#[derive(Clone)]
pub struct Archive {
    conn: Arc<Mutex<Connection>>,
}

impl Archive {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let connection = Connection::open(path_ref)
            .with_context(|| format!("Failed to open archive at {:?}", path_ref))?;

        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;

        connection.execute_batch(SCHEMA)?;
        group_chats::migrate_chat_messages(&connection)?;
        read_state::migrate(&connection)?;
        message_changes::migrate(&connection)?;
        group_chats::reclassify_other_chat_messages(&connection)?;
        media_children::migrate(&connection)?;
        message_changes::migrate_history_stubs(&connection)?;
        read_state::prune_receipts(&connection)?;
        media_children::prune_pending(&connection)?;
        message_changes::prune(&connection)?;
        full_history_sync::migrate(&connection)?;
        history_sync_progress::migrate(&connection)?;

        let _ = connection.execute(
            "ALTER TABLE managed_accounts ADD COLUMN link_history_days INTEGER",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE broadcast_campaigns ADD COLUMN account_id TEXT NOT NULL DEFAULT 'default'",
            [],
        );
        let _ = connection.execute("ALTER TABLE contacts ADD COLUMN avatar_url TEXT", []);
        let _ = connection.execute(
            "ALTER TABLE contacts ADD COLUMN is_custom_name INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = connection.execute(
            "UPDATE broadcast_recipients SET status = 'queued', claimed_at = NULL, claimed_by = NULL WHERE status = 'typing'",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE broadcast_recipients ADD COLUMN retry_count INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE broadcast_recipients ADD COLUMN max_retries INTEGER NOT NULL DEFAULT 2",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE broadcast_recipients ADD COLUMN claimed_at INTEGER",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE broadcast_recipients ADD COLUMN outbound_stanza_id TEXT",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE broadcast_recipients ADD COLUMN claimed_by TEXT",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE broadcast_recipients ADD COLUMN is_new INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE broadcast_delivery_logs ADD COLUMN sender_account TEXT",
            [],
        );
        let _ = connection.execute("ALTER TABLE contact_groups ADD COLUMN color TEXT", []);
        let _ = connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS broadcast_campaign_runs (
                campaign_id INTEGER NOT NULL REFERENCES broadcast_campaigns(id) ON DELETE CASCADE,
                run_number INTEGER NOT NULL DEFAULT 1,
                status TEXT NOT NULL DEFAULT 'running',
                total_count INTEGER NOT NULL DEFAULT 0,
                sent_count INTEGER NOT NULL DEFAULT 0,
                failed_count INTEGER NOT NULL DEFAULT 0,
                started_at INTEGER NOT NULL,
                completed_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS broadcast_delivery_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                campaign_id INTEGER NOT NULL REFERENCES broadcast_campaigns(id) ON DELETE CASCADE,
                run_id INTEGER REFERENCES broadcast_campaign_runs(id) ON DELETE CASCADE,
                recipient_id INTEGER,
                jid TEXT NOT NULL,
                phone_number TEXT NOT NULL,
                display_name TEXT,
                status TEXT NOT NULL,
                error_reason TEXT,
                message_id TEXT,
                timestamp INTEGER NOT NULL
            );
            INSERT INTO broadcast_campaign_runs (campaign_id, run_number, status, total_count, sent_count, failed_count, started_at, completed_at)
            SELECT c.id, 1, c.status, c.total_count, c.sent_count, c.failed_count, c.created_at, c.updated_at
            FROM broadcast_campaigns c
            WHERE NOT EXISTS (SELECT 1 FROM broadcast_campaign_runs r WHERE r.campaign_id = c.id);
            UPDATE broadcast_campaigns SET 
                total_count = (SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = broadcast_campaigns.id),
                sent_count = (SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = broadcast_campaigns.id AND status = 'sent'),
                failed_count = (SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = broadcast_campaigns.id AND status = 'failed');
            UPDATE broadcast_campaign_runs 
                SET status = 'aborted', completed_at = strftime('%s','now') 
                WHERE status = 'running' AND campaign_id IN (SELECT id FROM broadcast_campaigns WHERE status = 'aborted');
            UPDATE broadcast_campaign_runs 
                SET status = 'completed', completed_at = strftime('%s','now') 
                WHERE status = 'running' AND campaign_id IN (SELECT id FROM broadcast_campaigns WHERE status = 'completed');
            UPDATE broadcast_recipients 
                SET status = 'cancelled', error_reason = 'Cancelled - campaign aborted by user' 
                WHERE status IN ('queued', 'typing') AND campaign_id IN (SELECT id FROM broadcast_campaigns WHERE status = 'aborted');",
        );
        // Auto-cleanup legacy duplicate/garbage contacts created with device IDs (:57@lid) or raw @lid identifiers
        let _ = connection.execute_batch(
            "DELETE FROM contacts WHERE id LIKE '%:_@%' OR id LIKE '%:__@%' OR id LIKE '%@lid' OR phone_number LIKE '%@%';
             DELETE FROM account_contacts WHERE contact_id LIKE '%:_@%' OR contact_id LIKE '%:__@%' OR contact_id LIKE '%@lid' OR phone_number LIKE '%@%';"
        );
        // Drop account links whose account is not managed (anymore). Engines used to sync every
        // address book as "default". With no managed accounts yet (a legacy install before its
        // first start), links are kept; the account manager registers and resyncs them.
        let _ = connection.execute(
            "DELETE FROM account_contacts
             WHERE EXISTS (SELECT 1 FROM managed_accounts)
               AND account_id NOT IN (SELECT account_id FROM managed_accounts)",
            [],
        );

        Ok(Self {
            conn: Arc::new(Mutex::new(connection)),
        })
    }

    pub fn in_memory() -> Result<Self> {
        let connection = Connection::open_in_memory()?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        connection.execute_batch(SCHEMA)?;
        group_chats::migrate_chat_messages(&connection)?;
        read_state::migrate(&connection)?;
        message_changes::migrate(&connection)?;
        media_children::migrate(&connection)?;
        message_changes::migrate_history_stubs(&connection)?;
        full_history_sync::migrate(&connection)?;
        history_sync_progress::migrate(&connection)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(connection)),
        })
    }

    pub fn create_campaign(
        &self,
        account_id: &str,
        name: &str,
        template_body: &str,
        attachment_path: Option<&str>,
        min_delay_secs: u32,
        max_delay_secs: u32,
        scheduled_at: Option<i64>,
        now: i64,
    ) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        let initial_status = if scheduled_at.is_some() && scheduled_at.unwrap() > now {
            "scheduled"
        } else {
            "draft"
        };

        conn.execute(
            "INSERT INTO broadcast_campaigns (
                account_id, name, template_body, attachment_path, status,
                min_delay_secs, max_delay_secs, scheduled_at, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                account_id,
                name,
                template_body,
                attachment_path,
                initial_status,
                min_delay_secs,
                max_delay_secs,
                scheduled_at,
                now,
                now,
            ],
        )?;

        Ok(conn.last_insert_rowid())
    }

    /// Copies a campaign into a new draft with the same sender pool, template and delay range,
    /// and with `include_recipients` every recipient reset to queued (none of them new).
    /// Attachments are left out: their files belong to the source campaign, so the caller
    /// copies them and stores the copy's list. Returns the new campaign's id.
    pub fn duplicate_campaign(
        &self,
        campaign_id: i64,
        name: Option<&str>,
        include_recipients: bool,
        now: i64,
    ) -> Result<i64> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let source: Option<(String, String, String, u32, u32)> = tx
            .query_row(
                "SELECT account_id, name, template_body, min_delay_secs, max_delay_secs
                 FROM broadcast_campaigns WHERE id = ?1",
                params![campaign_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((account_id, source_name, template_body, min_delay, max_delay)) = source else {
            return Err(campaign_not_found(campaign_id));
        };
        let name = match name.map(str::trim) {
            Some("") => {
                return Err(ArchiveError::Invalid("Campaign name cannot be blank".into()).into());
            }
            Some(name) => name.to_string(),
            None => format!("{source_name} (copy)"),
        };

        tx.execute(
            "INSERT INTO broadcast_campaigns (
                account_id, name, template_body, status, min_delay_secs, max_delay_secs,
                created_at, updated_at
            ) VALUES (?1, ?2, ?3, 'draft', ?4, ?5, ?6, ?6)",
            params![account_id, name, template_body, min_delay, max_delay, now],
        )?;
        let new_id = tx.last_insert_rowid();

        if include_recipients {
            let copied = tx.execute(
                "INSERT INTO broadcast_recipients (
                    campaign_id, jid, phone_number, display_name, custom_fields_json, status
                )
                SELECT ?1, jid, phone_number, display_name, custom_fields_json, 'queued'
                FROM broadcast_recipients WHERE campaign_id = ?2 ORDER BY id",
                params![new_id, campaign_id],
            )?;
            tx.execute(
                "UPDATE broadcast_campaigns SET total_count = ?1 WHERE id = ?2",
                params![copied as i64, new_id],
            )?;
        }

        tx.commit()?;
        Ok(new_id)
    }

    /// Queues recipients (skipping ones already in the campaign) and auto-seeds every
    /// recipient with a WhatsApp user JID into `contacts` and into `account_contacts` for each
    /// managed sender account of the campaign, all in one transaction. When the campaign
    /// already has recipients, the added ones are flagged new (`is_new`).
    pub fn add_recipients(
        &self,
        campaign_id: i64,
        recipients: &[NewRecipient],
    ) -> Result<AddRecipientsOutcome> {
        let now = unix_now();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        let campaign_accounts: Option<String> = tx
            .query_row(
                "SELECT account_id FROM broadcast_campaigns WHERE id = ?1",
                params![campaign_id],
                |row| row.get(0),
            )
            .optional()?;
        let sender_accounts =
            resolve_managed_senders(&tx, campaign_accounts.as_deref().unwrap_or_default())?;
        // Decided before inserting, so a campaign's first batch is never new.
        let mark_new: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM broadcast_recipients WHERE campaign_id = ?1)",
            params![campaign_id],
            |row| row.get(0),
        )?;

        let mut outcome = AddRecipientsOutcome::default();
        {
            let mut insert_recipient = tx.prepare_cached(
                "INSERT INTO broadcast_recipients (
                    campaign_id, jid, phone_number, display_name, custom_fields_json, status, is_new
                ) 
                SELECT ?1, ?2, ?3, ?4, ?5, 'queued', ?6
                WHERE NOT EXISTS (
                    SELECT 1 FROM broadcast_recipients 
                    WHERE campaign_id = ?1 
                      AND (
                        (?2 != '' AND jid = ?2) 
                        OR (?3 != '' AND phone_number = ?3)
                      )
                )",
            )?;
            for r in recipients {
                outcome.added += insert_recipient.execute(params![
                    campaign_id,
                    r.jid,
                    r.phone_number,
                    r.display_name,
                    r.custom_fields_json,
                    mark_new,
                ])?;
                outcome.seeded += seed_recipient_contact(&tx, r, &sender_accounts, now)?;
            }
        }

        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1",
            params![campaign_id],
            |row| row.get(0),
        )?;

        tx.execute(
            "UPDATE broadcast_campaigns SET total_count = ?1 WHERE id = ?2",
            params![count, campaign_id],
        )?;

        tx.commit()?;
        Ok(outcome)
    }

    /// Distinct template-variable keys across a campaign's recipients, sorted and normalized
    /// with `pacing::normalize_field_key` (the form `interpolate_template` resolves).
    pub fn campaign_custom_field_keys(&self, campaign_id: i64) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT j.key
             FROM broadcast_recipients r, json_each(r.custom_fields_json) j
             WHERE r.campaign_id = ?1
               AND json_valid(r.custom_fields_json)
               AND json_type(r.custom_fields_json) = 'object'",
        )?;
        let mut keys = std::collections::BTreeSet::new();
        for key in stmt.query_map(params![campaign_id], |row| row.get::<_, String>(0))? {
            let normalized = crate::pacing::normalize_field_key(&key?);
            if !normalized.is_empty() {
                keys.insert(normalized);
            }
        }
        Ok(keys.into_iter().collect())
    }

    pub fn get_campaign(&self, campaign_id: i64) -> Result<Option<BroadcastCampaign>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!("{CAMPAIGN_SELECT} WHERE id = ?1"))?;

        stmt.query_row(params![campaign_id], Self::map_campaign_row)
            .optional()
            .map_err(Into::into)
    }

    pub fn list_campaigns(
        &self,
        account_id: Option<&str>,
        status_filter: Option<&str>,
    ) -> Result<Vec<BroadcastCampaign>> {
        let conn = self.conn.lock().unwrap();
        let mut sql = format!("{CAMPAIGN_SELECT} WHERE 1=1");

        let mut params_vec: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        if let Some(acc) = account_id {
            sql.push_str(" AND account_id = ?");
            params_vec.push(Box::new(acc.to_string()));
        }
        if let Some(status) = status_filter {
            sql.push_str(" AND status = ?");
            params_vec.push(Box::new(status.to_string()));
        }
        sql.push_str(" ORDER BY id DESC");

        let mut stmt = conn.prepare(&sql)?;
        let params_refs: Vec<&dyn rusqlite::ToSql> =
            params_vec.iter().map(|p| p.as_ref()).collect();
        let rows = stmt.query_map(params_refs.as_slice(), Self::map_campaign_row)?;

        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    fn map_campaign_row(row: &rusqlite::Row) -> rusqlite::Result<BroadcastCampaign> {
        Ok(BroadcastCampaign {
            id: row.get(0)?,
            account_id: row.get(1)?,
            name: row.get(2)?,
            template_body: row.get(3)?,
            attachment_path: row.get(4)?,
            status: row.get(5)?,
            total_count: row.get(6)?,
            sent_count: row.get(7)?,
            failed_count: row.get(8)?,
            min_delay_secs: row.get(9)?,
            max_delay_secs: row.get(10)?,
            scheduled_at: row.get(11)?,
            created_at: row.get(12)?,
            updated_at: row.get(13)?,
            total_sent_all_runs: row.get(14).ok(),
            new_count: row.get(15)?,
        })
    }

    fn map_recipient_row(row: &rusqlite::Row) -> rusqlite::Result<BroadcastRecipient> {
        Ok(BroadcastRecipient {
            id: row.get(0)?,
            campaign_id: row.get(1)?,
            jid: row.get(2)?,
            phone_number: row.get(3)?,
            display_name: row.get(4)?,
            custom_fields_json: row.get(5)?,
            status: row.get(6)?,
            error_reason: row.get(7)?,
            retry_count: row.get(8)?,
            max_retries: row.get(9)?,
            claimed_at: row.get(10)?,
            outbound_stanza_id: row.get(11)?,
            scheduled_at: row.get(12)?,
            sent_at: row.get(13)?,
            is_new: row.get(14)?,
        })
    }

    pub fn get_conflicting_running_senders(
        &self,
        target_campaign_id: i64,
        target_accounts: &[String],
    ) -> Result<Vec<(String, i64, String)>> {
        let mut managed_accounts = self.get_managed_accounts().unwrap_or_default();
        if managed_accounts.is_empty() {
            managed_accounts.push("default".to_string());
        }

        let mut target_is_all = false;
        let mut target_list: Vec<String> = Vec::new();
        for item in target_accounts {
            if item.trim().eq_ignore_ascii_case("all") {
                target_is_all = true;
            } else {
                for part in item.split(',') {
                    let clean = part.trim();
                    if !clean.is_empty()
                        && !target_list.iter().any(|a| a.eq_ignore_ascii_case(clean))
                    {
                        target_list.push(clean.to_string());
                    }
                }
            }
        }
        if target_is_all {
            for m in &managed_accounts {
                if !target_list.iter().any(|a| a.eq_ignore_ascii_case(m)) {
                    target_list.push(m.clone());
                }
            }
        }
        if target_list.is_empty() {
            target_list.push("default".to_string());
        }

        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, account_id, name FROM broadcast_campaigns WHERE status = 'running' AND id != ?1",
        )?;

        let rows = stmt.query_map(params![target_campaign_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;

        let mut conflicts: Vec<(String, i64, String)> = Vec::new();
        for r in rows {
            let (other_id, other_account_str, other_name) = r?;
            let mut other_is_all = false;
            let mut other_list: Vec<String> = Vec::new();
            if other_account_str.trim().eq_ignore_ascii_case("all") {
                other_is_all = true;
                other_list = managed_accounts.clone();
            } else {
                for part in other_account_str.split(',') {
                    let clean = part.trim();
                    if !clean.is_empty()
                        && !other_list.iter().any(|a| a.eq_ignore_ascii_case(clean))
                    {
                        other_list.push(clean.to_string());
                    }
                }
            }
            if other_list.is_empty() {
                other_list.push("default".to_string());
            }

            if target_is_all || other_is_all {
                let overlapping: Vec<String> = if target_is_all && other_is_all {
                    managed_accounts.clone()
                } else if target_is_all {
                    other_list
                } else {
                    target_list.clone()
                };

                for acc in overlapping {
                    if !conflicts
                        .iter()
                        .any(|(a, id, _)| a.eq_ignore_ascii_case(&acc) && *id == other_id)
                    {
                        conflicts.push((acc, other_id, other_name.clone()));
                    }
                }
            } else {
                for t_acc in &target_list {
                    if other_list
                        .iter()
                        .any(|o_acc| o_acc.eq_ignore_ascii_case(t_acc))
                    {
                        if !conflicts
                            .iter()
                            .any(|(a, id, _)| a.eq_ignore_ascii_case(t_acc) && *id == other_id)
                        {
                            conflicts.push((t_acc.clone(), other_id, other_name.clone()));
                        }
                    }
                }
            }
        }

        Ok(conflicts)
    }

    pub fn update_campaign_status(&self, campaign_id: i64, status: &str, now: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE broadcast_campaigns SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status, now, campaign_id],
        )?;
        Ok(())
    }

    pub fn abort_campaign(&self, campaign_id: i64, now: i64) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        // 1. Update campaign status to aborted
        tx.execute(
            "UPDATE broadcast_campaigns SET status = 'aborted', updated_at = ?1 WHERE id = ?2",
            params![now, campaign_id],
        )?;

        // 2. Mark any active running or paused run as aborted with completed timestamp
        tx.execute(
            "UPDATE broadcast_campaign_runs 
             SET status = 'aborted', completed_at = ?1 
             WHERE campaign_id = ?2 AND status IN ('running', 'paused')",
            params![now, campaign_id],
        )?;

        // 3. Cancel all remaining queued or typing recipients in the queue
        tx.execute(
            "UPDATE broadcast_recipients 
             SET status = 'cancelled', error_reason = 'Cancelled - campaign aborted by user' 
             WHERE campaign_id = ?1 AND status IN ('queued', 'typing')",
            params![campaign_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn rerun_campaign(&self, campaign_id: i64, now: i64) -> Result<i64> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        // Complete any active run
        let _ = tx.execute(
            "UPDATE broadcast_campaign_runs SET status = 'completed', completed_at = ?1 WHERE campaign_id = ?2 AND status = 'running'",
            params![now, campaign_id],
        );

        let total_count: i64 = tx
            .query_row(
                "SELECT total_count FROM broadcast_campaigns WHERE id = ?1",
                params![campaign_id],
                |row| row.get(0),
            )
            .unwrap_or(0);

        let next_run: i64 = tx.query_row(
            "SELECT COALESCE(MAX(run_number), 0) + 1 FROM broadcast_campaign_runs WHERE campaign_id = ?1",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(1);

        tx.execute(
            "INSERT INTO broadcast_campaign_runs (
                campaign_id, run_number, status, total_count, sent_count, failed_count, started_at
            ) VALUES (?1, ?2, 'running', ?3, 0, 0, ?4)",
            params![campaign_id, next_run, total_count, now],
        )?;
        let run_id = tx.last_insert_rowid();

        tx.execute(
            "UPDATE broadcast_campaigns 
             SET status = 'running', sent_count = 0, failed_count = 0, updated_at = ?1 
             WHERE id = ?2",
            params![now, campaign_id],
        )?;

        tx.execute(
            "UPDATE broadcast_recipients 
             SET status = 'queued', error_reason = NULL, sent_at = NULL, outbound_stanza_id = NULL 
             WHERE campaign_id = ?1",
            params![campaign_id],
        )?;

        tx.commit()?;
        Ok(run_id)
    }

    pub fn create_or_get_active_run(
        &self,
        campaign_id: i64,
        total_count: i64,
        now: i64,
    ) -> Result<CampaignRun> {
        let conn = self.conn.lock().unwrap();
        let draft_or_running = conn.query_row(
            "SELECT id, campaign_id, run_number, status, total_count, sent_count, failed_count, started_at, completed_at
             FROM broadcast_campaign_runs
             WHERE campaign_id = ?1 AND status IN ('running', 'draft', 'paused')
             ORDER BY id DESC LIMIT 1",
            params![campaign_id],
            Self::map_run_row,
        ).optional()?;

        if let Some(mut run) = draft_or_running {
            if run.status == "draft" || run.status == "paused" {
                conn.execute(
                    "UPDATE broadcast_campaign_runs SET status = 'running', total_count = ?1, started_at = ?2 WHERE id = ?3",
                    params![total_count, now, run.id],
                )?;
                run.status = "running".to_string();
                run.total_count = total_count;
                run.started_at = now;
            }
            return Ok(run);
        }

        let next_run: i64 = conn.query_row(
            "SELECT COALESCE(MAX(run_number), 0) + 1 FROM broadcast_campaign_runs WHERE campaign_id = ?1",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(1);

        conn.execute(
            "INSERT INTO broadcast_campaign_runs (
                campaign_id, run_number, status, total_count, sent_count, failed_count, started_at
            ) VALUES (?1, ?2, 'running', ?3, 0, 0, ?4)",
            params![campaign_id, next_run, total_count, now],
        )?;

        let id = conn.last_insert_rowid();
        Ok(CampaignRun {
            id,
            campaign_id,
            run_number: next_run,
            status: "running".to_string(),
            total_count,
            sent_count: 0,
            failed_count: 0,
            started_at: now,
            completed_at: None,
        })
    }

    pub fn record_delivery_log(&self, log: &DeliveryLog) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        let existing: Option<(i64, String)> = if let (Some(rid), Some(rec_id)) =
            (log.run_id, log.recipient_id)
        {
            tx.query_row(
                    "SELECT id, status FROM broadcast_delivery_logs WHERE run_id = ?1 AND recipient_id = ?2 ORDER BY id DESC LIMIT 1",
                    params![rid, rec_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
        } else {
            None
        };

        if let Some((existing_id, prev_status)) = existing {
            tx.execute(
                "UPDATE broadcast_delivery_logs SET
                    status = ?1,
                    error_reason = ?2,
                    message_id = ?3,
                    sender_account = ?4,
                    timestamp = ?5
                 WHERE id = ?6",
                params![
                    log.status,
                    log.error_reason,
                    log.message_id,
                    log.sender_account,
                    log.timestamp,
                    existing_id,
                ],
            )?;

            if let Some(rid) = log.run_id {
                if prev_status != log.status {
                    if prev_status == "sent" && log.status != "sent" {
                        let _ = tx.execute(
                            "UPDATE broadcast_campaign_runs SET sent_count = MAX(0, sent_count - 1) WHERE id = ?1",
                            params![rid],
                        );
                    } else if prev_status == "failed" && log.status != "failed" {
                        let _ = tx.execute(
                            "UPDATE broadcast_campaign_runs SET failed_count = MAX(0, failed_count - 1) WHERE id = ?1",
                            params![rid],
                        );
                    }

                    if log.status == "sent" && prev_status != "sent" {
                        let _ = tx.execute(
                            "UPDATE broadcast_campaign_runs SET sent_count = sent_count + 1 WHERE id = ?1",
                            params![rid],
                        );
                    } else if log.status == "failed" && prev_status != "failed" {
                        let _ = tx.execute(
                            "UPDATE broadcast_campaign_runs SET failed_count = failed_count + 1 WHERE id = ?1",
                            params![rid],
                        );
                    }
                }
            }
        } else {
            tx.execute(
                "INSERT INTO broadcast_delivery_logs (
                    campaign_id, run_id, recipient_id, jid, phone_number, display_name, status, error_reason, message_id, sender_account, timestamp
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    log.campaign_id,
                    log.run_id,
                    log.recipient_id,
                    log.jid,
                    log.phone_number,
                    log.display_name,
                    log.status,
                    log.error_reason,
                    log.message_id,
                    log.sender_account,
                    log.timestamp
                ],
            )?;

            if let Some(rid) = log.run_id {
                if log.status == "sent" {
                    let _ = tx.execute(
                        "UPDATE broadcast_campaign_runs SET sent_count = sent_count + 1 WHERE id = ?1",
                        params![rid],
                    );
                } else if log.status == "failed" {
                    let _ = tx.execute(
                        "UPDATE broadcast_campaign_runs SET failed_count = failed_count + 1 WHERE id = ?1",
                        params![rid],
                    );
                }
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn complete_run(&self, run_id: i64, status: &str, now: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE broadcast_campaign_runs SET status = ?1, completed_at = ?2 WHERE id = ?3",
            params![status, now, run_id],
        )?;
        Ok(())
    }

    pub fn list_runs_for_campaign(&self, campaign_id: i64) -> Result<Vec<CampaignRun>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, campaign_id, run_number, status, total_count, sent_count, failed_count, started_at, completed_at
             FROM broadcast_campaign_runs
             WHERE campaign_id = ?1
             ORDER BY run_number DESC",
        )?;
        let rows = stmt.query_map(params![campaign_id], Self::map_run_row)?;
        let mut result = Vec::new();
        for r in rows {
            result.push(r?);
        }
        Ok(result)
    }
    pub fn get_run(&self, run_id: i64) -> Result<Option<CampaignRun>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, campaign_id, run_number, status, total_count, sent_count, failed_count, started_at, completed_at
             FROM broadcast_campaign_runs
             WHERE id = ?1",
            params![run_id],
            Self::map_run_row,
        ).optional().map_err(Into::into)
    }

    fn map_run_row(row: &rusqlite::Row) -> rusqlite::Result<CampaignRun> {
        Ok(CampaignRun {
            id: row.get(0)?,
            campaign_id: row.get(1)?,
            run_number: row.get(2)?,
            status: row.get(3)?,
            total_count: row.get(4)?,
            sent_count: row.get(5)?,
            failed_count: row.get(6)?,
            started_at: row.get(7)?,
            completed_at: row.get(8)?,
        })
    }

    pub fn list_logs_for_run(
        &self,
        run_id: i64,
        query: Option<&str>,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DeliveryLog>> {
        let conn = self.conn.lock().unwrap();
        let mut sql = "SELECT id, campaign_id, run_id, recipient_id, jid, phone_number, display_name, status, error_reason, message_id, sender_account, timestamp
             FROM broadcast_delivery_logs
             WHERE run_id = ?1".to_string();

        let mut params: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(run_id)];

        if let Some(st) = status.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            params.push(Box::new(st.to_lowercase()));
            sql.push_str(&format!(" AND lower(status) = ?{}", params.len()));
        }

        if let Some(q) = query.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let pattern = format!("%{}%", q.to_lowercase());
            params.push(Box::new(pattern));
            let idx = params.len();
            sql.push_str(&format!(
                " AND (lower(display_name) LIKE ?{0} OR phone_number LIKE ?{0} OR jid LIKE ?{0})",
                idx
            ));
        }

        params.push(Box::new(limit as i64));
        sql.push_str(&format!(
            " ORDER BY timestamp DESC, id DESC LIMIT ?{}",
            params.len()
        ));

        let mut stmt = conn.prepare(&sql)?;
        let rusqlite_params = params
            .iter()
            .map(|p| &**p as &dyn rusqlite::ToSql)
            .collect::<Vec<_>>();
        let rows = stmt.query_map(rusqlite_params.as_slice(), Self::map_delivery_log_row)?;
        let mut result = Vec::new();
        for r in rows {
            result.push(r?);
        }
        Ok(result)
    }

    pub fn list_logs_for_campaign(
        &self,
        campaign_id: i64,
        query: Option<&str>,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DeliveryLog>> {
        let conn = self.conn.lock().unwrap();
        let mut sql = "SELECT id, campaign_id, run_id, recipient_id, jid, phone_number, display_name, status, error_reason, message_id, sender_account, timestamp
             FROM broadcast_delivery_logs
             WHERE campaign_id = ?1".to_string();

        let mut params: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(campaign_id)];

        if let Some(st) = status.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            params.push(Box::new(st.to_lowercase()));
            sql.push_str(&format!(" AND lower(status) = ?{}", params.len()));
        }

        if let Some(q) = query.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let pattern = format!("%{}%", q.to_lowercase());
            params.push(Box::new(pattern));
            let idx = params.len();
            sql.push_str(&format!(
                " AND (lower(display_name) LIKE ?{0} OR phone_number LIKE ?{0} OR jid LIKE ?{0})",
                idx
            ));
        }

        params.push(Box::new(limit as i64));
        sql.push_str(&format!(
            " ORDER BY timestamp DESC, id DESC LIMIT ?{}",
            params.len()
        ));

        let mut stmt = conn.prepare(&sql)?;
        let rusqlite_params = params
            .iter()
            .map(|p| &**p as &dyn rusqlite::ToSql)
            .collect::<Vec<_>>();
        let rows = stmt.query_map(rusqlite_params.as_slice(), Self::map_delivery_log_row)?;
        let mut result = Vec::new();
        for r in rows {
            result.push(r?);
        }
        Ok(result)
    }

    fn map_delivery_log_row(row: &rusqlite::Row) -> rusqlite::Result<DeliveryLog> {
        Ok(DeliveryLog {
            id: row.get(0)?,
            campaign_id: row.get(1)?,
            run_id: row.get(2)?,
            recipient_id: row.get(3)?,
            jid: row.get(4)?,
            phone_number: row.get(5)?,
            display_name: row.get(6)?,
            status: row.get(7)?,
            error_reason: row.get(8)?,
            message_id: row.get(9)?,
            sender_account: row.get(10)?,
            timestamp: row.get(11)?,
        })
    }

    pub fn update_campaign_template(
        &self,
        campaign_id: i64,
        template_body: &str,
        now: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE broadcast_campaigns SET template_body = ?1, updated_at = ?2 WHERE id = ?3",
            params![template_body, now, campaign_id],
        )?;
        Ok(())
    }

    pub fn update_campaign_attachment(
        &self,
        campaign_id: i64,
        attachment_path: Option<&str>,
        now: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE broadcast_campaigns SET attachment_path = ?1, updated_at = ?2 WHERE id = ?3",
            params![attachment_path, now, campaign_id],
        )?;
        Ok(())
    }

    pub fn rename_campaign(&self, campaign_id: i64, new_name: &str, now: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE broadcast_campaigns SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![new_name, now, campaign_id],
        )?;
        Ok(())
    }

    pub fn update_campaign_delay_range(
        &self,
        campaign_id: i64,
        min_delay_secs: u32,
        max_delay_secs: u32,
        now: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE broadcast_campaigns SET min_delay_secs = ?1, max_delay_secs = ?2, updated_at = ?3 WHERE id = ?4",
            params![min_delay_secs, max_delay_secs, now, campaign_id],
        )?;
        Ok(())
    }

    pub fn update_campaign_account_id(
        &self,
        campaign_id: i64,
        new_account_id: &str,
        now: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE broadcast_campaigns SET account_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![new_account_id, now, campaign_id],
        )?;
        Ok(())
    }

    pub fn delete_recipients(&self, campaign_id: i64, recipient_ids: &[i64]) -> Result<usize> {
        if recipient_ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut deleted = 0;
        for id in recipient_ids {
            deleted += tx.execute(
                "DELETE FROM broadcast_recipients WHERE id = ?1 AND campaign_id = ?2",
                params![id, campaign_id],
            )?;
        }
        let total_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1",
            params![campaign_id],
            |row| row.get(0),
        )?;
        let sent_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1 AND status = 'sent'",
            params![campaign_id],
            |row| row.get(0),
        )?;
        let failed_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1 AND status = 'failed'",
            params![campaign_id],
            |row| row.get(0),
        )?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        tx.execute(
            "UPDATE broadcast_campaigns SET total_count = ?1, sent_count = ?2, failed_count = ?3, updated_at = ?4 WHERE id = ?5",
            params![total_count, sent_count, failed_count, now, campaign_id],
        )?;
        tx.commit()?;
        Ok(deleted)
    }

    pub fn delete_campaign(&self, campaign_id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM broadcast_campaigns WHERE id = ?1",
            params![campaign_id],
        )?;
        Ok(())
    }

    pub fn next_runnable_recipient(
        &self,
        campaign_id: i64,
        now: i64,
    ) -> Result<Option<BroadcastRecipient>> {
        let conn = self.conn.lock().unwrap();

        let mut stmt = conn.prepare(&format!(
            "SELECT {RECIPIENT_COLUMNS} FROM broadcast_recipients
             WHERE campaign_id = ?1 AND status = 'queued' AND (scheduled_at IS NULL OR scheduled_at <= ?2)
             ORDER BY id ASC LIMIT 1"
        ))?;

        stmt.query_row(params![campaign_id, now], Self::map_recipient_row)
            .optional()
            .map_err(Into::into)
    }

    pub fn claim_next_recipient(
        &self,
        campaign_id: i64,
        account_id: &str,
        now: i64,
    ) -> Result<Option<BroadcastRecipient>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        // 1. Strict Sender Mutual Exclusion: An account can only simulate typing and send to ONE recipient at a time.
        // If this account holds an in-flight recipient in 'typing' across any campaign, refuse to claim another!
        let is_account_typing: bool = tx
            .query_row(
                "SELECT COUNT(*) > 0 FROM broadcast_recipients 
                 WHERE status = 'typing' AND (claimed_by = ?1 OR claimed_by IS NULL)",
                params![account_id],
                |row| row.get(0),
            )
            .unwrap_or(false);

        if is_account_typing {
            return Ok(None);
        }

        let mut recipient_opt = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {RECIPIENT_COLUMNS} FROM broadcast_recipients
                 WHERE campaign_id = ?1 AND status = 'queued' AND (scheduled_at IS NULL OR scheduled_at <= ?2)
                 ORDER BY id ASC LIMIT 1"
            ))?;

            stmt.query_row(params![campaign_id, now], Self::map_recipient_row)
                .optional()?
        };

        if let Some(ref mut r) = recipient_opt {
            let stanza_id = r.outbound_stanza_id.clone().unwrap_or_else(|| {
                let rnd: u64 = rand::random();
                format!("3EB0{:018X}", rnd)
            });

            tx.execute(
                "UPDATE broadcast_recipients 
                 SET status = 'typing', claimed_at = ?1, claimed_by = ?2, outbound_stanza_id = ?3 
                 WHERE id = ?4",
                params![now, account_id, stanza_id, r.id],
            )?;

            r.status = "typing".to_string();
            r.claimed_at = Some(now);
            r.outbound_stanza_id = Some(stanza_id);
        }

        tx.commit()?;
        Ok(recipient_opt)
    }

    pub fn recover_stale_leases(
        &self,
        campaign_id: i64,
        timeout_secs: i64,
        now: i64,
    ) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let affected = conn.execute(
            "UPDATE broadcast_recipients 
             SET status = 'queued', 
                 error_reason = 'Worker lease expired; auto-requeued', 
                 claimed_at = NULL,
                 claimed_by = NULL 
             WHERE campaign_id = ?1 
               AND status = 'typing' 
               AND (?2 - claimed_at > ?3)",
            params![campaign_id, now, timeout_secs],
        )?;
        Ok(affected)
    }

    pub fn get_account_sent_count_24h(&self, account_id: &str, now: i64) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn.query_row(
            "SELECT count(*) 
             FROM broadcast_delivery_logs 
             WHERE sender_account = ?1 AND status = 'sent' AND timestamp > (?2 - 86400)",
            params![account_id, now],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    pub fn get_account_consecutive_errors(&self, account_id: &str) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT status 
             FROM broadcast_delivery_logs 
             WHERE sender_account = ?1 
             ORDER BY timestamp DESC, id DESC 
             LIMIT 5",
        )?;
        let rows = stmt.query_map(params![account_id], |row| row.get::<_, String>(0))?;
        let mut consecutive_fails = 0;
        for r in rows {
            if r.as_deref() == Ok("failed") {
                consecutive_fails += 1;
            } else {
                break;
            }
        }
        Ok(consecutive_fails)
    }
    pub fn reset_account_circuit_breaker(&self, account_id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE broadcast_delivery_logs SET status = 'failed_acknowledged' WHERE sender_account = ?1 AND status = 'failed'",
            params![account_id],
        );
        Ok(())
    }

    pub fn wal_checkpoint(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);")?;
        Ok(())
    }

    pub fn vacuum_into(&self, backup_path: &Path) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let path_str = backup_path.to_string_lossy();
        conn.execute("VACUUM INTO ?1", params![path_str])?;
        Ok(())
    }
    pub fn record_recipient_retry(
        &self,
        recipient_id: i64,
        next_retry_count: u32,
        delay_secs: u64,
        error_reason: &str,
        now: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let scheduled_at = now + delay_secs as i64;
        conn.execute(
            "UPDATE broadcast_recipients 
             SET status = 'queued', retry_count = ?1, scheduled_at = ?2, error_reason = ?3, claimed_at = NULL, claimed_by = NULL 
             WHERE id = ?4",
            params![next_retry_count, scheduled_at, error_reason, recipient_id],
        )?;
        Ok(())
    }

    pub fn retry_failed_recipients(&self, campaign_id: i64, now: i64) -> Result<i64> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        let failed_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1 AND status = 'failed'",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(0);

        if failed_count == 0 {
            return Err(anyhow::anyhow!(
                "No failed recipients to retry for campaign #{}",
                campaign_id
            ));
        }

        let _ = tx.execute(
            "UPDATE broadcast_campaign_runs SET status = 'completed', completed_at = ?1 WHERE campaign_id = ?2 AND status = 'running'",
            params![now, campaign_id],
        );

        let next_run: i64 = tx.query_row(
            "SELECT COALESCE(MAX(run_number), 0) + 1 FROM broadcast_campaign_runs WHERE campaign_id = ?1",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(1);

        tx.execute(
            "INSERT INTO broadcast_campaign_runs (
                campaign_id, run_number, status, total_count, sent_count, failed_count, started_at
            ) VALUES (?1, ?2, 'running', ?3, 0, 0, ?4)",
            params![campaign_id, next_run, failed_count, now],
        )?;
        let run_id = tx.last_insert_rowid();

        tx.execute(
            "UPDATE broadcast_campaigns 
             SET status = 'running', failed_count = failed_count - ?1, updated_at = ?2 
             WHERE id = ?3",
            params![failed_count, now, campaign_id],
        )?;

        tx.execute(
            "UPDATE broadcast_recipients 
             SET status = 'queued', error_reason = NULL, retry_count = 0, scheduled_at = NULL, sent_at = NULL, outbound_stanza_id = NULL 
             WHERE campaign_id = ?1 AND status = 'failed'",
            params![campaign_id],
        )?;

        tx.commit()?;
        Ok(run_id)
    }

    pub fn retry_aborted_recipients(&self, campaign_id: i64, now: i64) -> Result<i64> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        let aborted_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1 AND status IN ('cancelled', 'aborted')",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(0);

        if aborted_count == 0 {
            return Err(anyhow::anyhow!(
                "No aborted/cancelled recipients to resend for campaign #{}",
                campaign_id
            ));
        }

        let _ = tx.execute(
            "UPDATE broadcast_campaign_runs SET status = 'aborted', completed_at = ?1 WHERE campaign_id = ?2 AND status IN ('running', 'paused')",
            params![now, campaign_id],
        );

        let next_run: i64 = tx.query_row(
            "SELECT COALESCE(MAX(run_number), 0) + 1 FROM broadcast_campaign_runs WHERE campaign_id = ?1",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(1);

        tx.execute(
            "INSERT INTO broadcast_campaign_runs (
                campaign_id, run_number, status, total_count, sent_count, failed_count, started_at
            ) VALUES (?1, ?2, 'running', ?3, 0, 0, ?4)",
            params![campaign_id, next_run, aborted_count, now],
        )?;
        let run_id = tx.last_insert_rowid();

        tx.execute(
            "UPDATE broadcast_campaigns 
             SET status = 'running', updated_at = ?1 
             WHERE id = ?2",
            params![now, campaign_id],
        )?;

        tx.execute(
            "UPDATE broadcast_recipients 
             SET status = 'queued', error_reason = NULL, retry_count = 0, scheduled_at = NULL, sent_at = NULL, outbound_stanza_id = NULL 
             WHERE campaign_id = ?1 AND status IN ('cancelled', 'aborted')",
            params![campaign_id],
        )?;

        tx.commit()?;
        Ok(run_id)
    }

    /// Starts a run that sends only to the campaign's new recipients (`is_new`), leaving every
    /// other recipient's result as it is. Only a finished campaign (completed, failed or
    /// aborted) qualifies: starting or resuming any other one already sends every queued
    /// recipient.
    pub fn send_to_new_recipients(&self, campaign_id: i64, now: i64) -> Result<i64> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        let status: Option<String> = tx
            .query_row(
                "SELECT status FROM broadcast_campaigns WHERE id = ?1",
                params![campaign_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(status) = status else {
            return Err(campaign_not_found(campaign_id));
        };
        if !matches!(status.as_str(), "completed" | "failed" | "aborted") {
            return Err(ArchiveError::Invalid(format!(
                "Campaign #{campaign_id} is {status}: sending to new recipients only works on a completed, failed or aborted campaign"
            ))
            .into());
        }

        let new_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1 AND is_new = 1",
            params![campaign_id],
            |row| row.get(0),
        )?;
        if new_count == 0 {
            return Err(ArchiveError::Invalid(format!(
                "Campaign #{campaign_id} has no new recipients to send to"
            ))
            .into());
        }

        let next_run: i64 = tx.query_row(
            "SELECT COALESCE(MAX(run_number), 0) + 1 FROM broadcast_campaign_runs WHERE campaign_id = ?1",
            params![campaign_id],
            |row| row.get(0),
        )?;
        tx.execute(
            "INSERT INTO broadcast_campaign_runs (
                campaign_id, run_number, status, total_count, sent_count, failed_count, started_at
            ) VALUES (?1, ?2, 'running', ?3, 0, 0, ?4)",
            params![campaign_id, next_run, new_count, now],
        )?;
        let run_id = tx.last_insert_rowid();

        tx.execute(
            "UPDATE broadcast_campaigns SET status = 'running', updated_at = ?1 WHERE id = ?2",
            params![now, campaign_id],
        )?;
        tx.execute(
            "UPDATE broadcast_recipients
             SET status = 'queued', error_reason = NULL, retry_count = 0, scheduled_at = NULL,
                 sent_at = NULL, outbound_stanza_id = NULL, claimed_at = NULL, claimed_by = NULL
             WHERE campaign_id = ?1 AND is_new = 1",
            params![campaign_id],
        )?;

        tx.commit()?;
        Ok(run_id)
    }

    pub fn requeue_recipient(&self, campaign_id: i64, recipient_id: i64, now: i64) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        tx.execute(
            "UPDATE broadcast_recipients 
             SET status = 'queued', error_reason = NULL, retry_count = 0, scheduled_at = NULL, sent_at = NULL, outbound_stanza_id = NULL 
             WHERE id = ?1 AND campaign_id = ?2",
            params![recipient_id, campaign_id],
        )?;

        tx.execute(
            "UPDATE broadcast_campaigns SET status = 'running', updated_at = ?1 WHERE id = ?2",
            params![now, campaign_id],
        )?;

        let has_active_run: bool = tx.query_row(
            "SELECT COUNT(*) > 0 FROM broadcast_campaign_runs WHERE campaign_id = ?1 AND status = 'running'",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(false);

        if !has_active_run {
            let next_run: i64 = tx.query_row(
                "SELECT COALESCE(MAX(run_number), 0) + 1 FROM broadcast_campaign_runs WHERE campaign_id = ?1",
                params![campaign_id],
                |row| row.get(0),
            ).unwrap_or(1);

            tx.execute(
                "INSERT INTO broadcast_campaign_runs (
                    campaign_id, run_number, status, total_count, sent_count, failed_count, started_at
                ) VALUES (?1, ?2, 'running', 1, 0, 0, ?3)",
                params![campaign_id, next_run, now],
            )?;
        }

        tx.commit()?;
        Ok(())
    }
    pub fn has_pending_recipients(&self, campaign_id: i64) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1 AND status IN ('queued', 'typing')",
            params![campaign_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn update_recipient_status(
        &self,
        recipient_id: i64,
        status: &str,
        error_reason: Option<&str>,
        sent_at: Option<i64>,
    ) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        tx.execute(
            "UPDATE broadcast_recipients 
             SET status = ?1, error_reason = ?2, sent_at = ?3, claimed_at = NULL, claimed_by = NULL,
                 is_new = CASE WHEN ?1 IN ('sent', 'failed') THEN 0 ELSE is_new END
             WHERE id = ?4",
            params![status, error_reason, sent_at, recipient_id],
        )?;

        let campaign_id: i64 = tx.query_row(
            "SELECT campaign_id FROM broadcast_recipients WHERE id = ?1",
            params![recipient_id],
            |row| row.get(0),
        )?;

        let sent_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1 AND status = 'sent'",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(0);

        let failed_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1 AND status = 'failed'",
            params![campaign_id],
            |row| row.get(0),
        ).unwrap_or(0);

        let total_count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM broadcast_recipients WHERE campaign_id = ?1",
                params![campaign_id],
                |row| row.get(0),
            )
            .unwrap_or(0);

        let update_time = sent_at.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64
        });

        tx.execute(
            "UPDATE broadcast_campaigns 
             SET total_count = ?1, sent_count = ?2, failed_count = ?3, updated_at = ?4 
             WHERE id = ?5",
            params![
                total_count,
                sent_count,
                failed_count,
                update_time,
                campaign_id
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn promote_due_scheduled_campaigns(&self, now: i64) -> Result<Vec<i64>> {
        let mut conn = self.conn.lock().unwrap();
        let due_campaigns: Vec<(i64, String, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, account_id, name FROM broadcast_campaigns 
                 WHERE status = 'scheduled' AND scheduled_at IS NOT NULL AND scheduled_at <= ?1
                 ORDER BY scheduled_at ASC, id ASC",
            )?;
            stmt.query_map(params![now], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        if due_campaigns.is_empty() {
            return Ok(Vec::new());
        }

        let mut active_running: Vec<(i64, String, String)> = {
            let mut running_stmt = conn.prepare(
                "SELECT id, account_id, name FROM broadcast_campaigns WHERE status = 'running'",
            )?;
            running_stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut managed_accounts: Vec<String> = {
            let mut managed_accounts_stmt =
                conn.prepare("SELECT account_id FROM managed_accounts ORDER BY created_at ASC")?;
            managed_accounts_stmt
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap_or_default()
        };
        if managed_accounts.is_empty() {
            managed_accounts.push("default".to_string());
        }

        let mut promoted_ids = Vec::new();
        let tx = conn.transaction()?;

        for (id, account_id_str, name) in due_campaigns {
            let target_is_all = account_id_str.trim().eq_ignore_ascii_case("all");
            let mut target_accounts: Vec<String> = if target_is_all {
                managed_accounts.clone()
            } else {
                account_id_str
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            };
            if target_accounts.is_empty() {
                target_accounts.push("default".to_string());
            }

            let mut has_conflict = false;
            for (r_id, r_acc_str, r_name) in &active_running {
                let r_is_all = r_acc_str.trim().eq_ignore_ascii_case("all");
                let mut r_accounts: Vec<String> = if r_is_all {
                    managed_accounts.clone()
                } else {
                    r_acc_str
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                };
                if r_accounts.is_empty() {
                    r_accounts.push("default".to_string());
                }

                if target_is_all || r_is_all {
                    let conflict_acc = if target_is_all && r_is_all {
                        managed_accounts
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "default".to_string())
                    } else if target_is_all {
                        r_accounts
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "default".to_string())
                    } else {
                        target_accounts
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "default".to_string())
                    };
                    warn!(
                        "Scheduled campaign #{} ('{}') deferred: sender account '{}' is currently active in campaign #{} ('{}')",
                        id, name, conflict_acc, r_id, r_name
                    );
                    has_conflict = true;
                    break;
                } else {
                    if let Some(matched_acc) = target_accounts
                        .iter()
                        .find(|t| r_accounts.iter().any(|r| r.eq_ignore_ascii_case(t)))
                    {
                        warn!(
                            "Scheduled campaign #{} ('{}') deferred: sender account '{}' is currently active in campaign #{} ('{}')",
                            id, name, matched_acc, r_id, r_name
                        );
                        has_conflict = true;
                        break;
                    }
                }
            }

            if has_conflict {
                continue;
            }

            tx.execute(
                "UPDATE broadcast_campaigns SET status = 'running', updated_at = ?1 WHERE id = ?2",
                params![now, id],
            )?;
            promoted_ids.push(id);
            active_running.push((id, account_id_str, name));
        }

        tx.commit()?;
        Ok(promoted_ids)
    }

    pub fn list_recipients_for_campaign(
        &self,
        campaign_id: i64,
        query: Option<&str>,
        status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<BroadcastRecipient>> {
        let conn = self.conn.lock().unwrap();
        let mut sql =
            format!("SELECT {RECIPIENT_COLUMNS} FROM broadcast_recipients WHERE campaign_id = ?1");

        let mut params: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(campaign_id)];

        // `new` is not a delivery status: it selects the recipients flagged `is_new`.
        match status
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
        {
            Some(st) if st == "new" => sql.push_str(" AND is_new = 1"),
            Some(st) => {
                params.push(Box::new(st));
                sql.push_str(&format!(" AND lower(status) = ?{}", params.len()));
            }
            None => {}
        }

        if let Some(q) = query.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let pattern = format!("%{}%", q.to_lowercase());
            params.push(Box::new(pattern));
            let idx = params.len();
            sql.push_str(&format!(
                " AND (lower(display_name) LIKE ?{0} OR phone_number LIKE ?{0} OR jid LIKE ?{0})",
                idx
            ));
        }

        params.push(Box::new(limit as i64));
        let limit_idx = params.len();
        params.push(Box::new(offset as i64));
        let offset_idx = params.len();

        sql.push_str(&format!(
            " ORDER BY id ASC LIMIT ?{} OFFSET ?{}",
            limit_idx, offset_idx
        ));

        let mut stmt = conn.prepare(&sql)?;
        let rusqlite_params = params
            .iter()
            .map(|p| &**p as &dyn rusqlite::ToSql)
            .collect::<Vec<_>>();
        let rows = stmt.query_map(rusqlite_params.as_slice(), Self::map_recipient_row)?;

        let mut recipients = Vec::new();
        for r in rows {
            recipients.push(r?);
        }
        Ok(recipients)
    }

    pub fn upsert_contact(&self, contact: &Contact) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO contacts (id, full_name, first_name, push_name, phone_number, is_custom_name, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)
             ON CONFLICT(id) DO UPDATE SET
                full_name = CASE WHEN contacts.is_custom_name = 1 THEN contacts.full_name ELSE coalesce(excluded.full_name, contacts.full_name) END,
                first_name = CASE WHEN contacts.is_custom_name = 1 THEN contacts.first_name ELSE coalesce(excluded.first_name, contacts.first_name) END,
                push_name = coalesce(excluded.push_name, contacts.push_name),
                phone_number = coalesce(excluded.phone_number, contacts.phone_number),
                updated_at = excluded.updated_at",
            params![
                contact.id,
                contact.full_name,
                contact.first_name,
                contact.push_name,
                contact.phone_number,
                contact.updated_at,
            ],
        )?;
        Ok(())
    }

    /// Deletes contacts (by contact id / JID or phone number) with their account links; group
    /// memberships go with them (`ON DELETE CASCADE`). Campaign recipients are kept.
    pub fn delete_contacts(&self, contact_refs: &[String]) -> Result<ContactDeletion> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut deletion = ContactDeletion::default();
        // Resolve every reference first, so a contact listed twice (JID and phone) is not
        // reported as unresolved after its first deletion.
        let mut ids = Vec::new();
        for contact_ref in contact_refs {
            match resolve_contact_ref(&tx, contact_ref, None)? {
                Some(id) if !ids.contains(&id) => ids.push(id),
                Some(_) => {}
                None => deletion.unresolved.push(contact_ref.clone()),
            }
        }
        {
            let mut unlink =
                tx.prepare_cached("DELETE FROM account_contacts WHERE contact_id = ?1")?;
            let mut delete = tx.prepare_cached("DELETE FROM contacts WHERE id = ?1")?;
            for id in &ids {
                unlink.execute(params![id])?;
                deletion.deleted += delete.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(deletion)
    }

    pub fn get_managed_accounts(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT account_id FROM managed_accounts ORDER BY created_at ASC")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        let mut accounts = Vec::new();
        for r in rows {
            accounts.push(r?);
        }
        Ok(accounts)
    }

    pub fn add_managed_account(&self, account_id: &str, now: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO managed_accounts (account_id, created_at) VALUES (?1, ?2)",
            params![account_id, now],
        )?;
        Ok(())
    }

    /// Days of history the phone is asked for when the account's number is linked; `None`
    /// when not set (the engine's default) or the account is not managed.
    pub fn link_history_days(&self, account_id: &str) -> Result<Option<u32>> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT link_history_days FROM managed_accounts WHERE account_id = ?1",
                params![account_id],
                |row| row.get::<_, Option<u32>>(0),
            )
            .optional()?
            .flatten())
    }

    /// Sets the days of history asked for at linking; `false` when the account is not managed.
    pub fn set_link_history_days(&self, account_id: &str, days: u32) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE managed_accounts SET link_history_days = ?2 WHERE account_id = ?1",
            params![account_id, days],
        )?;
        Ok(changed > 0)
    }

    pub fn remove_managed_account(&self, account_id: &str) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM managed_accounts WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM account_contacts WHERE account_id = ?1",
            params![account_id],
        )?;
        // Participants go with their group chats (ON DELETE CASCADE).
        tx.execute(
            "DELETE FROM wa_group_chats WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM wa_personal_chats WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM chat_messages WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM chat_message_receipts WHERE account_id = ?1",
            params![account_id],
        )?;
        // Chat-message tables keyed by account: waiting second messages and changes, removal
        // tombstones, and cached media to delete (the account folder goes with the account).
        for table in [
            "chat_message_pending_children",
            "chat_message_pending_changes",
            "chat_message_removals",
            "chat_media_purges",
            "wa_full_history_syncs",
            "wa_history_sync_runs",
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE account_id = ?1"),
                params![account_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The campaign, as `(id, name)`, that is sending from the account: a running one with the
    /// account in its sender pool, or a paused one whose last message is still going out.
    pub fn campaign_sending_from(&self, account_id: &str) -> Result<Option<(i64, String)>> {
        // No campaign has id 0, so none is left out.
        let running = self.get_conflicting_running_senders(0, &[account_id.to_string()])?;
        if let Some((_, id, name)) = running.into_iter().next() {
            return Ok(Some((id, name)));
        }
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT c.id, c.name FROM broadcast_recipients r
                 JOIN broadcast_campaigns c ON c.id = r.campaign_id
                 WHERE r.status = 'typing' AND r.claimed_by = ?1 LIMIT 1",
                params![account_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// The phone numbers the account's own stored messages were sent from.
    pub fn own_numbers(&self, account_id: &str) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT replace(sender_jid, '@s.whatsapp.net', '') FROM chat_messages
             WHERE account_id = ?1 AND from_me = 1 AND sender_jid LIKE '%@s.whatsapp.net'",
        )?;
        let numbers = stmt.query_map(params![account_id], |row| row.get(0))?;
        Ok(numbers.collect::<rusqlite::Result<_>>()?)
    }

    pub fn rename_managed_account(&self, old_id: &str, new_id: &str) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        tx.execute(
            "UPDATE managed_accounts SET account_id = ?1 WHERE account_id = ?2",
            params![new_id, old_id],
        )?;

        // A campaign lists its sender accounts separated by commas.
        let sender_lists = tx
            .prepare(
                "SELECT id, account_id FROM broadcast_campaigns WHERE instr(account_id, ?1) > 0",
            )?
            .query_map(params![old_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (campaign_id, senders) in sender_lists {
            if senders.split(',').all(|sender| sender.trim() != old_id) {
                continue;
            }
            let renamed = senders
                .split(',')
                .map(str::trim)
                .map(|sender| if sender == old_id { new_id } else { sender })
                .collect::<Vec<_>>()
                .join(", ");
            tx.execute(
                "UPDATE broadcast_campaigns SET account_id = ?1 WHERE id = ?2",
                params![renamed, campaign_id],
            )?;
        }

        tx.execute(
            "UPDATE account_contacts SET account_id = ?1 WHERE account_id = ?2",
            params![new_id, old_id],
        )?;

        // Participants follow their group chats (ON UPDATE CASCADE).
        tx.execute(
            "UPDATE wa_group_chats SET account_id = ?1 WHERE account_id = ?2",
            params![new_id, old_id],
        )?;

        tx.execute(
            "UPDATE wa_personal_chats SET account_id = ?1 WHERE account_id = ?2",
            params![new_id, old_id],
        )?;

        tx.execute(
            "UPDATE chat_messages SET account_id = ?1 WHERE account_id = ?2",
            params![new_id, old_id],
        )?;

        tx.execute(
            "UPDATE chat_message_receipts SET account_id = ?1 WHERE account_id = ?2",
            params![new_id, old_id],
        )?;

        for table in [
            "chat_message_pending_children",
            "chat_message_pending_changes",
            "chat_message_removals",
            "chat_media_purges",
            "wa_full_history_syncs",
            "wa_history_sync_runs",
        ] {
            tx.execute(
                &format!("UPDATE {table} SET account_id = ?1 WHERE account_id = ?2"),
                params![new_id, old_id],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    pub fn sync_account_contacts(&self, account_id: &str, session_db_path: &Path) -> Result<usize> {
        if !session_db_path.exists() {
            return Ok(0);
        }
        let uri = format!(
            "file:{}?mode=ro&immutable=1",
            session_db_path.to_string_lossy().replace('\\', "/")
        );
        let src_conn = match rusqlite::Connection::open_with_flags(
            &uri,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        ) {
            Ok(c) => c,
            Err(e) => {
                warn!("Could not open session db at {:?}: {}", session_db_path, e);
                return Ok(0);
            }
        };

        let mut stmt = match src_conn
            .prepare("SELECT DISTINCT phone_number FROM lid_pn_mapping WHERE phone_number != ''")
        {
            Ok(s) => s,
            Err(_) => return Ok(0),
        };
        let pns = match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(rows) => rows.filter_map(std::result::Result::ok).collect::<Vec<_>>(),
            Err(_) => return Ok(0),
        };

        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;

        let mut inserted = 0;
        {
            let mut stmt_contacts = tx.prepare_cached(
                "INSERT OR IGNORE INTO contacts (id, phone_number, full_name, first_name, push_name, updated_at) VALUES (?1, ?2, ?2, ?2, NULL, ?3)"
            )?;
            let mut stmt_acc = tx.prepare_cached(
                "INSERT OR IGNORE INTO account_contacts (account_id, contact_id, phone_number) VALUES (?1, ?2, ?3)"
            )?;

            for pn in pns {
                let jid = format!("{}@s.whatsapp.net", pn);
                let formatted_phone = if pn.starts_with('+') {
                    pn
                } else {
                    format!("+{}", pn)
                };
                let _ = stmt_contacts.execute(params![jid, formatted_phone, now]);
                inserted += stmt_acc.execute(params![account_id, jid, formatted_phone])?;
            }
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Lists contacts newest first, optionally narrowed to one account, a search query, and/or
    /// a contact group. Every returned contact carries its `groups`.
    pub fn list_contacts(
        &self,
        account_id: Option<&str>,
        query: Option<&str>,
        group_id: Option<i64>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Contact>> {
        let conn = self.conn.lock().unwrap();
        let (filter_sql, mut values) = contact_filter_sql(account_id, query, group_id);
        values.push(rusqlite::types::Value::Integer(limit as i64));
        values.push(rusqlite::types::Value::Integer(offset as i64));
        let sql = format!(
            "SELECT {CONTACT_COLUMNS} {filter_sql} ORDER BY c.updated_at DESC LIMIT ?{} OFFSET ?{}",
            values.len() - 1,
            values.len()
        );
        let mut contacts = conn
            .prepare(&sql)?
            .query_map(rusqlite::params_from_iter(values), Self::map_contact_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        attach_contact_groups(&conn, &mut contacts)?;
        Ok(contacts)
    }

    pub fn get_contacts_count(
        &self,
        account_id: Option<&str>,
        query: Option<&str>,
        group_id: Option<i64>,
    ) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let (filter_sql, values) = contact_filter_sql(account_id, query, group_id);
        let count: i64 = conn.query_row(
            &format!("SELECT count(*) {filter_sql}"),
            rusqlite::params_from_iter(values),
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    /// Contacts linked to each account, as `(account_id, count)` sorted by account id. Matches
    /// `get_contacts_count(Some(account_id), None, None)` for every account.
    pub fn contact_counts_by_account(&self) -> Result<Vec<(String, usize)>> {
        let conn = self.conn.lock().unwrap();
        let counts = conn
            .prepare(
                "SELECT ac.account_id, count(*) FROM account_contacts ac
                 JOIN contacts c ON c.id = ac.contact_id
                 GROUP BY ac.account_id ORDER BY ac.account_id",
            )?
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(counts)
    }

    fn map_contact_row(row: &rusqlite::Row) -> rusqlite::Result<Contact> {
        Ok(Contact {
            id: row.get(0)?,
            full_name: row.get(1)?,
            first_name: row.get(2)?,
            push_name: row.get(3)?,
            phone_number: row.get(4)?,
            avatar_url: row.get(5)?,
            updated_at: row.get(6)?,
            groups: Vec::new(),
        })
    }

    pub fn get_contact_avatar(&self, jid: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT avatar_url FROM contacts WHERE id = ?1 AND avatar_url IS NOT NULL")?;
        stmt.query_row(params![jid], |row| row.get(0))
            .optional()
            .map_err(Into::into)
    }

    pub fn update_contact_avatar(&self, jid: &str, avatar_url: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE contacts SET avatar_url = ?1 WHERE id = ?2",
            params![avatar_url, jid],
        )?;
        Ok(())
    }

    pub fn get_contact(&self, jid_or_phone: &str) -> Result<Option<Contact>> {
        let conn = self.conn.lock().unwrap();
        let target = jid_or_phone.trim();
        let contact = conn
            .prepare(&format!(
                "SELECT {CONTACT_COLUMNS} FROM contacts c
                 WHERE c.id = ?1 OR c.phone_number = ?1 LIMIT 1"
            ))?
            .query_row(params![target], Self::map_contact_row)
            .optional()?;
        let Some(contact) = contact else {
            return Ok(None);
        };
        let mut contacts = [contact];
        attach_contact_groups(&conn, &mut contacts)?;
        let [contact] = contacts;
        Ok(Some(contact))
    }

    pub fn update_contact_name(&self, jid_or_phone: &str, name: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let target = jid_or_phone.trim();
        let trimmed_name = name.trim();
        let (full_name, first_name) = if trimmed_name.is_empty() {
            (None, None)
        } else {
            (Some(trimmed_name), trimmed_name.split_whitespace().next())
        };

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;

        let is_custom = if trimmed_name.is_empty() { 0 } else { 1 };
        let rows = conn.execute(
            "UPDATE contacts SET full_name = ?1, first_name = ?2, is_custom_name = ?3, updated_at = ?4 WHERE id = ?5 OR phone_number = ?5",
            params![full_name, first_name, is_custom, now, target],
        )?;

        let (target_id, phone_number) = if target.contains('@') {
            let digits: String = target
                .split('@')
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect();
            let phone = if !digits.is_empty() {
                Some(format!("+{}", digits))
            } else {
                None
            };
            (target.to_string(), phone)
        } else {
            let digits: String = target.chars().filter(|c| c.is_ascii_digit()).collect();
            let phone = if target.starts_with('+') {
                target.to_string()
            } else if !digits.is_empty() {
                format!("+{}", digits)
            } else {
                target.to_string()
            };
            (format!("{}@s.whatsapp.net", digits), Some(phone))
        };

        if rows == 0 {
            conn.execute(
                "INSERT INTO contacts (id, full_name, first_name, push_name, phone_number, is_custom_name, updated_at)
                 VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6)",
                params![target_id, full_name, first_name, phone_number, is_custom, now],
            )?;
        }

        // Also update any queued broadcast recipients for this contact to ensure immediate template propagation
        let _ = conn.execute(
            "UPDATE broadcast_recipients
             SET display_name = ?1
             WHERE (jid = ?2 OR phone_number = ?2 OR jid = ?3 OR phone_number = ?3) AND status = 'queued'",
            params![full_name, target, target_id],
        );

        Ok(())
    }

    pub fn list_contact_groups(&self) -> Result<Vec<ContactGroup>> {
        let conn = self.conn.lock().unwrap();
        let groups = conn
            .prepare(&format!(
                "{GROUP_SELECT} ORDER BY g.name COLLATE NOCASE ASC, g.id ASC"
            ))?
            .query_map([], map_group_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(groups)
    }

    pub fn get_contact_group(&self, group_id: i64) -> Result<Option<ContactGroup>> {
        let conn = self.conn.lock().unwrap();
        group_by_id(&conn, group_id)
    }

    /// Looks a group up by name, ignoring ASCII case.
    pub fn find_contact_group_by_name(&self, name: &str) -> Result<Option<ContactGroup>> {
        let conn = self.conn.lock().unwrap();
        group_by_name(&conn, name.trim())
    }

    /// Creates a group. Fails with [`ArchiveError::Invalid`] for a blank name or a color that is
    /// not `#rrggbb`, and [`ArchiveError::Conflict`] when the name (ignoring case) is taken.
    pub fn create_contact_group(
        &self,
        name: &str,
        description: Option<&str>,
        color: Option<&str>,
        now: i64,
    ) -> Result<ContactGroup> {
        let conn = self.conn.lock().unwrap();
        insert_group(&conn, name, description, color, now)
    }

    /// Renames a group, replaces its description and/or sets its color. An empty description
    /// clears it; an empty color goes back to the automatic one.
    pub fn update_contact_group(
        &self,
        group_id: i64,
        name: Option<&str>,
        description: Option<&str>,
        color: Option<&str>,
        now: i64,
    ) -> Result<ContactGroup> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        if group_by_id(&tx, group_id)?.is_none() {
            return Err(group_not_found(group_id));
        }
        if let Some(raw_name) = name {
            let new_name = validate_group_name(raw_name)?;
            let taken: Option<i64> = tx
                .query_row(
                    "SELECT id FROM contact_groups WHERE name = ?1 COLLATE NOCASE AND id != ?2",
                    params![new_name, group_id],
                    |row| row.get(0),
                )
                .optional()?;
            if taken.is_some() {
                return Err(duplicate_group(new_name));
            }
            tx.execute(
                "UPDATE contact_groups SET name = ?1, updated_at = ?2 WHERE id = ?3",
                params![new_name, now, group_id],
            )?;
        }
        if let Some(raw_description) = description {
            let description = Some(raw_description.trim()).filter(|d| !d.is_empty());
            tx.execute(
                "UPDATE contact_groups SET description = ?1, updated_at = ?2 WHERE id = ?3",
                params![description, now, group_id],
            )?;
        }
        if let Some(raw_color) = color {
            let color = normalize_group_color(raw_color)?;
            tx.execute(
                "UPDATE contact_groups SET color = ?1, updated_at = ?2 WHERE id = ?3",
                params![color, now, group_id],
            )?;
        }
        let group = group_by_id(&tx, group_id)?.ok_or_else(|| group_not_found(group_id))?;
        tx.commit()?;
        Ok(group)
    }

    /// Deletes a group and its memberships; the contacts themselves are kept.
    pub fn delete_contact_group(&self, group_id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let deleted = conn.execute(
            "DELETE FROM contact_groups WHERE id = ?1",
            params![group_id],
        )?;
        if deleted == 0 {
            return Err(group_not_found(group_id));
        }
        Ok(())
    }

    /// Adds contacts to a group. Each reference may be a contact id (JID) or a phone number;
    /// phone numbers without a stored contact create one.
    pub fn add_contacts_to_group(
        &self,
        group_id: i64,
        contact_refs: &[String],
        now: i64,
    ) -> Result<GroupMembershipChange> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        if group_by_id(&tx, group_id)?.is_none() {
            return Err(group_not_found(group_id));
        }
        let mut change = GroupMembershipChange::default();
        {
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO contact_group_members (group_id, contact_id, created_at)
                 VALUES (?1, ?2, ?3)",
            )?;
            for contact_ref in contact_refs {
                match resolve_contact_ref(&tx, contact_ref, Some(now))? {
                    Some(contact_id) => {
                        change.changed += insert.execute(params![group_id, contact_id, now])?
                    }
                    None => change.unresolved.push(contact_ref.clone()),
                }
            }
        }
        if change.changed > 0 {
            touch_group(&tx, group_id, now)?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Removes contacts (by contact id / JID or phone number) from a group.
    pub fn remove_contacts_from_group(
        &self,
        group_id: i64,
        contact_refs: &[String],
        now: i64,
    ) -> Result<GroupMembershipChange> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        if group_by_id(&tx, group_id)?.is_none() {
            return Err(group_not_found(group_id));
        }
        let mut change = GroupMembershipChange::default();
        {
            let mut delete = tx.prepare_cached(
                "DELETE FROM contact_group_members WHERE group_id = ?1 AND contact_id = ?2",
            )?;
            for contact_ref in contact_refs {
                match resolve_contact_ref(&tx, contact_ref, None)? {
                    Some(contact_id) => {
                        change.changed += delete.execute(params![group_id, contact_id])?
                    }
                    None => change.unresolved.push(contact_ref.clone()),
                }
            }
        }
        if change.changed > 0 {
            touch_group(&tx, group_id, now)?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Every member of a group as a campaign recipient (JID, phone, best display name).
    pub fn group_members_as_recipients(&self, group_id: i64) -> Result<Vec<NewRecipient>> {
        let conn = self.conn.lock().unwrap();
        if group_by_id(&conn, group_id)?.is_none() {
            return Err(group_not_found(group_id));
        }
        let mut stmt = conn.prepare(
            "SELECT c.id, c.phone_number, c.full_name, c.push_name
             FROM contact_group_members m
             JOIN contacts c ON c.id = m.contact_id
             WHERE m.group_id = ?1
             ORDER BY m.created_at ASC, c.id ASC",
        )?;
        let rows = stmt.query_map(params![group_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut recipients = Vec::new();
        for row in rows {
            let (jid, phone, full_name, push_name) = row?;
            let phone_number = phone
                .filter(|p| !p.trim().is_empty())
                .or_else(|| normalize_phone_number(&jid).map(|(e164, _)| e164))
                .unwrap_or_default();
            let display_name = full_name
                .filter(|n| !n.trim().is_empty() && *n != phone_number)
                .or(push_name.filter(|n| !n.trim().is_empty()));
            recipients.push(NewRecipient {
                jid,
                phone_number,
                display_name,
                custom_fields_json: None,
            });
        }
        Ok(recipients)
    }

    /// Imports contacts: normalizes each phone number, upserts the contact (a non-empty name
    /// becomes its custom name), and optionally links it to an account and a group.
    /// Invalid numbers are reported per row; duplicates within the batch count once.
    pub fn import_contacts(
        &self,
        entries: &[ContactImportEntry],
        options: &ContactImportOptions,
        now: i64,
    ) -> Result<ContactImportResult> {
        let country_code = match options
            .default_country_code
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            Some(raw) => Some(parse_country_code(raw).ok_or_else(|| {
                ArchiveError::Invalid(format!(
                    "Invalid default country code '{raw}' (expected 1-3 digits, e.g. 62)"
                ))
            })?),
            None => None,
        };
        let new_group_name = options
            .new_group_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty());
        if options.group_id.is_some() && new_group_name.is_some() {
            return Err(ArchiveError::Invalid(
                "group_id and new_group_name are mutually exclusive".to_string(),
            )
            .into());
        }
        let account_id = options
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty() && !a.eq_ignore_ascii_case("all"));

        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        if let Some(acc) = account_id {
            let known: Option<String> = tx
                .query_row(
                    "SELECT account_id FROM managed_accounts WHERE account_id = ?1",
                    params![acc],
                    |row| row.get(0),
                )
                .optional()?;
            if known.is_none() {
                return Err(ArchiveError::NotFound(format!("Account '{acc}' not found")).into());
            }
        }
        let group_id = match (options.group_id, new_group_name) {
            (Some(id), _) => {
                if group_by_id(&tx, id)?.is_none() {
                    return Err(group_not_found(id));
                }
                Some(id)
            }
            (None, Some(name)) => Some(insert_group(&tx, name, None, None, now)?.id),
            (None, None) => None,
        };

        let mut imported = 0;
        let mut invalid = Vec::new();
        {
            let mut upsert_named = tx.prepare_cached(
                "INSERT INTO contacts (id, full_name, first_name, push_name, phone_number, is_custom_name, updated_at)
                 VALUES (?1, ?2, ?3, NULL, ?4, 1, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                    full_name = excluded.full_name,
                    first_name = excluded.first_name,
                    is_custom_name = 1,
                    phone_number = coalesce(contacts.phone_number, excluded.phone_number),
                    updated_at = excluded.updated_at",
            )?;
            let mut upsert_bare = tx.prepare_cached(
                "INSERT INTO contacts (id, phone_number, is_custom_name, updated_at)
                 VALUES (?1, ?2, 0, ?3)
                 ON CONFLICT(id) DO UPDATE SET
                    phone_number = coalesce(contacts.phone_number, excluded.phone_number),
                    updated_at = excluded.updated_at",
            )?;
            let mut link_account = tx.prepare_cached(
                "INSERT OR IGNORE INTO account_contacts (account_id, contact_id, phone_number, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut link_group = tx.prepare_cached(
                "INSERT OR IGNORE INTO contact_group_members (group_id, contact_id, created_at)
                 VALUES (?1, ?2, ?3)",
            )?;

            let mut seen = std::collections::HashSet::new();
            for (row, entry) in entries.iter().enumerate() {
                let Some((phone, jid)) = normalize_phone_number_with_default(
                    &entry.phone_number,
                    country_code.as_deref(),
                ) else {
                    invalid.push(InvalidPhoneEntry {
                        row,
                        phone: entry.phone_number.clone(),
                        reason: invalid_phone_reason(&entry.phone_number, country_code.as_deref()),
                    });
                    continue;
                };
                if !seen.insert(jid.clone()) {
                    continue;
                }

                match entry
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                {
                    Some(name) => {
                        let first_name = name.split_whitespace().next();
                        upsert_named.execute(params![jid, name, first_name, phone, now])?;
                    }
                    None => {
                        upsert_bare.execute(params![jid, phone, now])?;
                    }
                }
                if let Some(acc) = account_id {
                    link_account.execute(params![acc, jid, phone, now])?;
                }
                if let Some(gid) = group_id {
                    link_group.execute(params![gid, jid, now])?;
                }
                imported += 1;
            }
        }

        let group = match group_id {
            Some(gid) => {
                touch_group(&tx, gid, now)?;
                group_by_id(&tx, gid)?
            }
            None => None,
        };
        tx.commit()?;
        Ok(ContactImportResult {
            imported,
            invalid,
            group,
        })
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn map_group_row(row: &rusqlite::Row) -> rusqlite::Result<ContactGroup> {
    Ok(ContactGroup {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        member_count: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        color: row.get(6)?,
    })
}

fn group_by_id(conn: &Connection, group_id: i64) -> Result<Option<ContactGroup>> {
    conn.query_row(
        &format!("{GROUP_SELECT} WHERE g.id = ?1"),
        params![group_id],
        map_group_row,
    )
    .optional()
    .map_err(Into::into)
}

fn group_by_name(conn: &Connection, name: &str) -> Result<Option<ContactGroup>> {
    conn.query_row(
        &format!("{GROUP_SELECT} WHERE g.name = ?1 COLLATE NOCASE ORDER BY g.id LIMIT 1"),
        params![name],
        map_group_row,
    )
    .optional()
    .map_err(Into::into)
}

fn campaign_not_found(campaign_id: i64) -> anyhow::Error {
    ArchiveError::NotFound(format!("Campaign #{campaign_id} not found")).into()
}

fn group_not_found(group_id: i64) -> anyhow::Error {
    ArchiveError::NotFound(format!("Contact group #{group_id} not found")).into()
}

fn duplicate_group(name: &str) -> anyhow::Error {
    ArchiveError::Conflict(format!("A contact group named '{name}' already exists")).into()
}

fn validate_group_name(raw: &str) -> Result<&str> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(ArchiveError::Invalid("Group name cannot be empty".to_string()).into());
    }
    Ok(name)
}

/// `#rrggbb` (the `#` is optional, case is folded) or blank for "no color chosen".
fn normalize_group_color(raw: &str) -> Result<Option<String>> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ArchiveError::Invalid(format!(
            "Group color must be a hex color like #53bdeb, got '{value}'"
        ))
        .into());
    }
    Ok(Some(format!("#{}", hex.to_ascii_lowercase())))
}

fn insert_group(
    conn: &Connection,
    name: &str,
    description: Option<&str>,
    color: Option<&str>,
    now: i64,
) -> Result<ContactGroup> {
    let name = validate_group_name(name)?;
    let color = match color {
        Some(raw) => normalize_group_color(raw)?,
        None => None,
    };
    if group_by_name(conn, name)?.is_some() {
        return Err(duplicate_group(name));
    }
    let description = description.map(str::trim).filter(|d| !d.is_empty());
    conn.execute(
        "INSERT INTO contact_groups (name, description, color, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)",
        params![name, description, color, now],
    )?;
    let id = conn.last_insert_rowid();
    group_by_id(conn, id)?.ok_or_else(|| group_not_found(id))
}

fn touch_group(conn: &Connection, group_id: i64, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE contact_groups SET updated_at = ?1 WHERE id = ?2",
        params![now, group_id],
    )?;
    Ok(())
}

/// Builds the `FROM ... WHERE ...` part shared by contact listing and counting.
fn contact_filter_sql(
    account_id: Option<&str>,
    query: Option<&str>,
    group_id: Option<i64>,
) -> (String, Vec<rusqlite::types::Value>) {
    use rusqlite::types::Value;

    let mut sql = String::from("FROM contacts c");
    let mut values = Vec::new();
    if let Some(acc) = account_id
        .map(str::trim)
        .filter(|a| !a.is_empty() && *a != "all")
    {
        values.push(Value::Text(acc.to_string()));
        sql.push_str(&format!(
            " JOIN account_contacts ac ON ac.contact_id = c.id AND ac.account_id = ?{}",
            values.len()
        ));
    }
    if let Some(gid) = group_id {
        values.push(Value::Integer(gid));
        sql.push_str(&format!(
            " JOIN contact_group_members gm ON gm.contact_id = c.id AND gm.group_id = ?{}",
            values.len()
        ));
    }
    if let Some(q) = query.map(str::trim).filter(|q| !q.is_empty()) {
        values.push(Value::Text(format!("%{q}%")));
        sql.push_str(&format!(
            " WHERE (c.full_name LIKE ?{0} OR c.push_name LIKE ?{0} OR c.first_name LIKE ?{0} OR c.phone_number LIKE ?{0} OR c.id LIKE ?{0})",
            values.len()
        ));
    }
    (sql, values)
}

/// Fills `groups` for a page of contacts with one query per 500 contacts.
fn attach_contact_groups(conn: &Connection, contacts: &mut [Contact]) -> Result<()> {
    let mut by_contact: std::collections::HashMap<String, Vec<GroupTag>> =
        std::collections::HashMap::new();
    for chunk in contacts.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let mut stmt = conn.prepare(&format!(
            "SELECT m.contact_id, g.id, g.name, g.color
             FROM contact_group_members m
             JOIN contact_groups g ON g.id = m.group_id
             WHERE m.contact_id IN ({placeholders})
             ORDER BY g.name COLLATE NOCASE ASC, g.id ASC"
        ))?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(chunk.iter().map(|c| c.id.as_str())),
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    GroupTag {
                        id: row.get(1)?,
                        name: row.get(2)?,
                        color: row.get(3)?,
                    },
                ))
            },
        )?;
        for row in rows {
            let (contact_id, tag) = row?;
            by_contact.entry(contact_id).or_default().push(tag);
        }
    }
    for contact in contacts.iter_mut() {
        contact.groups = by_contact.remove(&contact.id).unwrap_or_default();
    }
    Ok(())
}

/// Resolves a contact reference (contact id / JID or phone number) to a stored contact id.
/// With `create_at`, a valid WhatsApp number without a stored contact creates a bare contact.
fn resolve_contact_ref(
    conn: &Connection,
    raw: &str,
    create_at: Option<i64>,
) -> Result<Option<String>> {
    let target = raw.trim();
    if target.is_empty() {
        return Ok(None);
    }
    let find = |id: &str, phone: &str| -> rusqlite::Result<Option<String>> {
        conn.query_row(
            "SELECT id FROM contacts WHERE id = ?1 OR phone_number = ?2 ORDER BY id = ?1 DESC LIMIT 1",
            params![id, phone],
            |row| row.get(0),
        )
        .optional()
    };
    if let Some(id) = find(target, target)? {
        return Ok(Some(id));
    }
    let is_user_ref = !target.contains('@') || target.ends_with("@s.whatsapp.net");
    let Some((phone, jid)) = normalize_phone_number(target).filter(|_| is_user_ref) else {
        return Ok(None);
    };
    if let Some(id) = find(&jid, &phone)? {
        return Ok(Some(id));
    }
    let Some(now) = create_at else {
        return Ok(None);
    };
    conn.execute(
        "INSERT OR IGNORE INTO contacts (id, phone_number, is_custom_name, updated_at)
         VALUES (?1, ?2, 0, ?3)",
        params![jid, phone, now],
    )?;
    Ok(Some(jid))
}

/// Resolves a campaign's sender pool (`"all"` or comma-separated ids) to managed accounts.
fn resolve_managed_senders(conn: &Connection, campaign_account_id: &str) -> Result<Vec<String>> {
    let managed = conn
        .prepare("SELECT account_id FROM managed_accounts ORDER BY created_at ASC")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if campaign_account_id.trim().eq_ignore_ascii_case("all") {
        return Ok(managed);
    }
    let mut senders = Vec::new();
    for requested in campaign_account_id.split(',').map(str::trim) {
        if let Some(acc) = managed
            .iter()
            .find(|m| m.eq_ignore_ascii_case(requested))
            .filter(|m| !senders.contains(*m))
        {
            senders.push(acc.clone());
        }
    }
    Ok(senders)
}

/// Seeds a queued recipient into `contacts` (never replacing an existing name) and links it
/// to every sender account. Returns 1 when a new contact row was created.
fn seed_recipient_contact(
    conn: &Connection,
    recipient: &NewRecipient,
    sender_accounts: &[String],
    now: i64,
) -> Result<usize> {
    let jid = recipient.jid.trim();
    let source = if jid.is_empty() {
        recipient.phone_number.as_str()
    } else if jid.ends_with("@s.whatsapp.net") {
        jid.split(':').next().unwrap_or(jid)
    } else {
        // Groups, LIDs, broadcasts and other non-phone JIDs are not seeded.
        return Ok(0);
    };
    let Some((phone, contact_id)) = normalize_phone_number(source) else {
        return Ok(0);
    };
    let name = recipient
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    let first_name = name.and_then(|n| n.split_whitespace().next());

    let created = conn
        .prepare_cached(
            "INSERT OR IGNORE INTO contacts (id, full_name, first_name, push_name, phone_number, is_custom_name, updated_at)
             VALUES (?1, ?2, ?3, NULL, ?4, 0, ?5)",
        )?
        .execute(params![contact_id, name, first_name, phone, now])?;
    if created == 0 && name.is_some() {
        // Fill a missing name only; synced placeholder names equal to the phone count as missing.
        conn.prepare_cached(
            "UPDATE contacts SET full_name = ?2, first_name = ?3
             WHERE id = ?1 AND is_custom_name = 0
               AND (full_name IS NULL OR trim(full_name) = '' OR full_name = phone_number)",
        )?
        .execute(params![contact_id, name, first_name])?;
    }
    let mut link = conn.prepare_cached(
        "INSERT OR IGNORE INTO account_contacts (account_id, contact_id, phone_number, created_at)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for acc in sender_accounts {
        link.execute(params![acc, contact_id, phone, now])?;
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_link_history_days_per_managed_account() {
        let archive = Archive::in_memory().unwrap();
        archive.add_managed_account("sales", 1).unwrap();
        assert_eq!(archive.link_history_days("sales").unwrap(), None);
        assert!(archive.set_link_history_days("sales", 730).unwrap());
        assert_eq!(archive.link_history_days("sales").unwrap(), Some(730));
        // Unmanaged accounts have no setting to change.
        assert!(!archive.set_link_history_days("ghost", 730).unwrap());
        assert_eq!(archive.link_history_days("ghost").unwrap(), None);
        // Re-registering an account keeps its setting; removing it drops it.
        archive.add_managed_account("sales", 2).unwrap();
        assert_eq!(archive.link_history_days("sales").unwrap(), Some(730));
        archive.remove_managed_account("sales").unwrap();
        archive.add_managed_account("sales", 3).unwrap();
        assert_eq!(archive.link_history_days("sales").unwrap(), None);
    }

    #[test]
    fn test_contact_links_belong_to_managed_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let session = dir.path().join("session.db");
        Connection::open(&session)
            .unwrap()
            .execute_batch(
                "CREATE TABLE lid_pn_mapping (lid TEXT, phone_number TEXT);
                 INSERT INTO lid_pn_mapping VALUES ('1@lid', '628111'), ('2@lid', '628222');",
            )
            .unwrap();
        let link_as_default = |archive: &Archive| {
            archive
                .conn
                .lock()
                .unwrap()
                .execute(
                    "INSERT INTO account_contacts (account_id, contact_id, phone_number)
                     VALUES ('default', '628111@s.whatsapp.net', '+628111')",
                    [],
                )
                .unwrap();
        };

        // Links of an account that is not managed go away on the next open.
        let db = dir.path().join("archive.db");
        {
            let archive = Archive::open(&db).unwrap();
            archive.add_managed_account("Grlossy", 1).unwrap();
            assert_eq!(
                archive.sync_account_contacts("Grlossy", &session).unwrap(),
                2
            );
            link_as_default(&archive);
            assert_eq!(archive.contact_counts_by_account().unwrap().len(), 2);
        }
        let archive = Archive::open(&db).unwrap();
        assert_eq!(
            archive.contact_counts_by_account().unwrap(),
            vec![("Grlossy".to_string(), 2)]
        );

        // Before any account is registered (legacy install), links are kept.
        let legacy = dir.path().join("legacy.db");
        {
            let archive = Archive::open(&legacy).unwrap();
            archive.sync_account_contacts("Grlossy", &session).unwrap();
            link_as_default(&archive);
        }
        assert_eq!(
            Archive::open(&legacy)
                .unwrap()
                .contact_counts_by_account()
                .unwrap(),
            vec![("Grlossy".to_string(), 2), ("default".to_string(), 1)]
        );
    }

    #[test]
    fn test_campaign_lifecycle() {
        let archive = Archive::in_memory().unwrap();
        let now = 1000;
        let campaign_id = archive
            .create_campaign(
                "default",
                "Test Campaign",
                "Hello {{name}}!",
                None,
                25,
                90,
                None,
                now,
            )
            .unwrap();

        let recipients = vec![
            NewRecipient {
                jid: "123456789@s.whatsapp.net".to_string(),
                phone_number: "+123456789".to_string(),
                display_name: Some("Alice".to_string()),
                custom_fields_json: None,
            },
            NewRecipient {
                jid: "987654321@s.whatsapp.net".to_string(),
                phone_number: "+987654321".to_string(),
                display_name: Some("Bob".to_string()),
                custom_fields_json: None,
            },
        ];

        archive.add_recipients(campaign_id, &recipients).unwrap();

        let campaign = archive.get_campaign(campaign_id).unwrap().unwrap();
        assert_eq!(campaign.total_count, 2);
        assert_eq!(campaign.status, "draft");

        // Next runnable recipient
        let r1 = archive
            .next_runnable_recipient(campaign_id, now)
            .unwrap()
            .unwrap();
        assert_eq!(r1.display_name.as_deref(), Some("Alice"));

        archive
            .update_recipient_status(r1.id, "sent", None, Some(1010))
            .unwrap();

        let campaign = archive.get_campaign(campaign_id).unwrap().unwrap();
        assert_eq!(campaign.sent_count, 1);

        let r2 = archive
            .next_runnable_recipient(campaign_id, now)
            .unwrap()
            .unwrap();
        assert_eq!(r2.display_name.as_deref(), Some("Bob"));
    }

    #[test]
    fn test_update_contact_name_and_template_propagation() {
        let archive = Archive::in_memory().unwrap();
        let jid = "628123456789@s.whatsapp.net";
        let phone = "+628123456789";

        // 1. Initial insert via upsert_contact
        archive
            .upsert_contact(&Contact {
                id: jid.to_string(),
                full_name: None,
                first_name: None,
                push_name: Some("Budi WhatsApp".to_string()),
                phone_number: Some(phone.to_string()),
                avatar_url: None,
                updated_at: 100,
                groups: Vec::new(),
            })
            .unwrap();

        // Verify initial state
        let contact = archive.get_contact(jid).unwrap().unwrap();
        assert_eq!(contact.full_name, None);
        assert_eq!(contact.first_name, None);

        // 2. Create campaign with queued recipient without display_name
        let campaign_id = archive
            .create_campaign(
                "default",
                "Promo Campaign",
                "Halo {{name}}, sapaan akrab {first_name}!",
                None,
                10,
                20,
                None,
                1000,
            )
            .unwrap();
        archive
            .add_recipients(
                campaign_id,
                &[NewRecipient {
                    jid: jid.to_string(),
                    phone_number: phone.to_string(),
                    display_name: None,
                    custom_fields_json: None,
                }],
            )
            .unwrap();

        // 3. Update contact name to "Budi Santoso"
        archive.update_contact_name(jid, "Budi Santoso").unwrap();

        // Verify contact updated and first_name derived
        let updated = archive.get_contact(jid).unwrap().unwrap();
        assert_eq!(updated.full_name.as_deref(), Some("Budi Santoso"));
        assert_eq!(updated.first_name.as_deref(), Some("Budi"));
        assert!(updated.updated_at >= 100);

        // 4. Verify queued campaign recipient display_name immediately updated
        let r = archive
            .next_runnable_recipient(campaign_id, 1000)
            .unwrap()
            .unwrap();
        assert_eq!(r.display_name.as_deref(), Some("Budi Santoso"));

        // Verify template interpolation with updated name
        let rendered = crate::pacing::interpolate_template(
            "Halo {{name}}, sapaan akrab {first_name}!",
            r.display_name.as_deref(),
            &r.phone_number,
            &r.jid,
            None,
            crate::pacing::TemplateSender::default(),
        );
        assert_eq!(rendered, "Halo Budi Santoso, sapaan akrab Budi!");

        // 5. Update non-existent contact by phone number
        let new_phone = "+1999888777";
        archive.update_contact_name(new_phone, "Jane Doe").unwrap();
        let c2 = archive.get_contact(new_phone).unwrap().unwrap();
        assert_eq!(c2.full_name.as_deref(), Some("Jane Doe"));
        assert_eq!(c2.first_name.as_deref(), Some("Jane"));
        assert_eq!(c2.id, "1999888777@s.whatsapp.net");

        // 6. Verify WhatsApp background sync (upsert_contact) does NOT overwrite custom edited name
        archive
            .upsert_contact(&Contact {
                id: jid.to_string(),
                full_name: Some("Overwritten By WhatsApp".to_string()),
                first_name: Some("Overwritten".to_string()),
                push_name: Some("new_push_name".to_string()),
                phone_number: Some(phone.to_string()),
                avatar_url: None,
                updated_at: 5000,
                groups: Vec::new(),
            })
            .unwrap();

        let preserved = archive.get_contact(jid).unwrap().unwrap();
        assert_eq!(preserved.full_name.as_deref(), Some("Budi Santoso"));
        assert_eq!(preserved.first_name.as_deref(), Some("Budi"));
        assert_eq!(preserved.push_name.as_deref(), Some("new_push_name"));
    }

    fn archive_error(err: anyhow::Error) -> ArchiveError {
        err.downcast::<ArchiveError>()
            .expect("expected a typed ArchiveError")
    }

    fn group_names(contact: &Contact) -> Vec<&str> {
        contact.groups.iter().map(|g| g.name.as_str()).collect()
    }

    #[test]
    fn test_contact_group_crud_membership_and_cascade() {
        let archive = Archive::in_memory().unwrap();
        let vip = archive
            .create_contact_group("  VIP ", Some("Top buyers"), Some(" 53BDEB "), 100)
            .unwrap();
        assert_eq!(vip.name, "VIP");
        assert_eq!(vip.description.as_deref(), Some("Top buyers"));
        assert_eq!(vip.member_count, 0);
        assert_eq!(vip.color.as_deref(), Some("#53bdeb"));
        let alpha = archive
            .create_contact_group("alpha", None, None, 100)
            .unwrap();

        assert!(matches!(
            archive_error(
                archive
                    .create_contact_group("vip", None, None, 100)
                    .unwrap_err()
            ),
            ArchiveError::Conflict(_)
        ));
        assert!(matches!(
            archive_error(
                archive
                    .create_contact_group("   ", None, None, 100)
                    .unwrap_err()
            ),
            ArchiveError::Invalid(_)
        ));

        let names: Vec<String> = archive
            .list_contact_groups()
            .unwrap()
            .into_iter()
            .map(|g| g.name)
            .collect();
        assert_eq!(names, vec!["alpha", "VIP"]);
        assert_eq!(
            archive
                .find_contact_group_by_name("vip")
                .unwrap()
                .unwrap()
                .id,
            vip.id
        );

        // Existing contact by JID, unknown number (created), and an unresolvable reference.
        archive
            .update_contact_name("+447911123456", "Olivia")
            .unwrap();
        let change = archive
            .add_contacts_to_group(
                vip.id,
                &[
                    "447911123456@s.whatsapp.net".to_string(),
                    "+62 812-3456-789".to_string(),
                    "not a number".to_string(),
                ],
                200,
            )
            .unwrap();
        assert_eq!(change.changed, 2);
        assert_eq!(change.unresolved, vec!["not a number".to_string()]);
        archive
            .add_contacts_to_group(alpha.id, &["+447911123456".to_string()], 200)
            .unwrap();
        // Adding again is a no-op.
        let again = archive
            .add_contacts_to_group(vip.id, &["628123456789".to_string()], 210)
            .unwrap();
        assert_eq!(again.changed, 0);

        let vip_now = archive.get_contact_group(vip.id).unwrap().unwrap();
        assert_eq!(vip_now.member_count, 2);
        assert_eq!(vip_now.updated_at, 200);

        let members = archive
            .list_contacts(None, None, Some(vip.id), 50, 0)
            .unwrap();
        assert_eq!(members.len(), 2);
        assert_eq!(
            archive
                .get_contacts_count(None, None, Some(vip.id))
                .unwrap(),
            2
        );
        assert_eq!(
            archive
                .get_contacts_count(None, Some("Olivia"), Some(vip.id))
                .unwrap(),
            1
        );
        let olivia = archive.get_contact("+447911123456").unwrap().unwrap();
        assert_eq!(group_names(&olivia), vec!["alpha", "VIP"]);
        // Tags carry the group's color; groups without one leave it to the dashboard.
        let tag_colors: Vec<Option<&str>> =
            olivia.groups.iter().map(|g| g.color.as_deref()).collect();
        assert_eq!(tag_colors, vec![None, Some("#53bdeb")]);
        let all = archive.list_contacts(None, None, None, 50, 0).unwrap();
        let created = all
            .iter()
            .find(|c| c.id == "628123456789@s.whatsapp.net")
            .unwrap();
        assert_eq!(group_names(created), vec!["VIP"]);

        // Rename / describe, with conflict and not-found handling.
        let gold = archive
            .update_contact_group(vip.id, Some("Gold"), Some(""), Some("#F472B6"), 300)
            .unwrap();
        assert_eq!(gold.name, "Gold");
        assert_eq!(gold.description, None);
        assert_eq!(gold.color.as_deref(), Some("#f472b6"));
        assert!(matches!(
            archive_error(
                archive
                    .update_contact_group(vip.id, None, None, Some("teal"), 300)
                    .unwrap_err()
            ),
            ArchiveError::Invalid(_)
        ));
        let auto = archive
            .update_contact_group(vip.id, None, None, Some(""), 310)
            .unwrap();
        assert_eq!(auto.color, None);
        assert!(matches!(
            archive_error(
                archive
                    .update_contact_group(vip.id, Some("ALPHA"), None, None, 300)
                    .unwrap_err()
            ),
            ArchiveError::Conflict(_)
        ));
        assert!(matches!(
            archive_error(
                archive
                    .update_contact_group(999, Some("x"), None, None, 300)
                    .unwrap_err()
            ),
            ArchiveError::NotFound(_)
        ));

        // Remove a member by phone number.
        let removed = archive
            .remove_contacts_from_group(vip.id, &["+628123456789".to_string()], 400)
            .unwrap();
        assert_eq!(removed.changed, 1);
        assert_eq!(
            archive
                .get_contacts_count(None, None, Some(vip.id))
                .unwrap(),
            1
        );

        // Deleting a contact cascades its memberships; a duplicate reference to the same contact
        // is not reported as unresolved.
        let deletion = archive
            .delete_contacts(&[
                "447911123456@s.whatsapp.net".to_string(),
                "+447911123456".to_string(),
                "nope".to_string(),
            ])
            .unwrap();
        assert_eq!(deletion.deleted, 1);
        assert_eq!(deletion.unresolved, vec!["nope".to_string()]);
        assert!(archive.get_contact("+447911123456").unwrap().is_none());
        assert_eq!(
            archive
                .get_contact_group(alpha.id)
                .unwrap()
                .unwrap()
                .member_count,
            0
        );

        // Deleting a group keeps the contacts.
        archive
            .add_contacts_to_group(vip.id, &["+628123456789".to_string()], 500)
            .unwrap();
        archive.delete_contact_group(vip.id).unwrap();
        let survivor = archive.get_contact("+628123456789").unwrap().unwrap();
        assert!(survivor.groups.is_empty());
        assert!(matches!(
            archive_error(archive.delete_contact_group(vip.id).unwrap_err()),
            ArchiveError::NotFound(_)
        ));
        assert!(matches!(
            archive_error(archive.group_members_as_recipients(vip.id).unwrap_err()),
            ArchiveError::NotFound(_)
        ));
    }

    #[test]
    fn test_import_contacts_with_group_account_and_names() {
        let archive = Archive::in_memory().unwrap();
        archive.add_managed_account("sales", 1).unwrap();
        // Pre-existing contact whose name must survive an import row without a name.
        archive
            .update_contact_name("+14155552671", "Charlie")
            .unwrap();

        let entries = vec![
            ContactImportEntry {
                phone_number: "0812-3456-789".to_string(),
                name: Some("Budi Santoso".to_string()),
            },
            ContactImportEntry {
                phone_number: "+1 (415) 555-2671".to_string(),
                name: Some("  ".to_string()),
            },
            ContactImportEntry {
                phone_number: "12345".to_string(),
                name: None,
            },
            ContactImportEntry {
                phone_number: "628123456789".to_string(),
                name: Some("Duplicate Row".to_string()),
            },
            ContactImportEntry {
                phone_number: "abc".to_string(),
                name: None,
            },
        ];
        let options = ContactImportOptions {
            default_country_code: Some("62".to_string()),
            account_id: Some("sales".to_string()),
            group_id: None,
            new_group_name: Some("Webinar Attendees 2026".to_string()),
        };
        let result = archive.import_contacts(&entries, &options, 1000).unwrap();
        assert_eq!(result.imported, 2);
        assert_eq!(
            result.invalid.iter().map(|i| i.row).collect::<Vec<_>>(),
            vec![2, 4]
        );
        assert_eq!(result.invalid[1].reason, "Phone number contains letters");
        let group = result.group.unwrap();
        assert_eq!(group.name, "Webinar Attendees 2026");
        assert_eq!(group.member_count, 2);

        let budi = archive
            .get_contact("628123456789@s.whatsapp.net")
            .unwrap()
            .unwrap();
        assert_eq!(budi.full_name.as_deref(), Some("Budi Santoso"));
        assert_eq!(budi.first_name.as_deref(), Some("Budi"));
        assert_eq!(group_names(&budi), vec!["Webinar Attendees 2026"]);
        let charlie = archive.get_contact("+14155552671").unwrap().unwrap();
        assert_eq!(charlie.full_name.as_deref(), Some("Charlie"));
        assert_eq!(
            archive
                .get_contacts_count(Some("sales"), None, None)
                .unwrap(),
            2
        );

        // Imported names are custom names: WhatsApp sync must not overwrite them.
        archive
            .upsert_contact(&Contact {
                id: budi.id.clone(),
                full_name: Some("WA Name".to_string()),
                first_name: Some("WA".to_string()),
                push_name: None,
                phone_number: budi.phone_number.clone(),
                avatar_url: None,
                updated_at: 2000,
                groups: Vec::new(),
            })
            .unwrap();
        let budi = archive.get_contact(&budi.id).unwrap().unwrap();
        assert_eq!(budi.full_name.as_deref(), Some("Budi Santoso"));

        // Deleting drops the account link, so importing the number again without an account
        // does not bring it back under "sales".
        let deletion = archive
            .delete_contacts(std::slice::from_ref(&budi.id))
            .unwrap();
        assert_eq!(deletion.deleted, 1);
        assert_eq!(
            archive
                .get_contacts_count(Some("sales"), None, None)
                .unwrap(),
            1
        );
        archive
            .import_contacts(
                &[ContactImportEntry {
                    phone_number: "+628123456789".to_string(),
                    name: None,
                }],
                &ContactImportOptions::default(),
                2500,
            )
            .unwrap();
        assert_eq!(
            archive
                .get_contacts_count(Some("sales"), None, None)
                .unwrap(),
            1
        );
        assert_eq!(
            archive
                .get_contacts_count(None, None, Some(group.id))
                .unwrap(),
            1
        );

        // Into an existing group without a default country code.
        let into_existing = archive
            .import_contacts(
                &[ContactImportEntry {
                    phone_number: "0812-3456-789".to_string(),
                    name: None,
                }],
                &ContactImportOptions {
                    group_id: Some(group.id),
                    ..Default::default()
                },
                3000,
            )
            .unwrap();
        assert_eq!(into_existing.imported, 0);
        assert_eq!(
            into_existing.invalid[0].reason,
            "Local number starting with 0 needs a default country code"
        );

        let invalid_requests = [
            ContactImportOptions {
                group_id: Some(group.id),
                new_group_name: Some("Other".to_string()),
                ..Default::default()
            },
            ContactImportOptions {
                default_country_code: Some("0062".to_string()),
                ..Default::default()
            },
        ];
        for options in invalid_requests {
            assert!(matches!(
                archive_error(archive.import_contacts(&entries, &options, 1).unwrap_err()),
                ArchiveError::Invalid(_)
            ));
        }
        for options in [
            ContactImportOptions {
                account_id: Some("ghost".to_string()),
                ..Default::default()
            },
            ContactImportOptions {
                group_id: Some(999),
                ..Default::default()
            },
        ] {
            assert!(matches!(
                archive_error(archive.import_contacts(&entries, &options, 1).unwrap_err()),
                ArchiveError::NotFound(_)
            ));
        }
        assert!(matches!(
            archive_error(
                archive
                    .import_contacts(
                        &entries,
                        &ContactImportOptions {
                            new_group_name: Some("webinar attendees 2026".to_string()),
                            ..Default::default()
                        },
                        1,
                    )
                    .unwrap_err()
            ),
            ArchiveError::Conflict(_)
        ));
    }

    #[test]
    fn test_add_recipients_seeds_contacts_and_custom_field_keys() {
        let archive = Archive::in_memory().unwrap();
        archive.add_managed_account("sales", 1).unwrap();
        archive.add_managed_account("support", 2).unwrap();
        archive
            .update_contact_name("+447911123456", "Olivia Custom")
            .unwrap();
        let campaign_id = archive
            .create_campaign(
                "sales, Support, ghost",
                "Seed",
                "Hi {{name}} {{invoice_no}}",
                None,
                10,
                20,
                None,
                1,
            )
            .unwrap();

        let recipients = vec![
            NewRecipient {
                jid: "628123456789@s.whatsapp.net".to_string(),
                phone_number: "+628123456789".to_string(),
                display_name: Some("Budi".to_string()),
                custom_fields_json: Some(r#"{"invoice_no":"INV-1","discount":"10%"}"#.to_string()),
            },
            NewRecipient {
                jid: "447911123456@s.whatsapp.net".to_string(),
                phone_number: "+447911123456".to_string(),
                display_name: Some("Spreadsheet Olivia".to_string()),
                custom_fields_json: Some(r#"{"invoice_no":"INV-2","company":"ACME"}"#.to_string()),
            },
            NewRecipient {
                jid: "120363000000000000@g.us".to_string(),
                phone_number: String::new(),
                display_name: Some("A WhatsApp group".to_string()),
                custom_fields_json: Some("[1,2]".to_string()),
            },
        ];
        let outcome = archive.add_recipients(campaign_id, &recipients).unwrap();
        assert_eq!(
            outcome,
            AddRecipientsOutcome {
                added: 3,
                seeded: 1
            }
        );
        let again = archive.add_recipients(campaign_id, &recipients).unwrap();
        assert_eq!(
            again,
            AddRecipientsOutcome {
                added: 0,
                seeded: 0
            }
        );

        let budi = archive.get_contact("+628123456789").unwrap().unwrap();
        assert_eq!(budi.full_name.as_deref(), Some("Budi"));
        let olivia = archive.get_contact("+447911123456").unwrap().unwrap();
        assert_eq!(olivia.full_name.as_deref(), Some("Olivia Custom"));
        assert!(
            archive
                .get_contact("120363000000000000@g.us")
                .unwrap()
                .is_none()
        );
        for account in ["sales", "support"] {
            assert_eq!(
                archive
                    .get_contacts_count(Some(account), None, None)
                    .unwrap(),
                2
            );
        }
        assert_eq!(
            archive
                .get_contacts_count(Some("ghost"), None, None)
                .unwrap(),
            0
        );

        assert_eq!(
            archive.campaign_custom_field_keys(campaign_id).unwrap(),
            vec!["company", "discount", "invoice_no"]
        );

        // Group members become recipients with their best-known names.
        let group = archive
            .create_contact_group("Leads", None, None, 5)
            .unwrap();
        archive
            .add_contacts_to_group(
                group.id,
                &["+628123456789".to_string(), "+447911123456".to_string()],
                5,
            )
            .unwrap();
        let members = archive.group_members_as_recipients(group.id).unwrap();
        let summary: Vec<(&str, &str, Option<&str>)> = members
            .iter()
            .map(|r| {
                (
                    r.jid.as_str(),
                    r.phone_number.as_str(),
                    r.display_name.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "447911123456@s.whatsapp.net",
                    "+447911123456",
                    Some("Olivia Custom")
                ),
                ("628123456789@s.whatsapp.net", "+628123456789", Some("Budi")),
            ]
        );
    }

    fn new_recipient(phone: &str, fields: Option<&str>) -> NewRecipient {
        NewRecipient {
            jid: format!("{}@s.whatsapp.net", phone.trim_start_matches('+')),
            phone_number: phone.to_string(),
            display_name: Some(format!("Contact {phone}")),
            custom_fields_json: fields.map(ToString::to_string),
        }
    }

    fn recipients_by_phone(archive: &Archive, campaign_id: i64) -> Vec<(String, String, bool)> {
        archive
            .list_recipients_for_campaign(campaign_id, None, None, 100, 0)
            .unwrap()
            .into_iter()
            .map(|r| (r.phone_number, r.status, r.is_new))
            .collect()
    }

    #[test]
    fn test_new_recipients_flag_and_send_to_new_only() {
        let archive = Archive::in_memory().unwrap();
        let id = archive
            .create_campaign("default", "Promo", "Hi {name}", None, 20, 45, None, 1000)
            .unwrap();
        archive
            .add_recipients(
                id,
                &[new_recipient("+111", None), new_recipient("+222", None)],
            )
            .unwrap();
        // A campaign's first batch is never new.
        assert_eq!(archive.get_campaign(id).unwrap().unwrap().new_count, 0);
        // A draft sends every queued recipient on start, so send_new refuses it.
        assert!(matches!(
            archive_error(archive.send_to_new_recipients(id, 1001).unwrap_err()),
            ArchiveError::Invalid(_)
        ));

        for r in archive
            .list_recipients_for_campaign(id, None, None, 100, 0)
            .unwrap()
        {
            archive
                .update_recipient_status(r.id, "sent", None, Some(1002))
                .unwrap();
        }
        archive
            .update_campaign_status(id, "completed", 1003)
            .unwrap();

        // "+222" is already a target: skipped, not flagged.
        let outcome = archive
            .add_recipients(
                id,
                &[
                    new_recipient("+222", None),
                    new_recipient("+333", None),
                    new_recipient("+444", None),
                ],
            )
            .unwrap();
        assert_eq!(outcome.added, 2);
        assert_eq!(archive.get_campaign(id).unwrap().unwrap().new_count, 2);
        let new_only: Vec<String> = archive
            .list_recipients_for_campaign(id, None, Some("new"), 100, 0)
            .unwrap()
            .into_iter()
            .map(|r| r.phone_number)
            .collect();
        assert_eq!(new_only, ["+333", "+444"]);

        let run_id = archive.send_to_new_recipients(id, 1004).unwrap();
        let run = archive.get_run(run_id).unwrap().unwrap();
        assert_eq!((run.status.as_str(), run.total_count), ("running", 2));
        assert_eq!(archive.get_campaign(id).unwrap().unwrap().status, "running");
        // Only the new recipients are queued; the ones already sent to keep their result.
        let queued: Vec<i64> = archive
            .list_recipients_for_campaign(id, None, Some("queued"), 100, 0)
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(queued.len(), 2);
        assert_eq!(
            archive
                .list_recipients_for_campaign(id, None, Some("sent"), 100, 0)
                .unwrap()
                .len(),
            2
        );

        archive
            .update_recipient_status(queued[0], "sent", None, Some(1005))
            .unwrap();
        archive
            .update_recipient_status(queued[1], "failed", Some("not on WhatsApp"), None)
            .unwrap();
        assert_eq!(
            recipients_by_phone(&archive, id),
            [
                ("+111".to_string(), "sent".to_string(), false),
                ("+222".to_string(), "sent".to_string(), false),
                ("+333".to_string(), "sent".to_string(), false),
                ("+444".to_string(), "failed".to_string(), false),
            ]
        );
        archive
            .update_campaign_status(id, "completed", 1006)
            .unwrap();
        assert!(matches!(
            archive_error(archive.send_to_new_recipients(id, 1007).unwrap_err()),
            ArchiveError::Invalid(_)
        ));
        assert!(matches!(
            archive_error(archive.send_to_new_recipients(999, 1007).unwrap_err()),
            ArchiveError::NotFound(_)
        ));
    }

    #[test]
    fn test_duplicate_campaign_with_and_without_recipients() {
        let archive = Archive::in_memory().unwrap();
        let id = archive
            .create_campaign(
                "sales, support",
                "Promo",
                "Hi {name}",
                None,
                15,
                60,
                None,
                1000,
            )
            .unwrap();
        archive
            .add_recipients(
                id,
                &[
                    new_recipient("+111", Some(r#"{"invoice_no":"A-1"}"#)),
                    new_recipient("+222", None),
                ],
            )
            .unwrap();
        archive
            .add_recipients(id, &[new_recipient("+333", None)])
            .unwrap();
        let first = archive
            .list_recipients_for_campaign(id, None, None, 1, 0)
            .unwrap();
        archive
            .update_recipient_status(first[0].id, "sent", None, Some(1001))
            .unwrap();
        archive
            .update_campaign_status(id, "completed", 1002)
            .unwrap();

        let copy_id = archive.duplicate_campaign(id, None, true, 2000).unwrap();
        let copy = archive.get_campaign(copy_id).unwrap().unwrap();
        assert_eq!(copy.name, "Promo (copy)");
        assert_eq!(
            (
                copy.account_id.as_str(),
                copy.template_body.as_str(),
                copy.status.as_str()
            ),
            ("sales, support", "Hi {name}", "draft")
        );
        assert_eq!((copy.min_delay_secs, copy.max_delay_secs), (15, 60));
        assert_eq!(
            (copy.total_count, copy.sent_count, copy.new_count),
            (3, 0, 0)
        );
        assert!(archive.list_runs_for_campaign(copy_id).unwrap().is_empty());
        // Every recipient is queued again, not new, and keeps its template variables.
        assert_eq!(
            recipients_by_phone(&archive, copy_id),
            [
                ("+111".to_string(), "queued".to_string(), false),
                ("+222".to_string(), "queued".to_string(), false),
                ("+333".to_string(), "queued".to_string(), false),
            ]
        );
        assert_eq!(
            archive.campaign_custom_field_keys(copy_id).unwrap(),
            ["invoice_no"]
        );
        // The source is untouched.
        assert_eq!(archive.get_campaign(id).unwrap().unwrap().new_count, 1);

        let empty_id = archive
            .duplicate_campaign(id, Some("  April promo  "), false, 2001)
            .unwrap();
        let empty = archive.get_campaign(empty_id).unwrap().unwrap();
        assert_eq!((empty.name.as_str(), empty.total_count), ("April promo", 0));
        assert!(recipients_by_phone(&archive, empty_id).is_empty());

        assert!(matches!(
            archive_error(
                archive
                    .duplicate_campaign(id, Some(" "), true, 2002)
                    .unwrap_err()
            ),
            ArchiveError::Invalid(_)
        ));
        assert!(matches!(
            archive_error(
                archive
                    .duplicate_campaign(999, None, true, 2002)
                    .unwrap_err()
            ),
            ArchiveError::NotFound(_)
        ));
    }
}
