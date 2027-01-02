//! WhatsApp protocol integration, client lifecycle, QR pairing, and message transmission.

use anyhow::{Context, Result, anyhow};
use qrcode::QrCode;
use qrcode::render::unicode;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::{RwLock, mpsc};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use whatsapp_rust::features::message_edit;
use whatsapp_rust::pair::NATIVE_CAMERA_DEEP_LINK_PREFIX;
use whatsapp_rust::prelude::{
    Bot, BotHandle, Client, Jid, MessageBuilderExt, MessageExt, SendOptions, wa,
};
use whatsapp_rust::store::SqliteStore;
use whatsapp_rust::types::events as wa_events;
use whatsapp_rust::types::message::AddressingMode;
use whatsapp_rust::types::presence::ReceiptType;
use whatsapp_rust::wacore::pair_code::PairCodeUtils;
use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
use whatsapp_rust::wacore::store::DevicePropsOverride;
use whatsapp_rust::wacore::store::device::default_history_sync_config;
use whatsapp_rust::wacore_binary::{JidExt, OwnedNodeRef};
use whatsapp_rust::waproto::codec;
use whatsapp_rust::{
    AppStateResyncMode, EditRequest, GroupHierarchy, GroupMetadata, GroupOverview, Interception,
    InterceptorHandle, MessageId, MessageRef, ParticipantType, ProfilePictureRequest,
    ProfilePictureTarget, ProfilePictureType, RevokeType, Server, SubgroupKind,
    SyncActionMessageRange, WAPatchName, message_range,
};

use crate::archive::{
    Archive, ChangeAuthor, ChangeKind, ChatKind, ChatMessage, ChatMessageRow, Contact, Deletion,
    FullHistorySync, FullSyncResponse, GroupChatHistoryInfo, GroupChatMetadata, GroupChatOverview,
    GroupChatParticipantRow, GroupSendBlock, HistoryReadState, LatestMessage, MemberReceipt,
    MessageAnchor, MessageChange, MessageOrigin, MessageStatus, MessageTarget, ReceiptKind,
    StoredMedia, chat_kind, media_child_of, shown_content, shown_message,
};

/// Chat failures that callers surface as distinct HTTP statuses / tool errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatError {
    /// The account is not connected to WhatsApp (409).
    Offline,
    /// No message of the chat is stored, so there is no anchor for a history request (422).
    NoAnchor,
    /// Sending to the group chat is not allowed for this number (403).
    SendBlocked(GroupSendBlock),
    /// The chat is neither stored nor fetchable (404).
    NotFound(String),
    /// Fetching from WhatsApp failed and nothing is cached (502).
    FetchFailed(String),
    /// WhatsApp does not let this number delete or edit the message (409).
    NotAllowed(String),
    /// The message is past the time WhatsApp allows for deleting or editing it (409).
    TooOld(String),
    /// The request itself is invalid, such as an empty edit (400).
    Invalid(String),
}

impl ChatError {
    /// Stable machine-readable code for API responses.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::NoAnchor => "no_anchor",
            Self::SendBlocked(_) => "group_send_blocked",
            Self::NotFound(_) => "not_found",
            Self::FetchFailed(_) => "fetch_failed",
            Self::NotAllowed(_) => "not_allowed",
            Self::TooOld(_) => "too_old",
            Self::Invalid(_) => "invalid",
        }
    }
}

impl std::fmt::Display for ChatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Offline => f.write_str("The WhatsApp account is not connected"),
            Self::NoAnchor => f.write_str(
                "No message of this chat is stored yet; history becomes syncable after the first new message arrives",
            ),
            Self::SendBlocked(GroupSendBlock::Left) => {
                f.write_str("This number has left the group chat")
            }
            Self::SendBlocked(GroupSendBlock::NotParticipant) => {
                f.write_str("This number is not a participant of the group chat")
            }
            Self::SendBlocked(GroupSendBlock::AnnouncementOnly) => {
                f.write_str("Only admins can send messages to this announcement-only group chat")
            }
            Self::NotFound(msg)
            | Self::FetchFailed(msg)
            | Self::NotAllowed(msg)
            | Self::TooOld(msg)
            | Self::Invalid(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ChatError {}

/// Whom a message is deleted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteScope {
    /// Everyone in the chat ("Delete for everyone").
    Everyone,
    /// This number only, on all its devices ("Delete for me").
    Me,
}

impl DeleteScope {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "everyone" => Some(Self::Everyone),
            "me" => Some(Self::Me),
            _ => None,
        }
    }
}

/// What deleting a message did: erased it for everyone (`message`, as it shows now), or
/// removed it for this number (`removed`, its row id).
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum MessageDeletion {
    Everyone { message: Box<ChatMessage> },
    Me { removed: i64 },
}

/// How long after sending WhatsApp lets a message be deleted for everyone, by its sender or by
/// a group admin: 2 days 12 hours.
pub const DELETE_FOR_EVERYONE_WINDOW_MS: i64 = 60 * 3600 * 1000;

/// How long after sending WhatsApp lets its sender edit a message.
pub const EDIT_WINDOW_MS: i64 = 15 * 60 * 1000;

/// Who deletes the stored message `target` for everyone at `now_ms`, as WhatsApp allows it:
/// its sender, for this number's own message, or this number as an admin of the group chat,
/// for someone else's. WhatsApp checks the rights again.
pub fn deletion_for_everyone(target: &MessageTarget, now_ms: i64) -> Result<Deletion, ChatError> {
    if target.deleted.is_some() {
        return Err(ChatError::NotAllowed(
            "This message was already deleted for everyone".into(),
        ));
    }
    if matches!(target.kind.as_str(), "system" | "reaction") {
        return Err(ChatError::NotAllowed(
            "Notices and reactions can't be deleted for everyone".into(),
        ));
    }
    let deletion = if target.from_me {
        Deletion::Sender
    } else if target.admin && chat_kind(&target.chat_jid) == Some(ChatKind::Group) {
        Deletion::Admin
    } else {
        return Err(ChatError::NotAllowed(
            "You can delete your own messages for everyone, and other people's only in groups where you are an admin".into(),
        ));
    };
    if now_ms - target.timestamp_ms > DELETE_FOR_EVERYONE_WINDOW_MS {
        return Err(ChatError::TooOld(
            "Messages can only be deleted for everyone up to 2 days and 12 hours after they were sent".into(),
        ));
    }
    Ok(deletion)
}

/// Checks that this number may edit the stored message `target` at `now_ms`: its own text
/// message, or the caption of its own photo, video or document, not deleted, within 15
/// minutes of sending.
pub fn check_editable(target: &MessageTarget, now_ms: i64) -> Result<(), ChatError> {
    if !target.from_me {
        return Err(ChatError::NotAllowed(
            "You can only edit your own messages".into(),
        ));
    }
    if target.deleted.is_some() {
        return Err(ChatError::NotAllowed(
            "A deleted message can't be edited".into(),
        ));
    }
    if !target.editable_kind() {
        return Err(ChatError::NotAllowed(
            "Only text messages and captions of photos, videos and documents can be edited".into(),
        ));
    }
    if now_ms - target.timestamp_ms > EDIT_WINDOW_MS {
        return Err(ChatError::TooOld(
            "Messages can only be edited up to 15 minutes after they were sent".into(),
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", content = "details")]
pub enum ConnectionStatus {
    Disconnected,
    PairingQr {
        code: String,
        deep_link: String,
        ascii_qr: String,
    },
    Connecting,
    Connected {
        phone_number: Option<String>,
        push_name: Option<String>,
    },
    Failed {
        error: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QrInfo {
    pub raw_code: String,
    pub deep_link: String,
    pub ascii_qr: String,
    pub svg_qr: String,
    pub html_path: Option<String>,
}

/// What marking a chat read or unread left: its unread count and "marked unread" flag and,
/// when it was marked read, how many messages got a read receipt.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatReadOutcome {
    pub unread_count: i64,
    pub marked_unread: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipts_sent: Option<usize>,
}

pub struct WhatsAppEngine {
    /// Managed account this engine belongs to; contact syncs link to it. Updated on rename.
    account_id: std::sync::RwLock<String>,
    archive: Archive,
    session_db_path: PathBuf,
    client: Arc<RwLock<Option<Arc<Client>>>>,
    status: Arc<RwLock<ConnectionStatus>>,
    qr_info: Arc<RwLock<Option<QrInfo>>>,
    /// The last code for linking by phone number, and until when WhatsApp takes it.
    pairing_code: RwLock<Option<(String, std::time::Instant)>>,
    /// Held while the engine starts, so a shutdown never misses a client that is being built.
    bot_handle: Arc<tokio::sync::Mutex<Option<BotHandle>>>,
    /// Cancelled by [`Self::shutdown`]: an engine that is still starting gives up.
    stopped: CancellationToken,
    event_tx: mpsc::UnboundedSender<Arc<wa_events::Event>>,
    reconnects: Arc<Reconnects>,
    /// Parts of the phone's history that are downloaded but not stored yet.
    unstored_history: Arc<AtomicUsize>,
    /// Media cache files whose download failed this run (expired on the CDN): previews do not
    /// ask again until a restart, or until a full-size open re-uploads and caches them.
    media_misses: std::sync::Mutex<HashSet<PathBuf>>,
    /// Bounds parallel media downloads: a scrolled chat requests many previews at once, and
    /// each holds its file in memory until it is cached.
    media_downloads: tokio::sync::Semaphore,
    /// Chat of each message this device sent that the server has not acked yet, by message
    /// id: acks name the chat as the server sees it, and refusals may not name it at all.
    pending_sends: std::sync::Mutex<HashMap<String, String>>,
}

/// How often a stop looks whether the history has arrived.
const HISTORY_POLL: std::time::Duration = std::time::Duration::from_millis(200);

struct EngineEventHandler {
    tx: mpsc::UnboundedSender<Arc<wa_events::Event>>,
    reconnects: Arc<Reconnects>,
    unstored_history: Arc<AtomicUsize>,
}

/// After this long a connection was a working one, and its loss a new problem. Well above the
/// minute or two that a server which goes silent right after the login can hold a connection.
const WORKING_CONNECTION: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// What wasche adds to the client's reconnect loop, which is the only one: an account must never
/// have a second. The client waits 1, 1, 2, 3, 5, 8 s and so on up to 15 minutes, 10% more or
/// less, and starts over when a connection that lasted 30 s closes. Nothing else may reconnect
/// on a timer or per event: that skips the wait and can cut off a login.
struct Reconnects {
    session_db_path: PathBuf,
    client: std::sync::OnceLock<std::sync::Weak<Client>>,
    connected_since: std::sync::Mutex<Option<tokio::time::Instant>>,
}

impl Reconnects {
    fn connected(&self) {
        *self.connected_since.lock().unwrap() = Some(tokio::time::Instant::now());
    }

    /// Runs inside the client's loop, before it decides whether and when to connect again.
    fn disconnected(&self) {
        let connected_since = self.connected_since.lock().unwrap().take();
        let Some(client) = self.client.get().and_then(std::sync::Weak::upgrade) else {
            return;
        };
        // Only when it is certain that no number is linked: a login that can't be read counts.
        if client.pn().is_none() && matches!(linked_device(&self.session_db_path), Ok(None)) {
            info!("The connection ended before a number was linked; not connecting again");
            client.set_auto_reconnect(false);
            return;
        }
        if connected_since.is_some_and(|since| since.elapsed() >= WORKING_CONNECTION) {
            tokio::spawn(skip_old_wait(Arc::downgrade(&client)));
        }
    }
}

/// The client does not start its waits over when a connection went silent instead of closing, as
/// after the computer slept: it would go on with the long wait of an outage that is long past.
async fn skip_old_wait(client: std::sync::Weak<Client>) {
    // By then the client waits. Waits that are this long leave no doubt that it still does, so
    // no login is cut off.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    if let Some(client) = client.upgrade()
        && client.stats().reconnect_errors > 3
    {
        client.reconnect_immediately().await;
    }
}

/// Whether the client has ended for good and only a new engine can connect the account: it was
/// stopped, WhatsApp ended the session, or the connection closed before a number was linked.
fn has_ended(client: &Client) -> bool {
    !client.auto_reconnect_enabled() || client.shutdown_signal().is_fired()
}

/// What [`HeldHistory`] does with the phone's messages.
#[derive(PartialEq)]
enum Hold {
    /// Holds them back; none has come yet.
    Empty,
    /// Holds them back, and has at least one.
    HasMessages,
    /// Lets them through.
    Released,
}

/// See [`WhatsAppEngine::hold_history`]. When it is dropped and the engine still runs, the engine
/// reconnects to get what was held back, after the history it is receiving.
pub struct HeldHistory {
    engine: std::sync::Weak<WhatsAppEngine>,
    hold: Arc<std::sync::Mutex<Hold>>,
    interceptor: Option<InterceptorHandle>,
}

impl HeldHistory {
    pub fn belongs_to(&self, engine: &Arc<WhatsAppEngine>) -> bool {
        self.engine.as_ptr() == Arc::as_ptr(engine)
    }
}

impl Drop for HeldHistory {
    fn drop(&mut self) {
        {
            let mut hold = self.hold.lock().unwrap();
            if *hold == Hold::Empty {
                *hold = Hold::Released;
                return;
            }
        }
        let (engine, hold) = (self.engine.clone(), Arc::clone(&self.hold));
        let interceptor = self.interceptor.take();
        tokio::spawn(async move {
            while let Some(engine) = engine.upgrade() {
                if !engine.is_receiving_history().await {
                    if let Ok(client) = engine.get_client().await {
                        // Not `is_connected`: history already comes between the login and that.
                        // An account that is not logged in gets it with its next login, which may
                        // be under way: released under the lock, so that it holds nothing back.
                        let logged_in = {
                            let mut hold = hold.lock().unwrap();
                            let logged_in = client.is_logged_in();
                            if !logged_in {
                                *hold = Hold::Released;
                            }
                            logged_in
                        };
                        if logged_in {
                            client.reconnect_immediately().await;
                        }
                    }
                    break;
                }
                drop(engine);
                tokio::time::sleep(HISTORY_POLL).await;
            }
            drop(interceptor);
        });
    }
}

impl wa_events::EventHandler for EngineEventHandler {
    fn handle_event(&self, event: Arc<wa_events::Event>) {
        match *event {
            wa_events::Event::HistorySync(_) => {
                self.unstored_history.fetch_add(1, Ordering::AcqRel);
            }
            wa_events::Event::Connected(_) => self.reconnects.connected(),
            wa_events::Event::Disconnected(_) => self.reconnects.disconnected(),
            _ => {}
        }
        let _ = self.tx.send(event);
    }
}

impl WhatsAppEngine {
    pub fn new(
        account_id: &str,
        session_db_path: PathBuf,
        archive: Archive,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<Arc<wa_events::Event>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let engine = Arc::new(Self {
            account_id: std::sync::RwLock::new(account_id.to_string()),
            archive,
            reconnects: Arc::new(Reconnects {
                session_db_path: session_db_path.clone(),
                client: std::sync::OnceLock::new(),
                connected_since: std::sync::Mutex::new(None),
            }),
            session_db_path,
            client: Arc::new(RwLock::new(None)),
            status: Arc::new(RwLock::new(ConnectionStatus::Disconnected)),
            qr_info: Arc::new(RwLock::new(None)),
            pairing_code: RwLock::new(None),
            bot_handle: Arc::new(tokio::sync::Mutex::new(None)),
            stopped: CancellationToken::new(),
            event_tx: tx,
            unstored_history: Arc::new(AtomicUsize::new(0)),
            media_misses: std::sync::Mutex::new(HashSet::new()),
            media_downloads: tokio::sync::Semaphore::new(4),
            pending_sends: std::sync::Mutex::new(HashMap::new()),
        });

        (engine, rx)
    }

    pub fn account_id(&self) -> String {
        self.account_id.read().unwrap().clone()
    }

    pub fn set_account_id(&self, account_id: &str) {
        *self.account_id.write().unwrap() = account_id.to_string();
    }

    /// Shows an engine that is not going to be started as failed, with the reason.
    pub async fn set_failed(&self, error: String) {
        *self.status.write().await = ConnectionStatus::Failed { error };
    }

    /// Why the engine was not started; `None` for one that was.
    pub async fn failure(&self) -> Option<String> {
        match &*self.status.read().await {
            ConnectionStatus::Failed { error } => Some(error.clone()),
            _ => None,
        }
    }

    fn event_handler(&self) -> EngineEventHandler {
        EngineEventHandler {
            tx: self.event_tx.clone(),
            reconnects: Arc::clone(&self.reconnects),
            unstored_history: Arc::clone(&self.unstored_history),
        }
    }

    /// Whether a part of the phone's history is being downloaded, decoded or stored, or a
    /// message that can announce one waits to be read.
    async fn is_receiving_history(&self) -> bool {
        let client = self.client.read().await.clone();
        if let Some(client) = client {
            let report = client.memory_report().await;
            if report.history_sync_tasks.entries > 0 || report.chat_lane_backlog > 0 {
                return true;
            }
        }
        // Read after the client's count: a part moves from there to here.
        self.unstored_history.load(Ordering::Acquire) > 0
    }

    /// Prepares the engine for a stop: WhatsApp has the receipt for a part of the history before
    /// it is downloaded and does not send it again, so a stop in between loses it. Waits up to
    /// `wait` for the parts that are being received, `None` when they take longer. New ones are
    /// left unanswered as long as the result lives, and WhatsApp sends them again on the next
    /// connection.
    ///
    /// Two rare cases are not seen, and can still lose a part: its message takes longer than the
    /// pause below to decrypt, or the connection dropped during its download, which resets the
    /// client's count.
    pub async fn hold_history(self: &Arc<Self>, wait: std::time::Duration) -> Option<HeldHistory> {
        let deadline = tokio::time::Instant::now() + wait;
        let hold = Arc::new(std::sync::Mutex::new(Hold::Empty));
        let interceptor = self.client.read().await.as_ref().map(|client| {
            let hold = Arc::clone(&hold);
            client.add_stanza_interceptor(Arc::new(move |node: &OwnedNodeRef| {
                let node = node.get();
                // The phone's messages to its linked devices, which announce the parts.
                let from_phone = node.tag == "message"
                    && node
                        .get_attr("category")
                        .is_some_and(|category| category.as_str() == "peer");
                if !from_phone {
                    return Interception::Pass;
                }
                let mut hold = hold.lock().unwrap();
                if *hold == Hold::Released {
                    return Interception::Pass;
                }
                *hold = Hold::HasMessages;
                Interception::Handled
            }))
        });
        let connected = interceptor.is_some();
        let held = HeldHistory {
            engine: Arc::downgrade(self),
            hold,
            interceptor,
        };
        if connected {
            // A part that was let through just before counts once its message is decrypted.
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
        while self.is_receiving_history().await {
            if tokio::time::Instant::now() >= deadline {
                return None;
            }
            tokio::time::sleep(HISTORY_POLL).await;
        }
        Some(held)
    }

    /// Whether a number is linked, also when its login can't be read or is not on disk yet.
    pub async fn is_linked(&self) -> bool {
        let client = self.client.read().await.clone();
        client.is_some_and(|client| client.pn().is_some())
            || !matches!(linked_device(&self.session_db_path), Ok(None))
    }

    /// Forgets the pairing QR code, in memory and in `qr.html`.
    async fn clear_qr(&self) {
        *self.qr_info.write().await = None;
        let _ = std::fs::remove_file(self.session_db_path.with_file_name("qr.html"));
    }

    pub async fn shutdown(&self) {
        self.stopped.cancel();
        let mut bot_handle = self.bot_handle.lock().await;
        let release = if let Some(client) = self.client.read().await.as_ref() {
            Some(client.store_release())
        } else {
            None
        };

        if let Some(handle) = bot_handle.take() {
            let _ = handle.shutdown().await;
        }

        *self.client.write().await = None;
        *self.status.write().await = ConnectionStatus::Disconnected;
        self.clear_qr().await;

        if let Some(r) = release {
            let _ = tokio::time::timeout(tokio::time::Duration::from_millis(1500), r.wait()).await;
        }
    }
    pub async fn start(
        self: &Arc<Self>,
        event_rx: mpsc::UnboundedReceiver<Arc<wa_events::Event>>,
    ) -> Result<()> {
        let mut bot_handle = self.bot_handle.lock().await;
        let bot = tokio::select! {
            biased;
            _ = self.stopped.cancelled() => return Ok(()),
            bot = self.build_bot() => bot?,
        };
        *bot_handle = Some(self.run_bot(bot, event_rx).await);
        Ok(())
    }

    async fn run_bot(
        self: &Arc<Self>,
        bot: Bot,
        mut event_rx: mpsc::UnboundedReceiver<Arc<wa_events::Event>>,
    ) -> BotHandle {
        let _ = self.reconnects.client.set(Arc::downgrade(&bot.client()));
        let handle = bot.spawn();
        *self.client.write().await = Some(handle.client());
        *self.status.write().await = ConnectionStatus::Connecting;
        // Files of messages deleted while the daemon was stopping.
        self.purge_media_cache();

        // Process incoming events in a background loop
        let this = Arc::clone(self);
        tokio::spawn(async move {
            while let Some(event) = event_rx.recv().await {
                this.handle_protocol_event(event).await;
            }
        });

        handle
    }

    /// Opens the session store and builds its client, not connected yet.
    async fn build_bot(&self) -> Result<Bot> {
        if let Some(parent) = self.session_db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        info!(
            "Opening WhatsApp device store at {:?}",
            self.session_db_path
        );
        let store = SqliteStore::open(&self.session_db_path.to_string_lossy())
            .await
            .context("Could not open WhatsApp SQLite device store")?;

        let link_history_days = self
            .archive
            .link_history_days(&self.account_id())
            .ok()
            .flatten()
            .unwrap_or(DEFAULT_LINK_HISTORY_DAYS);
        Bot::builder()
            .with_backend(store)
            // Links as WhatsApp's Windows app, which asks the phone for a full history backfill
            // (`link_history_days`, a year unless the account sets another) at pairing and
            // answers older-history requests; a browser link only gets recent messages. The
            // library ties these four fields together, so the whole Windows row is set. They
            // only take effect when a device is linked.
            .with_device_props(
                DevicePropsOverride::new()
                    .with_os("Windows".to_string())
                    .with_platform_type(wa::device_props::PlatformType::UWP)
                    .with_require_full_sync(true)
                    .with_history_sync_config({
                        let mut config = default_history_sync_config();
                        config.full_sync_days_limit = Some(link_history_days);
                        config.on_demand_ready = Some(true);
                        config.complete_on_demand_ready = Some(true);
                        config
                    }),
            )
            .with_event_handler(self.event_handler())
            .build()
            .await
            .context("Failed to build WhatsApp Bot")
    }

    async fn handle_protocol_event(self: &Arc<Self>, event: Arc<wa_events::Event>) {
        use wa_events::Event as E;

        match event.as_ref() {
            E::PairingQrCode(qr) => {
                let deep_link = format!("{NATIVE_CAMERA_DEEP_LINK_PREFIX}{}", qr.code);
                let ascii =
                    render_ascii_qr(&qr.code).unwrap_or_else(|_| "[QR render failed]".to_string());
                let svg = render_svg_qr(&qr.code).unwrap_or_default();

                let html_path = if let Some(parent) = self.session_db_path.parent() {
                    let p = parent.join("qr.html");
                    let html = format!(
                        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>WhatsApp Pairing QR</title><style>body{{font-family:system-ui,-apple-system,sans-serif;display:flex;flex-direction:column;align-items:center;justify-content:center;min-height:100vh;margin:0;background:#0b141a;color:#e9edef}}h2{{margin:0 0 8px}}p{{color:#8696a0;margin:0 0 24px}}.card{{background:#fff;padding:24px;border-radius:16px;box-shadow:0 8px 32px rgba(0,0,0,0.4)}}</style></head><body><h2>Link WhatsApp</h2><p>Open WhatsApp &gt; Settings &gt; Linked Devices &gt; Link a Device</p><div class="card">{}</div></body></html>"#,
                        svg
                    );
                    let _ = std::fs::write(&p, html);
                    Some(p.to_string_lossy().to_string())
                } else {
                    None
                };

                let info = QrInfo {
                    raw_code: qr.code.clone(),
                    deep_link: deep_link.clone(),
                    ascii_qr: ascii.clone(),
                    svg_qr: svg,
                    html_path,
                };

                *self.qr_info.write().await = Some(info);
                *self.status.write().await = ConnectionStatus::PairingQr {
                    code: qr.code.clone(),
                    deep_link,
                    ascii_qr: ascii,
                };
                info!("WhatsApp pairing QR code received (saved to qr.html)");
            }
            E::PairSuccess(pair) => {
                self.clear_qr().await;
                *self.status.write().await = ConnectionStatus::Connecting;
                info!("WhatsApp successfully paired with device id: {}", pair.id);
            }
            E::PairingCodeRefresh(_) => {
                info!("WhatsApp does not take the pairing code any more");
                *self.pairing_code.write().await = None;
            }
            E::PairingQrCodesExhausted(exhausted) => {
                self.clear_qr().await;
                // The client now ends, or still waits for a pairing code (see `get_status`).
                *self.status.write().await = ConnectionStatus::Connecting;
                warn!(
                    "WhatsApp pairing QR codes exhausted (disconnected: {})",
                    exhausted.disconnected
                );
            }
            E::Connected(_) => {
                self.clear_qr().await;
                // Not at the pairing already: the number is on disk a moment later, and without
                // either of them the code would look expired.
                *self.pairing_code.write().await = None;
                let client_guard = self.client.read().await;
                let (phone, name) = if let Some(client) = client_guard.as_ref() {
                    let pn = client.pn().map(|jid| jid.user.to_string());
                    let name = Some(client.push_name());
                    (pn, name)
                } else {
                    (None, None)
                };

                info!(
                    "WhatsApp connected and synchronized! Phone: {:?}, Push Name: {:?}",
                    phone, name
                );
                *self.status.write().await = ConnectionStatus::Connected {
                    phone_number: phone,
                    push_name: name,
                };

                // Peer AppState contact synchronization (CriticalUnblockLow pattern)
                if let Some(client) = client_guard.clone() {
                    let archive = self.archive.clone();
                    let session_path = self.session_db_path.clone();
                    let account_id = self.account_id();
                    tokio::spawn(async move {
                        let _ = archive.sync_account_contacts(&account_id, &session_path);
                        info!(
                            "Triggering WhatsApp peer AppState contact sync (CriticalUnblockLow)"
                        );
                        let _ = client
                            .resync_app_state(
                                [WAPatchName::CriticalUnblockLow],
                                AppStateResyncMode::Snapshot,
                            )
                            .await;
                    });
                }
                self.spawn_group_list_refresh();
                let this = Arc::clone(self);
                tokio::task::spawn_blocking(move || this.merge_resolved_lid_chats());
            }
            E::ContactUpdate(update) => {
                let raw_jid = update.jid.to_string();
                let identity = if let Some(pn_jid) = &update.action.pn_jid {
                    self.resolve_contact_identity(pn_jid)
                        .or_else(|| self.resolve_contact_identity(&raw_jid))
                } else {
                    self.resolve_contact_identity(&raw_jid)
                };

                let (canonical_jid, phone_opt) = match identity {
                    Some(id) => id,
                    None => return,
                };

                let full_name = update
                    .action
                    .full_name
                    .clone()
                    .filter(|s| !s.trim().is_empty());
                let first_name = update
                    .action
                    .first_name
                    .clone()
                    .filter(|s| !s.trim().is_empty());
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64;

                let contact = Contact {
                    id: canonical_jid,
                    full_name,
                    first_name,
                    push_name: None,
                    phone_number: phone_opt,
                    avatar_url: None,
                    updated_at: now,
                    groups: Vec::new(),
                };
                let _ = self.archive.upsert_contact(&contact);
                // The phone number of a LID: a chat stored under that LID joins the number's.
                if let Some(lid) = normalize_user_jid(&raw_jid).filter(|j| j.ends_with("@lid"))
                    && chat_kind(&contact.id) == Some(ChatKind::Personal)
                    && contact.id.ends_with("@s.whatsapp.net")
                    && let Err(e) =
                        self.archive
                            .merge_personal_chat(&self.account_id(), &lid, &contact.id)
                {
                    warn!("Failed to merge chat {lid} into {}: {e}", contact.id);
                }
            }
            E::Messages(batch) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64;
                for msg in batch.messages.iter() {
                    let push_name = (!msg.info.push_name.trim().is_empty())
                        .then(|| msg.info.push_name.to_string());
                    if let Some(push) = push_name {
                        let sender_jid = msg.info.source.sender.to_string();
                        if let Some((canonical_jid, phone_opt)) =
                            self.resolve_contact_identity(&sender_jid)
                        {
                            let contact = Contact {
                                id: canonical_jid,
                                full_name: None,
                                first_name: None,
                                push_name: Some(push),
                                phone_number: phone_opt,
                                avatar_url: None,
                                updated_at: now,
                                groups: Vec::new(),
                            };
                            let _ = self.archive.upsert_contact(&contact);
                        }
                    }
                }
                let self_jids = self.self_jids().await;
                self.store_live_chat_messages(&batch.messages, &self_jids);
            }
            E::HistorySync(_) => {
                let self_jids = self.self_jids().await;
                let this = Arc::clone(self);
                let event = Arc::clone(&event);
                // Inflating and decoding a history chunk is CPU work; keep it off the executor.
                let ingested = tokio::task::spawn_blocking(move || match event.as_ref() {
                    E::HistorySync(sync) => this.ingest_history_sync(sync, &self_jids),
                    _ => Ok(0),
                })
                .await;
                match ingested {
                    Ok(Ok(0)) => {}
                    Ok(Ok(stored)) => info!("Stored {stored} chat messages from a history sync"),
                    Ok(Err(e)) => warn!("Chat history sync ingestion failed: {e}"),
                    Err(e) => warn!("Chat history sync task failed: {e}"),
                }
                self.unstored_history.fetch_sub(1, Ordering::AcqRel);
            }
            E::GroupUpdate(update) => {
                let account_id = self.account_id();
                let jid = update.group_jid.to_non_ad_string();
                let now = now_secs();
                let stored = match update.action.as_ref() {
                    GroupNotificationAction::Subject { subject, .. } => self
                        .archive
                        .apply_group_chat_subject(&account_id, &jid, subject, now),
                    GroupNotificationAction::Description { description, .. } => {
                        let owner = update.participant.as_ref().map(|p| {
                            JidResolver::new(self)
                                .participant(p, update.participant_pn.as_ref())
                                .0
                        });
                        self.archive.apply_group_chat_description(
                            &account_id,
                            &jid,
                            description.as_deref(),
                            owner.as_deref(),
                            Some(update.timestamp.as_secs()),
                            now,
                        )
                    }
                    // Membership and settings changes: refetch on the next open.
                    _ => self.archive.mark_group_chat_stale(&account_id, &jid),
                };
                match stored {
                    Ok(true) => {}
                    // A group chat this number was just added to, or never listed.
                    Ok(false) => self.spawn_group_list_refresh(),
                    Err(e) => warn!("Failed to apply group chat update for {jid}: {e}"),
                }
            }
            E::Receipt(receipt) => {
                let self_jids = self.self_jids().await;
                self.apply_receipt(receipt, &self_jids);
            }
            E::ServerAck(ack) => {
                let self_jids = self.self_jids().await;
                self.apply_server_ack(ack, &self_jids);
            }
            E::MarkChatAsReadUpdate(update) => {
                let self_jids = self.self_jids().await;
                self.apply_chat_read_sync(update, &self_jids);
            }
            E::DeleteMessageForMeUpdate(update) => {
                let self_jids = self.self_jids().await;
                self.apply_delete_for_me(update, &self_jids);
            }
            E::FullHistorySyncOnDemandResponse(answer) => {
                self.apply_full_history_sync_answer(answer);
            }
            E::Disconnected(d) => {
                info!("WhatsApp client disconnected: {:?}", d);
                // A code is only good for the connection it came with.
                self.clear_qr().await;
                // Until the client has ended, see `get_status`.
                *self.status.write().await = ConnectionStatus::Connecting;
            }
            E::LoggedOut(l) => {
                warn!("WhatsApp client logged out (reason: {:?})", l.reason);
                *self.status.write().await = ConnectionStatus::Disconnected;
            }
            _ => {}
        }
    }

    pub fn read_stored_identity(&self) -> (Option<String>, Option<String>) {
        read_device_identity(&self.session_db_path)
    }

    pub fn resolve_lid_to_phone(&self, lid_user: &str) -> Option<String> {
        let uri = format!(
            "file:{}?mode=ro&immutable=1",
            self.session_db_path.to_string_lossy().replace('\\', "/")
        );
        let conn = rusqlite::Connection::open_with_flags(
            &uri,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )
        .ok()?;
        conn.query_row(
            "SELECT phone_number FROM lid_pn_mapping WHERE lid = ?1 AND phone_number != '' LIMIT 1",
            rusqlite::params![lid_user],
            |row| row.get::<_, String>(0),
        )
        .ok()
    }

    pub fn resolve_contact_identity(&self, raw_jid: &str) -> Option<(String, Option<String>)> {
        let clean = normalize_user_jid(raw_jid)?;
        if clean.ends_with("@s.whatsapp.net") {
            let digits = clean.strip_suffix("@s.whatsapp.net")?;
            let formatted_phone = if digits.chars().all(|c| c.is_ascii_digit()) && digits.len() >= 7
            {
                Some(format!("+{}", digits))
            } else {
                None
            };
            Some((clean, formatted_phone))
        } else if clean.ends_with("@lid") {
            let lid_user = clean.strip_suffix("@lid")?;
            if let Some(digits) = self.resolve_lid_to_phone(lid_user) {
                let clean_digits: String = digits.chars().filter(|c| c.is_ascii_digit()).collect();
                if clean_digits.len() >= 7 {
                    let canonical_jid = format!("{}@s.whatsapp.net", clean_digits);
                    let formatted_phone = format!("+{}", clean_digits);
                    return Some((canonical_jid, Some(formatted_phone)));
                }
            }
            None
        } else {
            None
        }
    }

    /// The state as the client has it now: not every end of a connection comes with an event.
    pub async fn get_status(&self) -> ConnectionStatus {
        let status = self.status.read().await.clone();
        let client = self.client.read().await;
        match (&status, client.as_deref()) {
            (ConnectionStatus::Failed { .. }, _) | (_, None) => status,
            (_, Some(client)) if has_ended(client) => ConnectionStatus::Disconnected,
            (ConnectionStatus::Connected { .. }, Some(client)) if !client.is_logged_in() => {
                ConnectionStatus::Connecting
            }
            _ => status,
        }
    }

    pub async fn is_connected(&self) -> bool {
        let status = self.get_status().await;
        matches!(status, ConnectionStatus::Connected { .. })
    }

    pub async fn wait_until_connected(&self, timeout_secs: u64) -> Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
        while std::time::Instant::now() < deadline {
            if self.is_connected().await {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        Err(anyhow!(
            "WhatsApp client connection timed out after {}s",
            timeout_secs
        ))
    }

    /// The QR code that can be scanned now.
    pub async fn get_qr_info(&self) -> Option<QrInfo> {
        self.qr_info.read().await.clone()
    }

    /// The code that can be entered on the phone now. It is good for the connection it was asked
    /// on only.
    pub async fn pairing_code(&self) -> Option<String> {
        if self.client.read().await.as_deref().is_none_or(has_ended) {
            return None;
        }
        let code = self.pairing_code.read().await;
        let (code, valid_until) = code.as_ref()?;
        (std::time::Instant::now() < *valid_until).then(|| code.clone())
    }

    /// Why there is no QR code and what to do about it; `None` when there is one.
    pub async fn qr_hint(&self) -> Option<String> {
        if self.qr_info.read().await.is_some() {
            return None;
        }
        let status = self.get_status().await;
        let ended = self.client.read().await.as_deref().is_some_and(has_ended);
        let (phone, _) = self.read_stored_identity();
        Some(match (&status, phone) {
            (ConnectionStatus::Connected { .. }, _) => {
                "WhatsApp is already connected and authenticated on this account. No QR code needed.".to_string()
            }
            (ConnectionStatus::Failed { error }, _) => {
                format!("No QR code: the account is not started. {error}")
            }
            (_, Some(phone)) if ended => format!(
                "No QR code: this account is linked to +{phone}, but WhatsApp ended its session and it does not connect again by itself. If the number was unlinked on the phone, call 'whatsapp_reset_account_pairing' to link it again; otherwise restart wasche."
            ),
            (_, Some(phone)) => format!(
                "No QR code: this account is linked to +{phone} but offline, and connects again by itself. If the number was unlinked on the phone, call 'whatsapp_reset_account_pairing' to link it again."
            ),
            (_, None) if ended => {
                "No QR code: the connection to WhatsApp ended before a number was linked, and the account does not connect again by itself. Call 'whatsapp_reset_account_pairing' for a new QR code.".to_string()
            }
            _ => format!("No active QR code available yet. Current status: {status:?}"),
        })
    }

    pub fn archive(&self) -> &Archive {
        &self.archive
    }

    pub async fn get_client(&self) -> Result<Arc<Client>> {
        self.client
            .read()
            .await
            .clone()
            .ok_or_else(|| anyhow!("WhatsApp client is not initialized"))
    }

    pub async fn send_composing(&self, target_jid_str: &str) -> Result<()> {
        let client = self.get_client().await?;
        let jid = resolve_target_jid(target_jid_str)?;
        client.chatstate().send_composing(&jid).await?;
        Ok(())
    }

    pub async fn send_paused(&self, target_jid_str: &str) -> Result<()> {
        let client = self.get_client().await?;
        let jid = resolve_target_jid(target_jid_str)?;
        client.chatstate().send_paused(&jid).await?;
        Ok(())
    }

    pub async fn send_text(&self, target_jid_str: &str, text: &str) -> Result<String> {
        self.send_text_with_id(target_jid_str, text, None).await
    }

    pub async fn send_text_with_id(
        &self,
        target_jid_str: &str,
        text: &str,
        stanza_id: Option<&str>,
    ) -> Result<String> {
        let client = self.get_client().await?;
        let jid = resolve_target_jid(target_jid_str)?;
        self.ensure_group_send_allowed(&jid).await?;

        let message = wa::Message::text(text.to_string());
        let message_id = stanza_id
            .and_then(|s| whatsapp_rust::MessageId::try_from(s.to_string()).ok())
            .unwrap_or_else(|| client.generate_message_id());
        let options = SendOptions::default().with_message_id(message_id.clone());
        let sent_row = self.sent_chat_row(&client, &jid, &message, message_id.as_str());
        let stored = self.store_outgoing_row(sent_row.as_ref());

        let req = whatsapp_rust::SendRequest::new(&jid, message).with_options(options);
        if let Err(e) = client.send(req).await {
            self.drop_outgoing_row(sent_row.as_ref(), stored);
            return Err(anyhow!("Send failed: {}", error_with_causes(&e)));
        }

        Ok(message_id.into_string())
    }

    pub async fn send_media(
        &self,
        target_jid_str: &str,
        data: Vec<u8>,
        file_name: &str,
        mime_type: &str,
        caption: Option<&str>,
        thumbnail: Option<Vec<u8>>,
        as_document: bool,
    ) -> Result<String> {
        self.send_media_with_id(
            target_jid_str,
            data,
            file_name,
            mime_type,
            caption,
            thumbnail,
            as_document,
            None,
        )
        .await
    }

    pub async fn send_media_with_id(
        &self,
        target_jid_str: &str,
        data: Vec<u8>,
        file_name: &str,
        mime_type: &str,
        caption: Option<&str>,
        thumbnail: Option<Vec<u8>>,
        as_document: bool,
        stanza_id: Option<&str>,
    ) -> Result<String> {
        use whatsapp_rust::download::MediaType;
        use whatsapp_rust::media::{
            DocumentOptions, ImageOptions, VideoOptions, document_message, image_message,
            video_message,
        };

        let client = self.get_client().await?;
        let jid = resolve_target_jid(target_jid_str)?;
        self.ensure_group_send_allowed(&jid).await?;

        let is_image = !as_document && mime_type.starts_with("image/");
        let is_video = !as_document && mime_type.starts_with("video/");

        let media_type = if is_image {
            MediaType::Image
        } else if is_video {
            MediaType::Video
        } else {
            MediaType::Document
        };

        let upload = client
            .upload(
                data,
                media_type,
                whatsapp_rust::upload::UploadOptions::default(),
            )
            .await
            .map_err(|e| anyhow!("Media upload failed: {}", e))?;

        let message = if is_image {
            let mut opts = ImageOptions::default();
            opts.caption = caption.map(ToString::to_string);
            opts.mimetype = Some(mime_type.to_string());
            opts.jpeg_thumbnail = thumbnail;
            image_message(upload, opts)
        } else if is_video {
            let mut opts = VideoOptions::default();
            opts.caption = caption.map(ToString::to_string);
            opts.mimetype = Some(mime_type.to_string());
            opts.jpeg_thumbnail = thumbnail;
            video_message(upload, opts)
        } else {
            let mut opts = DocumentOptions::default();
            opts.caption = caption.map(ToString::to_string);
            opts.file_name = Some(file_name.to_string());
            opts.mimetype = Some(mime_type.to_string());
            opts.jpeg_thumbnail = thumbnail;
            document_message(upload, opts)
        };

        let message_id = stanza_id
            .and_then(|s| whatsapp_rust::MessageId::try_from(s.to_string()).ok())
            .unwrap_or_else(|| client.generate_message_id());
        let options = SendOptions::default().with_message_id(message_id.clone());
        let sent_row = self.sent_chat_row(&client, &jid, &message, message_id.as_str());
        let stored = self.store_outgoing_row(sent_row.as_ref());
        let req = whatsapp_rust::SendRequest::new(&jid, message).with_options(options);
        if let Err(e) = client.send(req).await {
            self.drop_outgoing_row(sent_row.as_ref(), stored);
            return Err(anyhow!("Send media failed: {}", error_with_causes(&e)));
        }

        Ok(message_id.into_string())
    }

    /// Asks WhatsApp for a code that links the number, which notifies its phone. The code
    /// replaces one that was asked for before, for example with a mistyped number.
    pub async fn pair_with_phone(&self, phone: &str) -> Result<String> {
        let client = self.get_client().await?;
        if has_ended(&client) {
            return Err(anyhow!(
                "the account is not connecting to WhatsApp any more. Reset its pairing, then ask for a new code"
            ));
        }
        *self.pairing_code.write().await = None;
        client.cancel_pair_code().await;
        let valid_until = std::time::Instant::now() + PairCodeUtils::code_validity();
        let code = client
            .pair_with_code(whatsapp_rust::pair_code::PairCodeOptions {
                phone_number: phone.to_string(),
                ..Default::default()
            })
            .await
            .map_err(|e| anyhow!("Failed to pair with phone number: {}", e))?;
        *self.pairing_code.write().await = Some((code.clone(), valid_until));
        Ok(code)
    }

    pub fn session_db_path(&self) -> &Path {
        &self.session_db_path
    }

    pub async fn sync_contacts(&self) -> Result<()> {
        let client = self.get_client().await?;
        let archive = self.archive.clone();
        let session_path = self.session_db_path.clone();

        let _ = archive.sync_account_contacts(&self.account_id(), &session_path);

        tokio::spawn(async move {
            info!("Triggering WhatsApp peer AppState contact sync (CriticalUnblockLow)");
            let _ = client
                .resync_app_state(
                    [WAPatchName::CriticalUnblockLow],
                    AppStateResyncMode::Snapshot,
                )
                .await;
        });

        Ok(())
    }

    pub async fn get_contact_avatar_url(&self, jid_str: &str) -> Result<Option<String>> {
        let client = self.get_client().await?;
        let mut candidates = Vec::new();
        if let Ok(j) = jid_str.parse::<Jid>() {
            candidates.push(j);
        }
        if let Some((_, j)) = crate::pacing::normalize_phone_number(jid_str) {
            if let Ok(pj) = j.parse::<Jid>() {
                if !candidates.contains(&pj) {
                    candidates.push(pj);
                }
            }
        }
        if candidates.is_empty() {
            return Ok(None);
        }

        for jid in &candidates {
            let target = if jid.is_group() {
                ProfilePictureTarget::Group(jid)
            } else {
                ProfilePictureTarget::Contact(jid)
            };
            for ptype in [ProfilePictureType::Preview, ProfilePictureType::Full] {
                let req = ProfilePictureRequest::new(target, ptype);
                match client.pictures().lookup(req).await {
                    Ok(lookup) => {
                        if let Some(found) = lookup.into_found() {
                            let _ = self.archive.update_contact_avatar(jid_str, &found.url);
                            return Ok(Some(found.url));
                        }
                    }
                    Err(e) => {
                        debug!(
                            "Profile picture lookup for {:?} {:?} returned: {}",
                            jid, ptype, e
                        );
                    }
                }
            }
        }
        Ok(None)
    }
}

/// Group and personal chats: group listing and metadata, chat history, media and the send guard.
impl WhatsAppEngine {
    /// The client, or [`ChatError::Offline`] when the account is not connected.
    async fn connected_client(&self) -> Result<Arc<Client>> {
        if !self.is_connected().await {
            return Err(ChatError::Offline.into());
        }
        self.get_client().await
    }

    /// This number's own JIDs (phone-number JID first, then the LID), used to find it among
    /// group participants. Falls back to the stored identity while disconnected.
    pub async fn self_jids(&self) -> Vec<String> {
        let client = self.client.read().await.clone();
        let mut jids = Vec::with_capacity(2);
        let pn = client
            .as_ref()
            .and_then(|c| c.pn())
            .map(|pn| format!("{}@s.whatsapp.net", pn.user))
            .or_else(|| {
                self.read_stored_identity()
                    .0
                    .map(|phone| format!("{phone}@s.whatsapp.net"))
            });
        jids.extend(pn);
        if let Some(lid) = client.as_ref().and_then(|c| c.lid()) {
            jids.push(format!("{}@lid", lid.user));
        }
        jids
    }

    /// Refreshes the participating-groups list in the background when connected.
    fn spawn_group_list_refresh(self: &Arc<Self>) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            if !this.is_connected().await {
                return;
            }
            if let Err(e) = this.refresh_group_chats().await {
                warn!("Group chat list refresh failed: {e}");
            }
        });
    }

    /// Lists every group chat this number participates in and stores the list; groups no
    /// longer returned get `left_at`.
    pub async fn refresh_group_chats(&self) -> Result<Vec<GroupOverview>> {
        let client = self.connected_client().await?;
        let groups = client
            .groups()
            .list_participating()
            .await
            .map_err(|e| anyhow!("Failed to list group chats: {e}"))?;
        let overviews: Vec<_> = groups.iter().map(group_overview_row).collect();
        self.archive
            .sync_group_chat_overviews(&self.account_id(), &overviews, now_secs())?;
        Ok(groups)
    }

    /// Fetches a group chat's metadata and replaces its stored participants.
    pub async fn fetch_group_metadata(&self, group_jid: &str) -> Result<()> {
        let client = self.connected_client().await?;
        let jid = parse_group_jid(group_jid)?;
        let groups = client.groups();
        let mut meta = groups
            .fetch_metadata(&jid)
            .await
            .map_err(|e| anyhow!("Failed to fetch group chat metadata: {e}"))?;
        groups.resolve_participant_addresses(&mut meta).await;
        let self_jids = self.self_jids().await;
        let (metadata, participants) =
            group_metadata_rows(&meta, &self_jids, &mut JidResolver::new(self));
        self.archive.replace_group_chat_metadata(
            &self.account_id(),
            &metadata,
            &participants,
            now_secs(),
        )
    }

    /// Bytes and MIME type of a stored group message's attachment, or with `preview` of its
    /// preview picture: the picture itself for photos and stickers, a frame of a video, or a
    /// link's preview image. The thumbnail embedded in the message is only a tiny placeholder,
    /// so it is the fallback when the real picture cannot be fetched. A photo or video sent in
    /// HD serves its HD file unless `quality` asks for the standard one; previews always come
    /// from the standard file, which is smaller. Downloads are cached in the account folder;
    /// expired media opened full size is re-uploaded by the phone.
    pub async fn chat_media(
        &self,
        chat_jid: &str,
        message_id: &str,
        preview: bool,
        quality: MediaQuality,
    ) -> Result<(Vec<u8>, String)> {
        let jid = parse_chat_jid(chat_jid)?;
        let stored = self
            .archive
            .chat_message_media(&self.account_id(), &jid.to_string(), message_id)?
            .ok_or_else(|| ChatError::NotFound("The message is not stored".into()))?;
        // The stored message: `message_id` may name the second message of an HD photo.
        let message_id = stored.message_id.as_str();
        let message = stored
            .raw
            .as_deref()
            .and_then(|raw| codec::message_decode(raw).ok());
        let base = message.as_ref().map(shown_message);
        let not_found = |what: &str| -> anyhow::Error {
            ChatError::NotFound(format!("This message has no {what}")).into()
        };
        if !preview {
            let sources = attachment_sources(&stored, base, quality);
            let (bytes, source) = first_fetched(&sources, |s| {
                self.fetch_media(&jid, &s.message_id, &stored, &s.media, s.reupload)
            })
            .await?
            .ok_or_else(|| not_found("attachment"))?;
            return Ok((bytes, source.media.mime.clone()));
        }
        let picture = match stored.kind.as_str() {
            "image" | "sticker" => match base.and_then(StoredMediaRef::attachment) {
                Some(media) => self
                    .fetch_media(&jid, message_id, &stored, &media, false)
                    .await
                    .map(|bytes| (bytes, media.mime)),
                None => Err(not_found("picture")),
            },
            "video" => match base.and_then(StoredMediaRef::attachment) {
                Some(media) => self
                    .video_frame(&jid, message_id, &stored, &media)
                    .await
                    .map(|bytes| (bytes, "image/jpeg".to_string())),
                None => Err(not_found("video")),
            },
            _ => match base.and_then(StoredMediaRef::link_thumbnail) {
                Some(media) => self
                    .fetch_media(&jid, message_id, &stored, &media, false)
                    .await
                    .map(|bytes| (bytes, media.mime)),
                None => Err(not_found("preview")),
            },
        };
        match (picture, stored.thumbnail.filter(|t| !t.is_empty())) {
            (Ok(picture), _) => Ok(picture),
            (Err(_), Some(thumbnail)) => Ok((thumbnail, "image/jpeg".into())),
            (Err(e), None) => Err(e),
        }
    }

    /// `media`'s bytes from the cache, else from WhatsApp (then cached). With `reupload` an
    /// expired file is re-uploaded by the phone; without it a failure is remembered for this
    /// run, so previews of a long history do not wake the phone or retry the CDN.
    async fn fetch_media(
        &self,
        jid: &Jid,
        message_id: &str,
        stored: &StoredMedia,
        media: &StoredMediaRef,
        reupload: bool,
    ) -> Result<Vec<u8>> {
        let cache = self.media_cache_path(&jid.to_string(), message_id, media.cache_name);
        if let Ok(bytes) = tokio::fs::read(&cache).await {
            return Ok(bytes);
        }
        if !reupload && self.media_misses.lock().unwrap().contains(&cache) {
            return Err(
                ChatError::FetchFailed("WhatsApp no longer serves this file".into()).into(),
            );
        }
        let client = self.connected_client().await?;
        let _slot = self
            .media_downloads
            .acquire()
            .await
            .map_err(|e| anyhow!("{e}"))?;
        // Another request may have cached it while this one waited for a slot.
        if let Ok(bytes) = tokio::fs::read(&cache).await {
            return Ok(bytes);
        }
        let bytes = match media.download(&client, &media.direct_path).await {
            Ok(bytes) => bytes,
            Err(first) if reupload && media.reuploadable => {
                debug!(
                    "Media download for {message_id} failed ({first}); asking the phone to re-upload"
                );
                let direct_path = self
                    .reupload_media(
                        &client,
                        jid,
                        message_id,
                        &stored.sender_jid,
                        stored.from_me,
                        media,
                    )
                    .await
                    .map_err(|e| ChatError::FetchFailed(format!("{first}; re-upload: {e}")))?;
                media
                    .download(&client, &direct_path)
                    .await
                    .map_err(|e| ChatError::FetchFailed(e.to_string()))?
            }
            Err(e) => {
                if !reupload {
                    self.media_misses.lock().unwrap().insert(cache);
                }
                return Err(ChatError::FetchFailed(e.to_string()).into());
            }
        };
        if let Some(dir) = cache.parent() {
            let _ = tokio::fs::create_dir_all(dir).await;
        }
        if let Err(e) = tokio::fs::write(&cache, &bytes).await {
            warn!("Could not cache media {message_id}: {e}");
        }
        // Deleted for everyone or for this number while it downloaded: no copy may stay.
        if let Ok(None) =
            self.archive
                .chat_message_media(&self.account_id(), &jid.to_string(), message_id)
        {
            let _ = tokio::fs::remove_file(&cache).await;
        }
        Ok(bytes)
    }

    /// A JPEG frame of a stored video, cut with ffmpeg from the cached video (downloaded for
    /// it when needed; videos over [`VIDEO_PREVIEW_MAX_BYTES`] are not).
    async fn video_frame(
        &self,
        jid: &Jid,
        message_id: &str,
        stored: &StoredMedia,
        media: &StoredMediaRef,
    ) -> Result<Vec<u8>> {
        let chat = jid.to_string();
        let frame = self.media_cache_path(&chat, message_id, "preview");
        if let Ok(bytes) = tokio::fs::read(&frame).await {
            return Ok(bytes);
        }
        if self.media_misses.lock().unwrap().contains(&frame) {
            return Err(ChatError::FetchFailed("No preview frame".into()).into());
        }
        let result = async {
            if media.length > VIDEO_PREVIEW_MAX_BYTES {
                return Err(anyhow!("the video is too large to preview"));
            }
            self.fetch_media(jid, message_id, stored, media, false)
                .await?;
            let video = self.media_cache_path(&chat, message_id, media.cache_name);
            extract_video_frame(&video, &frame).await
        }
        .await;
        if result.is_err() {
            self.media_misses.lock().unwrap().insert(frame);
        }
        result
    }

    /// Asks the phone to upload expired media again; returns the new CDN path.
    async fn reupload_media(
        &self,
        client: &Arc<Client>,
        chat: &Jid,
        message_id: &str,
        sender_jid: &Option<String>,
        from_me: bool,
        media: &StoredMediaRef,
    ) -> Result<String> {
        use whatsapp_rust::{MediaRetryResult, MediaReuploadRequest, MessageId, MessageRef};
        let media_key: &[u8; 32] = media
            .media_key
            .as_slice()
            .try_into()
            .map_err(|_| anyhow!("invalid media key"))?;
        let sender = match sender_jid.as_deref().filter(|_| !from_me) {
            Some(raw) => Some(Jid::from_str(raw).map_err(|e| anyhow!("invalid sender: {e}"))?),
            None => None,
        };
        let target = MessageRef::new(
            chat,
            MessageId::new(message_id).map_err(|e| anyhow!("{e}"))?,
            sender.as_ref(),
            from_me,
        )
        .map_err(|e| anyhow!("{e}"))?;
        let request = MediaReuploadRequest { target, media_key };
        // The request times out on its own (30 s) when the phone is offline.
        let result = client
            .media_reupload()
            .request(&request)
            .await
            .map_err(|e| anyhow!("{e}"))?;
        match result {
            // The new `message_secret` is unused: WhatsApp Web decrypts re-uploads with the
            // original media key too.
            MediaRetryResult::Success { direct_path, .. } => Ok(direct_path),
            MediaRetryResult::NotFound => Err(anyhow!("the phone no longer has this file")),
            other => Err(anyhow!("the phone could not re-upload it ({other:?})")),
        }
    }

    /// `<account folder>/media/<chat>_<message id>.<kind>`.
    fn media_cache_path(&self, chat: &str, message_id: &str, kind: &str) -> PathBuf {
        let safe = |s: &str| -> String {
            s.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        };
        let dir = self
            .session_db_path
            .parent()
            .map(|p| p.join("media"))
            .unwrap_or_else(|| PathBuf::from("media"));
        dir.join(format!(
            "{}_{}.{kind}",
            safe(chat.split('@').next().unwrap_or(chat)),
            safe(message_id)
        ))
    }

    /// Asks the primary phone for up to `count` messages older than the oldest stored one.
    /// Returns as soon as the request is sent; the answer arrives as a history sync.
    pub async fn request_chat_history(&self, chat_jid: &str, count: i32) -> Result<MessageAnchor> {
        let client = self.connected_client().await?;
        let jid = parse_chat_jid(chat_jid)?;
        let account_id = self.account_id();
        let chat_jid = jid.to_string();
        // Without an anchor the phone leaves the request unanswered: one at "now" with no message
        // id was tried against a real phone and got no answer. The chat may be named by its
        // phone-number JID; a phone on LID addressing still answers (checked with a 1:1 chat).
        let anchor = self
            .archive
            .oldest_chat_message(&account_id, &chat_jid)?
            .ok_or(ChatError::NoAnchor)?;
        self.archive
            .mark_history_requested(&account_id, &chat_jid, now_millis())?;
        client
            // Despite its `Ms` name the field takes unix seconds (whatsmeow 5465030); with
            // milliseconds the phone answers with an empty page.
            .fetch_message_history(
                &jid,
                &anchor.message_id,
                anchor.from_me,
                anchor.timestamp_ms / 1000,
                count,
            )
            .await
            .map_err(|e| anyhow!("History sync request failed: {e}"))?;
        Ok(anchor)
    }

    /// Asks the primary phone for the history of every chat over a period: `days` days from
    /// `from` (unix seconds, a past date). With `from` alone, the period runs from that day to
    /// today; the phone's defaults apply to what is absent. Returns as
    /// soon as the request is sent. The phone answers with a response code (see
    /// [`FullSyncResponse`]); any history it shares arrives as history syncs. One request per
    /// account waits for an answer at a time.
    pub async fn request_full_history_sync(
        &self,
        from: Option<u64>,
        days: Option<u32>,
    ) -> Result<FullHistorySync> {
        if from == Some(0) {
            return Err(
                ChatError::Invalid("from must be a unix timestamp in seconds".into()).into(),
            );
        }
        if from.is_some_and(|from| from as i64 > now_secs()) {
            return Err(ChatError::Invalid("from must not be in the future".into()).into());
        }
        // A date alone means "since then": the days up to and including today.
        let days = match (from, days) {
            (Some(from), None) => Some(((now_secs() - from as i64) / 86_400 + 1) as u32),
            _ => days,
        };
        if let Some(days) = days
            && !(1..=MAX_FULL_SYNC_DAYS).contains(&days)
        {
            return Err(ChatError::Invalid(format!(
                "days must be between 1 and {MAX_FULL_SYNC_DAYS}"
            ))
            .into());
        }
        let client = self.connected_client().await?;
        let account_id = self.account_id();
        // Recorded before sending: the phone can answer before the send returns.
        let request_id = client.generate_message_id();
        let request = self.archive.begin_full_history_sync(
            &account_id,
            request_id.as_str(),
            from.map(|f| f as i64),
            days.map(i64::from),
            now_millis(),
        )?;
        if let Err(e) = client
            .request_full_history_sync_with_id(from, days, &request_id)
            .await
        {
            if let Err(cancel) = self
                .archive
                .cancel_full_history_sync(&account_id, request_id.as_str())
            {
                warn!("Failed to forget unsent full history sync request: {cancel}");
            }
            return Err(anyhow!("Full history sync request failed: {e:?}"));
        }
        info!(
            "Requested a full history sync from the phone of '{account_id}' (request {}, from {from:?}, days {days:?})",
            request_id.as_str()
        );
        Ok(request)
    }

    /// Stores the phone's answer to a full history sync request, matched by the request id it
    /// echoes, else by the stanza it answers.
    fn apply_full_history_sync_answer(&self, answer: &wa_events::FullHistorySyncOnDemandResponse) {
        let account_id = self.account_id();
        let response = answer
            .response_code
            .map(full_sync_response)
            .unwrap_or(FullSyncResponse::Unknown);
        let ids = [answer.request_id.as_deref(), answer.stanza_id.as_deref()];
        let mut matched = false;
        for id in ids.into_iter().flatten().filter(|id| !id.is_empty()) {
            match self.archive.record_full_history_sync_answer(
                &account_id,
                id,
                response,
                now_millis(),
            ) {
                Ok(true) => {
                    matched = true;
                    break;
                }
                Ok(false) => {}
                Err(e) => {
                    warn!("Failed to store the full history sync answer for {id}: {e}");
                    return;
                }
            }
        }
        if matched {
            info!(
                "The phone of '{account_id}' answered the full history sync request: {}",
                response.as_str()
            );
        } else {
            warn!(
                "Full history sync answer ({}) for an unknown request {:?} / stanza {:?}",
                response.as_str(),
                answer.request_id,
                answer.stanza_id
            );
        }
    }

    /// Rejects a send to a group chat this number cannot post to. The group list (and the
    /// metadata, for announcement-only groups) is fetched first when it is not cached yet.
    async fn ensure_group_send_allowed(&self, jid: &Jid) -> Result<()> {
        if !jid.is_group() {
            return Ok(());
        }
        if !self.is_connected().await {
            return Err(ChatError::Offline.into());
        }
        let account_id = self.account_id();
        let group = jid.to_string();
        if self
            .archive
            .group_chat_fetched_at(&account_id, &group)?
            .is_none()
            && let Err(e) = self.refresh_group_chats().await
        {
            warn!("Group chat list refresh before send failed: {e}");
        }
        let mut block = self.archive.group_send_block(&account_id, &group)?;
        if block.is_none()
            && matches!(
                self.archive.group_chat_fetched_at(&account_id, &group)?,
                Some(None)
            )
        {
            match self.fetch_group_metadata(&group).await {
                Ok(()) => block = self.archive.group_send_block(&account_id, &group)?,
                Err(e) => debug!("Group chat metadata fetch before send failed: {e}"),
            }
        }
        match block {
            Some(reason) => Err(ChatError::SendBlocked(reason).into()),
            None => Ok(()),
        }
    }

    /// The chat-message row for an outgoing message to a group or personal chat: `pending`
    /// until the server acks it.
    fn sent_chat_row(
        &self,
        client: &Client,
        jid: &Jid,
        message: &wa::Message,
        message_id: &str,
    ) -> Option<ChatMessageRow> {
        let own: Vec<String> = client
            .pn()
            .map(|pn| format!("{}@s.whatsapp.net", pn.user))
            .into_iter()
            .chain(client.lid().map(|lid| format!("{}@lid", lid.user)))
            .collect();
        let mut resolver = JidResolver::new(self);
        let chat_jid = Self::stored_chat_jid(jid, None, &own, &mut resolver)?;
        let envelope = MessageEnvelope {
            chat_jid,
            message_id: message_id.to_string(),
            sender_jid: client.pn().map(|pn| format!("{}@s.whatsapp.net", pn.user)),
            push_name: Some(client.push_name()).filter(|n| !n.trim().is_empty()),
            from_me: true,
            timestamp_ms: now_millis(),
            origin: MessageOrigin::Sent,
            status: Some(MessageStatus::Pending),
        };
        message_to_row(message, envelope, &mut resolver)
    }

    /// The stored chat `jid` names: the group, or the person's personal chat keyed by their
    /// phone-number JID when it is known (`alt` is a phone-number alias that came with `jid`).
    /// `None` for what is not a chat and for this number itself (`self_jids`).
    fn stored_chat_jid(
        jid: &Jid,
        alt: Option<&Jid>,
        self_jids: &[String],
        resolver: &mut JidResolver,
    ) -> Option<String> {
        let raw = jid.to_non_ad_string();
        match stored_chat_kind(&raw, self_jids)? {
            ChatKind::Group => Some(raw),
            ChatKind::Personal => {
                let chat = resolver.participant(jid, alt).0;
                (!self_jids.contains(&chat)).then_some(chat)
            }
        }
    }

    /// Stores an outgoing message before it is sent, so its server ack and receipts find it,
    /// and remembers its chat for the ack. `true` when the row is new.
    fn store_outgoing_row(&self, row: Option<&ChatMessageRow>) -> bool {
        let Some(row) = row else { return false };
        self.pending_sends
            .lock()
            .unwrap()
            .insert(row.message_id.clone(), row.chat_jid.clone());
        match self
            .archive
            .insert_chat_messages(&self.account_id(), std::slice::from_ref(row))
        {
            Ok(inserted) => inserted > 0,
            Err(e) => {
                warn!("Failed to store sent chat message: {e}");
                false
            }
        }
    }

    /// Forgets a send that failed, and removes the row [`Self::store_outgoing_row`] stored for
    /// it (`stored`).
    fn drop_outgoing_row(&self, row: Option<&ChatMessageRow>, stored: bool) {
        let Some(row) = row else { return };
        self.pending_sends.lock().unwrap().remove(&row.message_id);
        if stored
            && let Err(e) =
                self.archive
                    .delete_chat_message(&self.account_id(), &row.chat_jid, &row.message_id)
        {
            warn!("Failed to remove the unsent chat message: {e}");
        }
    }

    /// Stores live group and personal messages (`origin = 'live'`; own ones from the other
    /// devices of this number count as `sent`), and applies the revokes and edits among them to
    /// the messages they name. A personal chat is keyed by the person's phone-number JID when it
    /// is known, and a chat stored under their LID so far is merged into it. An unknown group
    /// triggers a list refresh.
    fn store_live_chat_messages(
        self: &Arc<Self>,
        messages: &[wa_events::InboundMessage],
        self_jids: &[String],
    ) {
        let mut resolver = JidResolver::new(self);
        // (LID chat, phone-number chat) pairs learned from this batch.
        let mut merges = HashSet::new();
        let mut changes = Vec::new();
        let rows: Vec<ChatMessageRow> = messages
            .iter()
            .filter_map(|m| {
                let source = &m.info.source;
                let raw_chat = source.chat.to_non_ad_string();
                let chat_jid = match stored_chat_kind(&raw_chat, self_jids)? {
                    ChatKind::Group => raw_chat,
                    ChatKind::Personal => {
                        // The phone-number alias of the other person: the sender's, or for
                        // this number's own messages the recipient's.
                        let alt = if source.is_from_me {
                            source.recipient_alt.as_ref()
                        } else {
                            source.sender_alt.as_ref()
                        };
                        let chat = resolver.participant(&source.chat, alt).0;
                        if self_jids.contains(&chat) {
                            return None;
                        }
                        if chat != raw_chat {
                            merges.insert((raw_chat, chat.clone()));
                        }
                        chat
                    }
                };
                let sender_jid = resolver
                    .participant(&source.sender, source.sender_alt.as_ref())
                    .0;
                let timestamp_ms = m.info.timestamp.as_millis();
                if let Some((target_id, kind)) = change_of(&m.message) {
                    let wire = sender_wire_jids(
                        &source.sender,
                        source.sender_alt.as_ref(),
                        source.is_from_me,
                        self_jids,
                    );
                    changes.push(MessageChange {
                        chat_jid,
                        target_id,
                        author: ChangeAuthor {
                            from_me: source.is_from_me,
                            jids: known_jids(Some(&sender_jid), &wire),
                        },
                        at_ms: timestamp_ms,
                        kind: with_wire_jids(kind, wire),
                    });
                    return None;
                }
                let envelope = MessageEnvelope {
                    chat_jid,
                    message_id: m.info.id.as_str().to_string(),
                    sender_jid: Some(sender_jid),
                    push_name: Some(m.info.push_name.to_string()).filter(|n| !n.trim().is_empty()),
                    from_me: source.is_from_me,
                    timestamp_ms,
                    origin: MessageOrigin::Live,
                    status: source.is_from_me.then_some(MessageStatus::Sent),
                };
                message_to_row(&m.message, envelope, &mut resolver)
            })
            .collect();
        if rows.is_empty() && changes.is_empty() {
            return;
        }
        let account_id = self.account_id();
        // Listed before the messages are stored, so an own message reads its new group up to it.
        let now = now_secs();
        let groups: HashSet<&str> = rows
            .iter()
            .map(|r| r.chat_jid.as_str())
            .filter(|jid| chat_kind(jid) == Some(ChatKind::Group))
            .collect();
        let inserted = groups
            .into_iter()
            .filter(|jid| {
                self.archive
                    .ensure_group_chat(&account_id, jid, now)
                    .unwrap_or(false)
            })
            .count();
        if let Err(e) = self.archive.insert_chat_messages(&account_id, &rows) {
            warn!("Failed to store live chat messages: {e}");
            return;
        }
        if let Err(e) = self.archive.apply_message_changes(&account_id, &changes) {
            warn!("Failed to apply deletions and edits of chat messages: {e}");
        }
        self.purge_media_cache();
        for (lid, pn) in merges {
            if let Err(e) = self.archive.merge_personal_chat(&account_id, &lid, &pn) {
                warn!("Failed to merge chat {lid} into {pn}: {e}");
            }
        }
        if inserted > 0 {
            // Seen before it was listed.
            self.spawn_group_list_refresh();
        }
    }

    /// A message this number deleted for itself on another device: removed here too (or, when
    /// it is not stored yet, once it is).
    fn apply_delete_for_me(
        &self,
        update: &wa_events::DeleteMessageForMeUpdate,
        self_jids: &[String],
    ) {
        let Some(chat_jid) = Self::stored_chat_jid(
            &update.chat_jid,
            None,
            self_jids,
            &mut JidResolver::new(self),
        ) else {
            return;
        };
        let change = MessageChange {
            chat_jid,
            target_id: update.message_id.clone(),
            author: ChangeAuthor {
                from_me: true,
                jids: Vec::new(),
            },
            at_ms: update
                .action_timestamp
                .unwrap_or(update.timestamp)
                .as_millis(),
            kind: ChangeKind::Remove,
        };
        if let Err(e) = self
            .archive
            .apply_message_changes(&self.account_id(), &[change])
        {
            warn!("Failed to remove a message deleted on another device: {e}");
        }
        self.purge_media_cache();
    }

    /// Deletes the cached files the archive queued: of messages deleted for everyone or for
    /// this number, and the link preview pictures of edited messages.
    fn purge_media_cache(&self) {
        let purges = match self.archive.take_media_purges(&self.account_id()) {
            Ok(purges) => purges,
            Err(e) => {
                warn!("Failed to read the cached media to delete: {e}");
                return;
            }
        };
        for (chat, message_id) in purges {
            for kind in ["media", "preview"] {
                let path = self.media_cache_path(&chat, &message_id, kind);
                if let Err(e) = std::fs::remove_file(&path)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    warn!("Could not delete the cached media of {message_id}: {e}");
                }
                self.media_misses.lock().unwrap().remove(&path);
            }
        }
    }

    /// Deletes a stored message for everyone (`deletion`: as its sender, or as a group admin
    /// for someone else's message, see [`deletion_for_everyone`]), then erases it here.
    /// WhatsApp checks the rights again. Returns the message as it shows now.
    pub async fn delete_message_for_everyone(
        &self,
        target: &MessageTarget,
        deletion: Deletion,
    ) -> Result<ChatMessage> {
        let client = self.connected_client().await?;
        let chat = parse_chat_jid(&target.chat_jid)?;
        let revoke = match deletion {
            Deletion::Sender => RevokeType::Sender,
            Deletion::Admin => {
                // The revoke names the author as the message's key did: in the group's
                // namespace.
                let lid = group_uses_lid(&client, &chat).await;
                let original_sender = match target.sender_jid.as_deref() {
                    Some(sender) => wire_member(&client, sender, lid).await,
                    None => None,
                }
                .ok_or_else(|| {
                    ChatError::NotAllowed("The sender of this message is not known".into())
                })?;
                RevokeType::Admin { original_sender }
            }
        };
        client
            .revoke_message_raw(chat, target.message_id.clone(), revoke)
            .await
            .map_err(|e| ChatError::FetchFailed(format!("Deleting the message failed: {e}")))?;
        let message = self
            .archive
            .delete_chat_message_for_everyone(
                &self.account_id(),
                &target.chat_jid,
                &target.message_id,
                deletion,
            )?
            .ok_or_else(|| ChatError::NotFound("The message is not stored".into()))?;
        self.purge_media_cache();
        Ok(message)
    }

    /// Deletes a stored message for this number on all its devices (they delete its media
    /// too), then removes it here. Returns its row id.
    pub async fn delete_message_for_me(&self, target: &MessageTarget) -> Result<i64> {
        let client = self.connected_client().await?;
        let chat = parse_chat_jid(&target.chat_jid)?;
        // Named as a read sync names messages: a group's members in its namespace, a personal
        // chat by the LID once this number moved its personal chats to LIDs.
        let (wire_chat, sender) = if chat.is_group() {
            let sender = match target.sender_jid.as_deref().filter(|_| !target.from_me) {
                Some(sender) => {
                    let lid = group_uses_lid(&client, &chat).await;
                    wire_member(&client, sender, lid).await
                }
                None => None,
            };
            (chat, sender)
        } else {
            let lid = client.is_lid_migrated().await;
            (wire_jid(&client, &chat, lid).await, None)
        };
        let id = MessageId::new(target.message_id.as_str()).map_err(|e| anyhow!("{e}"))?;
        let reference = MessageRef::new(&wire_chat, id, sender.as_ref(), target.from_me)
            .map_err(|e| anyhow!("{e}"))?;
        client
            .chat_actions()
            .delete_message_for_me(&reference, true, Some(target.timestamp_ms / 1000))
            .await
            .map_err(|e| ChatError::FetchFailed(format!("Syncing the deletion failed: {e}")))?;
        let row = self
            .archive
            .delete_chat_message_for_me(&self.account_id(), &target.chat_jid, &target.message_id)?
            .ok_or_else(|| ChatError::NotFound("The message is not stored".into()))?;
        self.purge_media_cache();
        Ok(row)
    }

    /// Replaces the text or caption of an own stored message with `text` (see
    /// [`check_editable`]), then shows the edit here. Returns the message as it shows now.
    pub async fn edit_message(&self, target: &MessageTarget, text: &str) -> Result<ChatMessage> {
        let client = self.connected_client().await?;
        let chat = parse_chat_jid(&target.chat_jid)?;
        let content = edited_content(&target.kind, text);
        let id = MessageId::new(target.message_id.as_str()).map_err(|e| anyhow!("{e}"))?;
        let reference = MessageRef::new(&chat, id, None, true).map_err(|e| anyhow!("{e}"))?;
        client
            .edit_message(EditRequest::new(reference, content.clone()))
            .await
            .map_err(|e| ChatError::FetchFailed(format!("Editing the message failed: {e}")))?;
        let message = self
            .archive
            .edit_own_chat_message(
                &self.account_id(),
                &target.chat_jid,
                &target.message_id,
                &content,
                now_millis(),
            )?
            .ok_or_else(|| ChatError::NotFound("The message is not stored".into()))?;
        self.purge_media_cache();
        Ok(message)
    }

    /// Applies a receipt for messages of a stored chat: a member got, read or played own
    /// messages (their ticks), this number read or played the chat on another of its devices
    /// (the chat's read point moves), or the server refused an own message. Receipts of status
    /// updates and of this number's other devices getting its own messages are skipped.
    fn apply_receipt(&self, receipt: &wa_events::Receipt, self_jids: &[String]) {
        let source = &receipt.source;
        let mut resolver = JidResolver::new(self);
        // In a personal chat the receipt of the other person names them as the chat.
        let alt = source.sender_alt.as_ref().filter(|_| !source.is_from_me);
        let Some(chat) = Self::stored_chat_jid(&source.chat, alt, self_jids, &mut resolver) else {
            return;
        };
        let ids: Vec<String> = receipt
            .message_ids
            .iter()
            .map(|id| id.as_str().to_string())
            .collect();
        let account_id = self.account_id();
        let at_ms = receipt.timestamp.as_millis();
        let kind = match &receipt.r#type {
            ReceiptType::ReadSelf | ReceiptType::PlayedSelf => {
                if let Err(e) = self
                    .archive
                    .apply_self_read(&account_id, &chat, &ids, at_ms)
                {
                    warn!("Failed to apply a read of {chat} on another device: {e}");
                }
                return;
            }
            ReceiptType::ServerError => {
                if let Err(e) = self.archive.raise_message_status(
                    &account_id,
                    &chat,
                    &ids,
                    MessageStatus::Error,
                ) {
                    warn!("Failed to store a message error in {chat}: {e}");
                }
                return;
            }
            ReceiptType::Delivered => ReceiptKind::Delivered,
            ReceiptType::Read => ReceiptKind::Read,
            ReceiptType::Played => ReceiptKind::Played,
            _ => return,
        };
        let member = resolver
            .participant(&source.sender, source.sender_alt.as_ref())
            .0;
        if self_jids.contains(&member) {
            return;
        }
        if let Err(e) =
            self.archive
                .apply_member_receipts(&account_id, &chat, &member, &ids, kind, at_ms)
        {
            warn!("Failed to store receipts in {chat}: {e}");
        }
    }

    /// The server's answer to a message this device sent: `sent`, or `error` when it refused
    /// the message. Acks of other stanzas (receipts, notifications) are skipped.
    fn apply_server_ack(&self, ack: &wa_events::ServerAck, self_jids: &[String]) {
        if ack.class.as_deref().is_some_and(|class| class != "message") {
            return;
        }
        let sent_to = self.pending_sends.lock().unwrap().remove(&ack.id);
        // A send from before a restart: the chat the ack names.
        let Some(chat) = sent_to.or_else(|| {
            let from = ack.from.as_ref()?;
            Self::stored_chat_jid(from, None, self_jids, &mut JidResolver::new(self))
        }) else {
            return;
        };
        let status = if ack.error.is_some() {
            MessageStatus::Error
        } else {
            MessageStatus::Sent
        };
        if let Err(e) = self.archive.raise_message_status(
            &self.account_id(),
            &chat,
            std::slice::from_ref(&ack.id),
            status,
        ) {
            warn!("Failed to store the server ack of a message in {chat}: {e}");
        }
    }

    /// A chat marked read or unread on another device of this number. A read moves the read
    /// point to the newest message it covers, else to when it was made.
    fn apply_chat_read_sync(&self, update: &wa_events::MarkChatAsReadUpdate, self_jids: &[String]) {
        let Some(read) = update.action.read else {
            return;
        };
        let Some(chat) =
            Self::stored_chat_jid(&update.jid, None, self_jids, &mut JidResolver::new(self))
        else {
            return;
        };
        let account_id = self.account_id();
        let stored = if read {
            let upto = update
                .action
                .message_range
                .as_option()
                .and_then(|range| range.last_message_timestamp)
                .filter(|ts| *ts > 0)
                .map(unix_ms)
                .unwrap_or_else(|| {
                    update
                        .action_timestamp
                        .unwrap_or(update.timestamp)
                        .as_millis()
                });
            self.archive
                .mark_chat_read_upto(&account_id, &chat, Some(upto))
        } else {
            self.archive.mark_chat_unread(&account_id, &chat)
        };
        if let Err(e) = stored {
            warn!("Failed to apply the read state of {chat} from another device: {e}");
        }
    }

    /// Marks a stored chat read: syncs the read to the other devices of this number, sends
    /// read receipts for its unread incoming messages (blue ticks; in a personal chat the
    /// library sends self-only receipts instead when this number turned read receipts off) and
    /// moves the read point to the newest stored message. With `read` false, marks it unread
    /// on every device instead. This is the only place read receipts are sent from.
    pub async fn mark_chat_read(&self, chat_jid: &str, read: bool) -> Result<ChatReadOutcome> {
        let account_id = self.account_id();
        let not_found = || -> anyhow::Error {
            ChatError::NotFound(format!(
                "Chat '{chat_jid}' is not stored for account '{account_id}'"
            ))
            .into()
        };
        if self
            .archive
            .chat_read_state(&account_id, chat_jid)?
            .is_none()
        {
            return Err(not_found());
        }
        let client = self.connected_client().await?;
        let jid = parse_chat_jid(chat_jid)?;
        // WhatsApp addresses a group's members in the group's namespace, and a personal chat by
        // the LID once this number moved its personal chats to LIDs.
        let (wire_chat, members_lid) = if jid.is_group() {
            let lid = group_uses_lid(&client, &jid).await;
            (jid, lid)
        } else {
            let lid = client.is_lid_migrated().await;
            (wire_jid(&client, &jid, lid).await, None)
        };
        let latest = self.archive.latest_chat_message(&account_id, chat_jid)?;
        let latest_sender = match &latest {
            Some(m) if !m.from_me && wire_chat.is_group() => match m.sender_jid.as_deref() {
                Some(sender) => wire_member(&client, sender, members_lid).await,
                None => None,
            },
            _ => None,
        };
        let range = latest
            .as_ref()
            .map(|m| read_range(&wire_chat, m, latest_sender.as_ref()));
        client
            .chat_actions()
            .mark_chat_as_read(&wire_chat, read, range)
            .await
            .map_err(|e| ChatError::FetchFailed(format!("Syncing the read state failed: {e}")))?;

        if !read {
            self.archive.mark_chat_unread(&account_id, chat_jid)?;
            let state = self
                .archive
                .chat_read_state(&account_id, chat_jid)?
                .ok_or_else(not_found)?;
            return Ok(ChatReadOutcome {
                unread_count: state.unread_count,
                marked_unread: true,
                receipts_sent: None,
            });
        }

        let unread = self.archive.unread_messages(&account_id, chat_jid)?;
        // One batch per sender in a group chat, where each receipt names the sender.
        let mut batches: Vec<(Option<&str>, Vec<&str>)> = Vec::new();
        for m in &unread {
            let sender = if wire_chat.is_group() {
                match m.sender_jid.as_deref() {
                    Some(sender) => Some(sender),
                    None => continue,
                }
            } else {
                None
            };
            match batches.iter_mut().find(|(s, _)| *s == sender) {
                Some((_, ids)) => ids.push(&m.message_id),
                None => batches.push((sender, vec![&m.message_id])),
            }
        }
        let mut receipts_sent = 0;
        for (sender, ids) in batches {
            let participant = match sender {
                Some(sender) => match wire_member(&client, sender, members_lid).await {
                    Some(participant) => Some(participant),
                    None => continue,
                },
                None => None,
            };
            client
                .mark_as_read(&wire_chat, participant.as_ref(), &ids)
                .await
                .map_err(|e| {
                    ChatError::FetchFailed(format!("Sending read receipts failed: {e}"))
                })?;
            receipts_sent += ids.len();
        }
        self.archive.mark_chat_read(&account_id, chat_jid)?;
        Ok(ChatReadOutcome {
            unread_count: 0,
            marked_unread: false,
            receipts_sent: Some(receipts_sent),
        })
    }

    /// Stores the group and personal conversations of a history sync (initial or on-demand),
    /// then merges LID chats whose phone number is now known. Blocking: inflates and decodes
    /// the payload. Returns how many messages were new.
    fn ingest_history_sync(
        &self,
        sync: &wa_events::LazyHistorySync,
        self_jids: &[String],
    ) -> Result<usize> {
        let account_id = self.account_id();
        let mut resolver = JidResolver::new(self);
        let mut stream = sync.stream();
        let mut stored = 0;
        let mut chats = 0;
        while let Some(bytes) = stream
            .next_conversation_bytes()
            .map_err(|e| anyhow!("History sync decode failed: {e}"))?
        {
            // Skip what is not a chat (status, broadcast lists, newsletters, this number
            // itself) without decoding its messages.
            if let Some(id) = conversation_id(bytes)
                && stored_chat_kind(id, self_jids).is_none()
            {
                debug!(
                    "History sync (type {}): skipping chat {id}",
                    sync.sync_type()
                );
                continue;
            }
            let conversation = codec::conversation_decode(bytes)
                .map_err(|e| anyhow!("History sync conversation decode failed: {e}"))?;
            chats += 1;
            stored += self.ingest_history_conversation(
                &account_id,
                &conversation,
                sync.sync_type(),
                self_jids,
                &mut resolver,
            )?;
        }
        self.merge_resolved_lid_chats();
        self.purge_media_cache();
        // Every part but a per-chat answer: the backfill after linking, or history a full sync
        // request brought.
        if sync.sync_type() != wa::history_sync::HistorySyncType::ON_DEMAND as i32 {
            info!(
                "History sync part {:?} (type {}, {:?}%): {chats} chats, {stored} new messages",
                sync.chunk_order(),
                sync.sync_type(),
                sync.progress()
            );
            let now = now_millis();
            if let Err(e) = self
                .archive
                .count_full_history_sync_messages(&account_id, stored, now)
            {
                warn!("Failed to count full history sync messages: {e}");
            }
            if let Err(e) =
                self.archive
                    .record_history_sync_part(&account_id, sync.progress(), stored, now)
            {
                warn!("Failed to record history sync progress: {e}");
            }
        }
        Ok(stored)
    }

    /// Stores one history-sync conversation, and applies the revokes and edits it lists to the
    /// messages they name. Returns how many messages were new.
    fn ingest_history_conversation(
        &self,
        account_id: &str,
        conversation: &wa::Conversation,
        sync_type: i32,
        self_jids: &[String],
        resolver: &mut JidResolver,
    ) -> Result<usize> {
        let read = history_read_state(conversation, sync_type);
        let (chat_jid, inserted) = match stored_chat_kind(&conversation.id, self_jids) {
            None => return Ok(0),
            Some(ChatKind::Group) => {
                let info = history_group_info(conversation, self_jids, resolver);
                let (rows, changes) =
                    history_message_rows(conversation, &conversation.id, None, self_jids, resolver);
                let inserted = self.archive.ingest_group_chat_history(
                    account_id,
                    &info,
                    &rows,
                    read.as_ref(),
                    now_secs(),
                )?;
                self.archive.apply_message_changes(account_id, &changes)?;
                (conversation.id.clone(), inserted)
            }
            Some(ChatKind::Personal) => {
                let pn = conversation
                    .pn_jid
                    .as_deref()
                    .and_then(normalize_user_jid)
                    .filter(|j| j.ends_with("@s.whatsapp.net"))
                    .filter(|j| chat_kind(j) == Some(ChatKind::Personal));
                let chat_jid = pn.unwrap_or_else(|| resolver.canonical(&conversation.id).0);
                if self_jids.contains(&chat_jid) {
                    return Ok(0);
                }
                let (rows, changes) = history_message_rows(
                    conversation,
                    &chat_jid,
                    Some(&chat_jid),
                    self_jids,
                    resolver,
                );
                let name = [&conversation.name, &conversation.display_name]
                    .into_iter()
                    .filter_map(|n| n.as_deref().map(str::trim))
                    .find(|n| !n.is_empty());
                let inserted = self.archive.ingest_personal_chat_history(
                    account_id,
                    &chat_jid,
                    name,
                    &rows,
                    read.as_ref(),
                )?;
                self.archive.apply_message_changes(account_id, &changes)?;
                if chat_jid != conversation.id {
                    self.archive
                        .merge_personal_chat(account_id, &conversation.id, &chat_jid)?;
                }
                (chat_jid, inserted)
            }
        };
        let status = conversation
            .end_of_history_transfer_type
            .map(history_status_name);
        debug!(
            "History sync (type {sync_type}) for {chat_jid}: {} messages, {inserted} new, end of transfer: {status:?}",
            conversation.messages.len(),
        );
        if sync_type == wa::history_sync::HistorySyncType::ON_DEMAND as i32 {
            self.archive.record_history_answer(
                account_id,
                &chat_jid,
                now_millis(),
                inserted,
                status,
            )?;
        }
        Ok(inserted)
    }

    /// Merges every stored LID chat whose phone number is now known (`lid_pn_mapping`) into
    /// that number's chat.
    fn merge_resolved_lid_chats(&self) {
        let account_id = self.account_id();
        let lids = match self.archive.lid_personal_chats(&account_id) {
            Ok(lids) => lids,
            Err(e) => {
                warn!("Failed to list LID chats: {e}");
                return;
            }
        };
        for lid in lids {
            let Some((pn, _)) = self.resolve_contact_identity(&lid) else {
                continue;
            };
            if let Err(e) = self.archive.merge_personal_chat(&account_id, &lid, &pn) {
                warn!("Failed to merge chat {lid} into {pn}: {e}");
            }
        }
    }
}

/// What a history conversation's end-of-transfer state says is left on the phone. "More
/// remain on primary" after an on-demand page means the next request can fetch them.
fn history_status_name(kind: wa::conversation::EndOfHistoryTransferType) -> &'static str {
    use wa::conversation::EndOfHistoryTransferType as T;
    match kind {
        T::COMPLETE_AND_NO_MORE_MESSAGE_REMAIN_ON_PRIMARY => "complete",
        T::COMPLETE_ON_DEMAND_SYNC_WITH_MORE_MSG_ON_PRIMARY_BUT_NO_ACCESS => "no_access",
        _ => "more_available",
    }
}

/// Longest period a full history sync request, or the history asked for at linking, may span,
/// in days.
pub const MAX_FULL_SYNC_DAYS: u32 = 3650;

/// Days of history the phone is asked for when a number is linked, unless the account sets
/// another; WhatsApp's Windows app asks for the same.
pub const DEFAULT_LINK_HISTORY_DAYS: u32 = 365;

fn full_sync_response(
    code: wa::message::peer_data_operation_request_response_message::peer_data_operation_result::FullHistorySyncOnDemandResponseCode,
) -> FullSyncResponse {
    use wa::message::peer_data_operation_request_response_message::peer_data_operation_result::FullHistorySyncOnDemandResponseCode as C;
    match code {
        C::REQUEST_SUCCESS => FullSyncResponse::Success,
        C::REQUEST_TIME_EXPIRED => FullSyncResponse::TimeExpired,
        C::DECLINED_SHARING_HISTORY => FullSyncResponse::Declined,
        C::GENERIC_ERROR => FullSyncResponse::GenericError,
        C::ERROR_REQUEST_ON_NON_SMB_PRIMARY => FullSyncResponse::NotBusiness,
        C::ERROR_HOSTED_DEVICE_NOT_CONNECTED => FullSyncResponse::HostedDeviceNotConnected,
        C::ERROR_HOSTED_DEVICE_LOGIN_TIME_NOT_SET => FullSyncResponse::HostedDeviceLoginTimeNotSet,
        C::ERROR_MULTI_PROVIDER_NOT_CONFIGURED => FullSyncResponse::MultiProviderNotConfigured,
        _ => FullSyncResponse::Unknown,
    }
}

/// Canonicalizes JIDs (LID → phone-number JID through the session's `lid_pn_mapping`),
/// caching lookups for one batch. Unresolvable LIDs stay as they are.
struct JidResolver<'a> {
    engine: &'a WhatsAppEngine,
    cache: HashMap<String, (String, Option<String>)>,
}

impl<'a> JidResolver<'a> {
    fn new(engine: &'a WhatsAppEngine) -> Self {
        Self {
            engine,
            cache: HashMap::new(),
        }
    }

    /// `(canonical JID, "+<digits>" phone)` for a raw JID string.
    fn canonical(&mut self, raw: &str) -> (String, Option<String>) {
        if let Some(hit) = self.cache.get(raw) {
            return hit.clone();
        }
        let resolved = self
            .engine
            .resolve_contact_identity(raw)
            .unwrap_or_else(|| {
                let jid = normalize_user_jid(raw).unwrap_or_else(|| raw.trim().to_string());
                (jid, None)
            });
        self.cache.insert(raw.to_string(), resolved.clone());
        resolved
    }

    /// A participant or sender, preferring its phone-number alias (`*_pn` / `sender_alt`).
    fn participant(&mut self, jid: &Jid, alt: Option<&Jid>) -> (String, Option<String>) {
        let pn = if jid.is_pn() {
            Some(jid)
        } else {
            alt.filter(|a| a.is_pn())
        };
        match pn {
            Some(pn) => (
                format!("{}@s.whatsapp.net", pn.user),
                Some(format!("+{}", pn.user)),
            ),
            None => self.canonical(&jid.to_non_ad_string()),
        }
    }
}

/// Who sent a chat message, and where and when.
struct MessageEnvelope {
    chat_jid: String,
    message_id: String,
    sender_jid: Option<String>,
    push_name: Option<String>,
    from_me: bool,
    timestamp_ms: i64,
    origin: MessageOrigin,
    /// Where an own message got to, when known.
    status: Option<MessageStatus>,
}

impl MessageEnvelope {
    fn into_row(self, kind: &'static str, body: Option<String>) -> ChatMessageRow {
        ChatMessageRow {
            chat_jid: self.chat_jid,
            message_id: self.message_id,
            sender_jid: self.sender_jid,
            push_name: self.push_name,
            from_me: self.from_me,
            timestamp_ms: self.timestamp_ms,
            kind,
            body,
            file_name: None,
            mime_type: None,
            thumbnail: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            raw: None,
            origin: self.origin,
            status: self.status,
            receipts: Vec::new(),
            child_of: None,
            deleted: None,
            edited_ms: None,
        }
    }
}

/// Longest quoted-message preview stored with a reply.
const QUOTED_BODY_MAX_CHARS: usize = 200;

/// Maps a message to a chat-message row: kind, text or caption, file name, MIME type,
/// embedded JPEG thumbnail, quoted reply, the message it completes (the second message of an HD
/// photo or video, or a motion photo's video) and the encoded message. `None` for messages a
/// chat does not show (protocol messages, bare sender-key distributions).
fn message_to_row(
    message: &wa::Message,
    envelope: MessageEnvelope,
    resolver: &mut JidResolver,
) -> Option<ChatMessageRow> {
    let base = shown_message(message);
    let shown = shown_content(base)?;
    let reaction = base.reaction_message.as_option();
    let mut row = envelope.into_row(shown.kind, shown.body);
    row.file_name = shown.file_name;
    row.mime_type = shown.mime_type;
    row.thumbnail = shown.thumbnail;
    if let Some(target) = reaction.and_then(|r| r.key.as_option()) {
        row.quoted_id = target.id.clone();
    } else if let Some(context) = base.context_info().or_else(|| message.context_info()) {
        row.quoted_id = context.stanza_id.clone().filter(|id| !id.is_empty());
        row.quoted_sender = context
            .participant
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(|p| resolver.canonical(p).0);
        row.quoted_body = context.quoted_message.as_option().and_then(|quoted| {
            shown_content(shown_message(quoted))
                .and_then(|c| c.body)
                .map(|text| truncate_chars(&text, QUOTED_BODY_MAX_CHARS))
        });
    }
    row.child_of = media_child_of(message);
    row.raw = Some(codec::message_to_vec(message));
    Some(row)
}

/// Which file of a photo or video sent in HD a full-size media request serves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaQuality {
    /// The HD file, or the standard one when the message has no HD file or WhatsApp no longer
    /// serves it.
    #[default]
    Hd,
    /// The standard file.
    Sd,
}

/// One file a full-size media request can serve.
struct AttachmentSource {
    /// The message the file belongs to (cache name and re-upload requests).
    message_id: String,
    media: StoredMediaRef,
    /// Ask the phone to upload the file again when WhatsApp no longer serves it.
    reupload: bool,
}

/// The files a full-size request for `stored` (whose message unwrapped is `base`) tries, best
/// first: its better-quality files in the archive's order (an original-quality photo, then the
/// HD one; for a video the HD file, the streamed HD file, then the original), then the standard
/// file. Only the first may be re-uploaded by the phone when expired; the others come from the
/// cache or WhatsApp's servers (a phone that could not upload one file again would not upload
/// another either, and asking again adds a wait each time). With [`MediaQuality::Sd`] only the
/// standard file. HEVC and AV1 copies are never served: browsers may not play them.
fn attachment_sources(
    stored: &StoredMedia,
    base: Option<&wa::Message>,
    quality: MediaQuality,
) -> Vec<AttachmentSource> {
    let better = stored
        .hd
        .iter()
        .filter(|_| quality == MediaQuality::Hd)
        .filter_map(|hd| {
            let message = codec::message_decode(&hd.raw).ok()?;
            Some((
                hd.message_id.clone(),
                StoredMediaRef::attachment(shown_message(&message))?,
            ))
        });
    let standard = base
        .and_then(StoredMediaRef::attachment)
        .map(|media| (stored.message_id.clone(), media));
    better
        .chain(standard)
        .enumerate()
        .map(|(i, (message_id, media))| AttachmentSource {
            message_id,
            media,
            reupload: i == 0,
        })
        .collect()
}

/// The bytes `fetch` gets for the first of `sources` it can, with that source; `None` without
/// sources. When every one fails, the last failure.
async fn first_fetched<'a, F, Fut>(
    sources: &'a [AttachmentSource],
    mut fetch: F,
) -> Result<Option<(Vec<u8>, &'a AttachmentSource)>>
where
    F: FnMut(&'a AttachmentSource) -> Fut,
    Fut: Future<Output = Result<Vec<u8>>>,
{
    let mut failure = None;
    for source in sources {
        match fetch(source).await {
            Ok(bytes) => return Ok(Some((bytes, source))),
            Err(e) => {
                debug!("Media of {} not fetched: {e}", source.message_id);
                failure = Some(e);
            }
        }
    }
    failure.map_or(Ok(None), Err)
}

/// The CDN reference of a stored message's attachment or preview picture.
struct StoredMediaRef {
    direct_path: String,
    media_key: Vec<u8>,
    sha256: Vec<u8>,
    enc_sha256: Vec<u8>,
    length: u64,
    media_type: whatsapp_rust::download::MediaType,
    mime: String,
    /// Cache file extension: `media` or `preview`.
    cache_name: &'static str,
    /// The phone can re-upload it once the CDN copy expired (message attachments only).
    reuploadable: bool,
}

impl StoredMediaRef {
    /// The photo, sticker, video, document or audio file of `message`.
    fn attachment(message: &wa::Message) -> Option<Self> {
        use whatsapp_rust::download::MediaType;
        macro_rules! attachment {
            ($m:expr, $media_type:expr, $default_mime:expr) => {{
                let m = $m;
                Some(Self {
                    direct_path: m.direct_path.clone().filter(|p| !p.is_empty())?,
                    media_key: m.media_key.clone()?,
                    sha256: m.file_sha256.clone()?,
                    enc_sha256: m.file_enc_sha256.clone()?,
                    length: m.file_length.unwrap_or(0),
                    media_type: $media_type,
                    mime: m
                        .mimetype
                        .clone()
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| $default_mime.to_string()),
                    cache_name: "media",
                    reuploadable: true,
                })
            }};
        }
        if let Some(m) = message.image_message.as_option() {
            return attachment!(m, MediaType::Image, "image/jpeg");
        }
        if let Some(m) = message.sticker_message.as_option() {
            return attachment!(m, MediaType::Sticker, "image/webp");
        }
        if let Some(m) = message.video_message.as_option() {
            return attachment!(m, MediaType::Video, "video/mp4");
        }
        if let Some(m) = message.document_message.as_option() {
            return attachment!(m, MediaType::Document, "application/octet-stream");
        }
        if let Some(m) = message.audio_message.as_option() {
            return attachment!(m, MediaType::Audio, "audio/ogg");
        }
        None
    }

    /// The link preview image of a text message, when it is on the CDN.
    fn link_thumbnail(message: &wa::Message) -> Option<Self> {
        let ext = message.extended_text_message.as_option()?;
        Some(Self {
            direct_path: ext
                .thumbnail_direct_path
                .clone()
                .filter(|p| !p.is_empty())?,
            media_key: ext.media_key.clone()?,
            sha256: ext.thumbnail_sha256.clone()?,
            enc_sha256: ext.thumbnail_enc_sha256.clone()?,
            length: 0,
            media_type: whatsapp_rust::download::MediaType::LinkThumbnail,
            mime: "image/jpeg".into(),
            cache_name: "preview",
            reuploadable: false,
        })
    }

    async fn download(&self, client: &Client, direct_path: &str) -> Result<Vec<u8>> {
        let params = whatsapp_rust::download::DownloadParams::encrypted(
            direct_path,
            &self.media_key,
            &self.sha256,
            &self.enc_sha256,
            self.length,
            self.media_type,
        )
        .map_err(|e| anyhow!("{e}"))?;
        client
            .download(&params, Default::default())
            .await
            .map_err(|e| anyhow!("{e}"))
    }
}

/// Videos up to this size are downloaded to cut a preview frame from them.
const VIDEO_PREVIEW_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Writes the first frame (half a second in, when the video is that long) of `video` to
/// `frame` as a JPEG at most 640 px wide, and returns it. Needs `ffmpeg` on the PATH.
async fn extract_video_frame(video: &Path, frame: &Path) -> Result<Vec<u8>> {
    for seek in ["0.5", "0"] {
        let mut cmd = tokio::process::Command::new("ffmpeg");
        cmd.args(["-nostdin", "-y", "-loglevel", "error", "-ss", seek, "-i"])
            .arg(video)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale='min(640,iw)':-2",
                "-q:v",
                "4",
            ])
            .args(["-f", "image2", "-c:v", "mjpeg", "-update", "1"])
            .arg(frame)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let status = tokio::time::timeout(std::time::Duration::from_secs(15), cmd.status())
            .await
            .map_err(|_| anyhow!("ffmpeg timed out"))?
            .map_err(|e| anyhow!("could not run ffmpeg: {e}"))?;
        if status.success()
            && let Ok(bytes) = tokio::fs::read(frame).await
            && !bytes.is_empty()
        {
            return Ok(bytes);
        }
    }
    let _ = tokio::fs::remove_file(frame).await;
    Err(anyhow!("ffmpeg cut no frame"))
}

fn truncate_chars(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The `id` (field 1) of an encoded `Conversation`, when it is serialized first, as WhatsApp
/// does. `None` means "decode to find out".
fn conversation_id(bytes: &[u8]) -> Option<&str> {
    let (&tag, rest) = bytes.split_first()?;
    if tag != 0x0A {
        return None;
    }
    let mut len = 0usize;
    let mut read = 0;
    loop {
        let byte = *rest.get(read)?;
        len |= usize::from(byte & 0x7F) << (7 * read);
        read += 1;
        if byte & 0x80 == 0 {
            break;
        }
        if read > 4 {
            return None;
        }
    }
    std::str::from_utf8(rest.get(read..read.checked_add(len)?)?).ok()
}

/// Group info of one history-sync group conversation.
fn history_group_info(
    conversation: &wa::Conversation,
    self_jids: &[String],
    resolver: &mut JidResolver,
) -> GroupChatHistoryInfo {
    use wa::group_participant::Rank;

    let mut self_role = None;
    let participants = conversation
        .participant
        .iter()
        .filter(|p| !p.user_jid.is_empty())
        .map(|p| {
            let role = match p.rank {
                Some(Rank::SUPERADMIN) => "superadmin",
                Some(Rank::ADMIN) => "admin",
                _ => "member",
            };
            let (jid, phone_number) = resolver.canonical(&p.user_jid);
            if self_jids.iter().any(|s| *s == jid || *s == p.user_jid) {
                self_role = Some(role);
            }
            GroupChatParticipantRow {
                jid,
                phone_number,
                role,
            }
        })
        .collect();
    let non_empty = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
    GroupChatHistoryInfo {
        jid: conversation.id.clone(),
        subject: non_empty(&conversation.name),
        description: non_empty(&conversation.description),
        is_parent: conversation.is_parent_group.unwrap_or(false),
        parent_jid: non_empty(&conversation.parent_group_id),
        creator: non_empty(&conversation.created_by).map(|c| resolver.canonical(&c).0),
        creation_time: conversation.created_at.and_then(|t| i64::try_from(t).ok()),
        participants,
        self_role,
    }
}

/// What one history-sync message brings: a message to store, or a change of another one.
enum HistoryEntry {
    Row(Box<ChatMessageRow>),
    Change(MessageChange),
}

/// Message rows of one history-sync conversation, stored under `chat_jid`, and the revokes and
/// edits it lists of other messages. `peer` is the person of a personal chat: the sender of its
/// incoming messages, which name no participant.
fn history_message_rows(
    conversation: &wa::Conversation,
    chat_jid: &str,
    peer: Option<&str>,
    self_jids: &[String],
    resolver: &mut JidResolver,
) -> (Vec<ChatMessageRow>, Vec<MessageChange>) {
    let mut rows = Vec::new();
    let mut changes = Vec::new();
    for info in conversation
        .messages
        .iter()
        .filter_map(|m| m.message.as_option())
    {
        match history_message_row(chat_jid, peer, info, self_jids, resolver) {
            Some(HistoryEntry::Row(row)) => rows.push(*row),
            Some(HistoryEntry::Change(change)) => changes.push(change),
            None => {}
        }
    }
    (rows, changes)
}

/// One history-sync message. WhatsApp lists a message deleted for everyone as a stub keyed by
/// the revoke's id that carries the message's time, with the message's id (and, for an admin's
/// revoke, the admin) as parameters, and an edited message as its newest edit: both are stored
/// as the message they stand for, under its own id.
fn history_message_row(
    chat_jid: &str,
    peer: Option<&str>,
    info: &wa::WebMessageInfo,
    self_jids: &[String],
    resolver: &mut JidResolver,
) -> Option<HistoryEntry> {
    use wa::web_message_info::StubType;
    let key = info.key.as_option()?;
    let key_id = key.id.clone().filter(|id| !id.is_empty())?;
    let from_me = key.from_me.unwrap_or(false);
    let timestamp_ms = i64::try_from(info.message_timestamp?)
        .ok()?
        .checked_mul(1000)?;
    let participant = info
        .participant
        .as_deref()
        .or(key.participant.as_deref())
        .filter(|p| !p.is_empty());
    let sender_jid = if from_me {
        self_jids.first().cloned()
    } else {
        participant
            .map(|p| resolver.canonical(p).0)
            .or_else(|| peer.map(str::to_string))
    };
    let message = info.message.as_option();
    let edit = message.and_then(protocol_edit);
    if edit.is_none()
        && let Some((target_id, kind)) = message.and_then(change_of)
    {
        // The sender as the message named it, which an encrypted edit is keyed by.
        let wire: Vec<String> = if from_me {
            self_jids.to_vec()
        } else {
            participant
                .or(key.remote_jid.as_deref())
                .and_then(|raw| Jid::from_str(raw).ok())
                .map(|jid| jid.to_non_ad_string())
                .into_iter()
                .collect()
        };
        return Some(HistoryEntry::Change(MessageChange {
            chat_jid: chat_jid.to_string(),
            target_id,
            author: ChangeAuthor {
                from_me,
                jids: known_jids(sender_jid.as_deref(), &wire),
            },
            at_ms: timestamp_ms,
            kind: with_wire_jids(kind, wire),
        }));
    }
    let deletion = match info.message_stub_type {
        Some(StubType::REVOKE) if message.is_none() => Some(Deletion::Sender),
        Some(StubType::ADMIN_REVOKE) if message.is_none() => Some(Deletion::Admin),
        _ => None,
    };
    let message_id = match (&edit, deletion) {
        (Some((target_id, ..)), _) => target_id.clone(),
        (None, Some(_)) => info
            .message_stub_parameters
            .first()
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .map_or(key_id, str::to_string),
        (None, None) => key_id,
    };
    let envelope = MessageEnvelope {
        chat_jid: chat_jid.to_string(),
        message_id,
        sender_jid,
        push_name: info.push_name.clone().filter(|n| !n.trim().is_empty()),
        from_me,
        timestamp_ms,
        origin: MessageOrigin::History,
        status: info.status.filter(|_| from_me).and_then(web_message_status),
    };
    let mut row = match (message, edit, deletion) {
        (_, Some((_, edited, edited_ms)), _) => {
            message_to_row(edited, envelope, resolver).map(|mut row| {
                row.edited_ms = Some(edited_ms.unwrap_or(timestamp_ms));
                row
            })
        }
        (_, None, Some(deletion)) => {
            let mut row = envelope.into_row("text", None);
            row.deleted = Some(deletion);
            Some(row)
        }
        (Some(message), None, None) => message_to_row(message, envelope, resolver),
        (None, None, None) => info.message_stub_type.map(|stub| {
            let mut text = format!("{stub:?}").to_lowercase().replace('_', " ");
            if !info.message_stub_parameters.is_empty() {
                text = format!("{text}: {}", info.message_stub_parameters.join(", "));
            }
            envelope.into_row("system", Some(text))
        }),
    }?;
    if from_me {
        let at = |ts: Option<i64>| ts.filter(|t| *t > 0).map(unix_ms);
        row.receipts = info
            .user_receipt
            .iter()
            .filter(|r| !r.user_jid.is_empty())
            .filter_map(|r| {
                let member = resolver.canonical(&r.user_jid).0;
                (!self_jids.contains(&member)).then(|| MemberReceipt {
                    member_jid: member,
                    delivered_ms: at(r.receipt_timestamp),
                    read_ms: at(r.read_timestamp),
                    played_ms: at(r.played_timestamp),
                })
            })
            .collect();
    }
    Some(HistoryEntry::Row(Box::new(row)))
}

/// The message a revoke or an edit `message` names (its id), with what it does to it; `None`
/// for every other message. An edit keeps the encoded message carrying it: a `protocolMessage`,
/// or a `secretEncryptedMessage` decrypted when the message it names is known.
fn change_of(message: &wa::Message) -> Option<(String, ChangeKind)> {
    use wa::message::protocol_message::Type;
    let edit = |message: &wa::Message| ChangeKind::Edit {
        message: codec::message_to_vec(message),
        wire_jids: Vec::new(),
    };
    if let Some(envelope) = [message, message.get_base_message()]
        .into_iter()
        .find_map(message_edit::extract_envelope)
    {
        let target_id = envelope.target_id().filter(|id| !id.is_empty())?;
        return Some((target_id.to_string(), edit(message)));
    }
    let base = shown_message(message);
    let protocol = base.protocol_message.as_option()?;
    let target_id = protocol
        .key
        .as_option()?
        .id
        .clone()
        .filter(|id| !id.is_empty())?;
    let kind = match protocol.r#type? {
        Type::REVOKE => ChangeKind::Revoke,
        Type::MESSAGE_EDIT => edit(base),
        _ => return None,
    };
    Some((target_id, kind))
}

/// The message a plain edit `message` (a MESSAGE_EDIT `protocolMessage`) names, its new
/// content, and when the edit was made when it tells.
fn protocol_edit(message: &wa::Message) -> Option<(String, &wa::Message, Option<i64>)> {
    use wa::message::protocol_message::Type;
    let protocol = shown_message(message).protocol_message.as_option()?;
    if protocol.r#type? != Type::MESSAGE_EDIT {
        return None;
    }
    let target_id = protocol
        .key
        .as_option()?
        .id
        .clone()
        .filter(|id| !id.is_empty())?;
    Some((
        target_id,
        protocol.edited_message.as_option()?,
        protocol.timestamp_ms.filter(|t| *t > 0),
    ))
}

/// `kind` with the JIDs an edit's envelope named its sender by.
fn with_wire_jids(kind: ChangeKind, wire_jids: Vec<String>) -> ChangeKind {
    match kind {
        ChangeKind::Edit { message, .. } => ChangeKind::Edit { message, wire_jids },
        other => other,
    }
}

/// The JIDs a live message's envelope names its sender by: the JID it came from, its other JID
/// and, for this number's own messages, this number's JIDs.
fn sender_wire_jids(
    sender: &Jid,
    alt: Option<&Jid>,
    from_me: bool,
    self_jids: &[String],
) -> Vec<String> {
    let own = self_jids.iter().filter(|_| from_me).cloned();
    let wire: Vec<String> = std::iter::once(sender.to_non_ad_string())
        .chain(alt.map(Jid::to_non_ad_string))
        .chain(own)
        .collect();
    known_jids(None, &wire)
}

/// `first` and then `more`, each once.
fn known_jids(first: Option<&str>, more: &[String]) -> Vec<String> {
    let mut jids: Vec<String> = Vec::with_capacity(more.len() + 1);
    for jid in first.into_iter().chain(more.iter().map(String::as_str)) {
        if !jids.iter().any(|j| j == jid) {
            jids.push(jid.to_string());
        }
    }
    jids
}

/// The content an edit of a message of `kind` sends: its new text, or its new caption in the
/// message type it was sent as.
fn edited_content(kind: &str, text: &str) -> wa::Message {
    use whatsapp_rust::waproto::protobuf::MessageField;
    let mut message = wa::Message::default();
    match kind {
        "image" => {
            let mut image = wa::message::ImageMessage::default();
            image.caption = Some(text.to_string());
            message.image_message = MessageField::some(image);
        }
        "video" => {
            let mut video = wa::message::VideoMessage::default();
            video.caption = Some(text.to_string());
            message.video_message = MessageField::some(video);
        }
        "document" => {
            let mut document = wa::message::DocumentMessage::default();
            document.caption = Some(text.to_string());
            message.document_message = MessageField::some(document);
        }
        _ => return wa::Message::text(text.to_string()),
    }
    message
}

/// The status of an own message as a history sync names it; `None` for values this build does
/// not know.
fn web_message_status(status: wa::web_message_info::Status) -> Option<MessageStatus> {
    use wa::web_message_info::Status as S;
    Some(match status {
        S::ERROR => MessageStatus::Error,
        S::PENDING => MessageStatus::Pending,
        S::SERVER_ACK => MessageStatus::Sent,
        S::DELIVERY_ACK => MessageStatus::Delivered,
        S::READ => MessageStatus::Read,
        S::PLAYED => MessageStatus::Played,
        _ => return None,
    })
}

/// What a history-sync conversation tells about its chat's read state, measured up to the
/// newest message time it covers. On-demand answers only bring older messages and tell nothing.
fn history_read_state(conversation: &wa::Conversation, sync_type: i32) -> Option<HistoryReadState> {
    if sync_type == wa::history_sync::HistorySyncType::ON_DEMAND as i32 {
        return None;
    }
    let newest_ms = conversation
        .messages
        .iter()
        .filter_map(|m| m.message.as_option()?.message_timestamp)
        .chain(conversation.conversation_timestamp)
        .chain(conversation.last_msg_timestamp)
        .filter_map(|ts| i64::try_from(ts).ok())
        .max()
        .map(unix_ms)?;
    Some(HistoryReadState {
        unread_count: conversation.unread_count.unwrap_or(0),
        marked_unread: conversation.marked_as_unread.unwrap_or(false),
        newest_ms,
    })
}

/// Unix milliseconds of a WhatsApp timestamp, which is in seconds; a value too large to be
/// seconds is already in milliseconds.
fn unix_ms(ts: i64) -> i64 {
    if ts >= 100_000_000_000 {
        ts
    } else {
        ts.saturating_mul(1000)
    }
}

/// `jid` in the namespace WhatsApp expects on the wire: its LID with `lid`, else its phone-number
/// JID, as far as this number knows the mapping.
async fn wire_jid(client: &Client, jid: &Jid, lid: bool) -> Jid {
    if jid.is_lid() == lid || !(jid.is_lid() || jid.is_pn()) {
        return jid.clone();
    }
    match client.get_lid_pn_entry(jid).await {
        Ok(Some(entry)) if lid => Jid::new(&*entry.lid, Server::Lid),
        Ok(Some(entry)) => Jid::new(&*entry.phone_number, Server::Pn),
        _ => jid.clone(),
    }
}

/// A stored group member (`stored`) as a read receipt or message key names them: in the group's
/// namespace (`lid`), or as stored when that is unknown.
async fn wire_member(client: &Client, stored: &str, lid: Option<bool>) -> Option<Jid> {
    let member = Jid::from_str(stored).ok()?;
    Some(match lid {
        Some(lid) => wire_jid(client, &member, lid).await,
        None => member,
    })
}

/// Whether a group chat addresses its members by LID (`None` when its routing is unknown):
/// read receipts, revokes and message keys name them that way.
async fn group_uses_lid(client: &Client, group: &Jid) -> Option<bool> {
    match client.groups().routing_info(group).await {
        Ok(info) => Some(info.addressing_mode == AddressingMode::Lid),
        Err(e) => {
            debug!("No addressing mode for {group}, members keep their stored JIDs: {e}");
            None
        }
    }
}

/// The message range a read or unread sync covers: up to the chat's newest message, named by
/// its key (`sender`: its author on the wire, for an incoming group message), as WhatsApp
/// Web sends it. Timestamps are in seconds.
fn read_range(chat: &Jid, latest: &LatestMessage, sender: Option<&Jid>) -> SyncActionMessageRange {
    let ts = latest.timestamp_ms / 1000;
    let key = MessageId::new(latest.message_id.clone())
        .ok()
        .and_then(|id| MessageRef::new(chat, id, sender, latest.from_me).ok());
    message_range(ts, None, key.map(|key| (key, ts)))
}

fn participant_role(kind: ParticipantType) -> &'static str {
    match kind {
        ParticipantType::SuperAdmin => "superadmin",
        ParticipantType::Admin => "admin",
        ParticipantType::Member => "member",
    }
}

fn group_overview_row(group: &GroupOverview) -> GroupChatOverview {
    let (is_parent, parent_jid, subgroup_kind) = match &group.hierarchy {
        GroupHierarchy::Community => (true, None, None),
        GroupHierarchy::Subgroup { parent, kind } => (
            false,
            Some(parent.to_string()),
            Some(subgroup_kind_name(*kind)),
        ),
        _ => (false, None, None),
    };
    GroupChatOverview {
        jid: group.id.to_string(),
        subject: group.subject.clone().filter(|s| !s.is_empty()),
        participant_count: group.participant_count.map(i64::from),
        is_parent,
        parent_jid,
        subgroup_kind,
    }
}

fn subgroup_kind_name(kind: SubgroupKind) -> &'static str {
    match kind {
        SubgroupKind::Announcement => "announcement",
        SubgroupKind::General => "general",
        _ => "regular",
    }
}

fn group_metadata_rows(
    meta: &GroupMetadata,
    self_jids: &[String],
    resolver: &mut JidResolver,
) -> (GroupChatMetadata, Vec<GroupChatParticipantRow>) {
    let mut self_role = None;
    let participants: Vec<GroupChatParticipantRow> = meta
        .participants
        .iter()
        .map(|p| {
            let role = participant_role(p.participant_type);
            let (jid, phone_number) = resolver.participant(&p.jid, p.phone_number.as_ref());
            let raw = p.jid.to_non_ad_string();
            let lid = p.lid.as_ref().map(Jid::to_non_ad_string);
            if self_jids
                .iter()
                .any(|s| *s == jid || *s == raw || lid.as_ref() == Some(s))
            {
                self_role = Some(role);
            }
            GroupChatParticipantRow {
                jid,
                phone_number,
                role,
            }
        })
        .collect();
    let subgroup_kind = meta.parent_group_jid.as_ref().map(|_| {
        if meta.is_default_sub_group {
            "announcement"
        } else if meta.is_general_chat {
            "general"
        } else {
            "regular"
        }
    });
    let mut person =
        |jid: Option<&Jid>, pn: Option<&Jid>| jid.map(|j| resolver.participant(j, pn).0);
    let description_owner = person(
        meta.description_owner.as_ref(),
        meta.description_owner_pn.as_ref(),
    );
    let creator = person(meta.creator.as_ref(), meta.creator_pn.as_ref());
    let metadata = GroupChatMetadata {
        overview: GroupChatOverview {
            jid: meta.id.to_string(),
            subject: meta.subject.clone().filter(|s| !s.is_empty()),
            participant_count: Some(
                meta.participant_count
                    .map_or(participants.len() as i64, i64::from),
            ),
            is_parent: meta.is_parent_group,
            parent_jid: meta.parent_group_jid.as_ref().map(ToString::to_string),
            subgroup_kind,
        },
        description: meta.description.clone().filter(|d| !d.is_empty()),
        description_owner,
        description_time: meta.description_time.and_then(|t| i64::try_from(t).ok()),
        creator,
        creation_time: meta.creation_time.and_then(|t| i64::try_from(t).ok()),
        is_announcement: meta.is_announcement,
        is_locked: meta.is_locked,
        ephemeral_secs: meta
            .ephemeral
            .as_ref()
            .and_then(|e| e.expiration)
            .filter(|&secs| secs > 0)
            .map(i64::from),
        self_role,
    };
    (metadata, participants)
}

fn parse_group_jid(raw: &str) -> Result<Jid> {
    let jid = Jid::from_str(raw.trim()).map_err(|e| anyhow!("Invalid group JID '{raw}': {e}"))?;
    if !jid.is_group() {
        return Err(anyhow!("'{raw}' is not a group chat JID (…@g.us)"));
    }
    Ok(jid)
}

/// `error` followed by the causes its own message leaves out. This is one text, not anyhow
/// context, because campaigns decide on a retry from `to_string()`, which drops context.
pub(crate) fn error_with_causes(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    for cause in std::iter::successors(error.source(), |cause| cause.source()) {
        let cause = cause.to_string();
        // Most library errors already print their cause.
        if !text.contains(&cause) {
            text.push_str(": ");
            text.push_str(&cause);
        }
    }
    text
}

/// A group or personal chat JID.
fn parse_chat_jid(raw: &str) -> Result<Jid> {
    let raw = raw.trim();
    if chat_kind(raw).is_none() {
        return Err(anyhow!(
            "'{raw}' is not a chat JID (…@g.us, …@s.whatsapp.net or …@lid)"
        ));
    }
    Jid::from_str(raw).map_err(|e| anyhow!("Invalid chat JID '{raw}': {e}"))
}

/// The kind of chat to store for `jid`: `None` for what is not a chat (status updates,
/// broadcast lists, newsletters) and for this number's own JIDs.
fn stored_chat_kind(jid: &str, self_jids: &[String]) -> Option<ChatKind> {
    let kind = chat_kind(jid)?;
    (kind == ChatKind::Group || !self_jids.iter().any(|s| s == jid)).then_some(kind)
}

/// The chat a caller names: a group or personal chat JID (a device suffix is dropped), or a
/// phone number for that person's personal chat. `None` when it names no chat.
pub fn chat_jid_from_input(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let jid = if raw.ends_with("@g.us") {
        raw.to_string()
    } else if raw.contains('@') {
        normalize_user_jid(raw)?
    } else {
        crate::pacing::normalize_phone_number(raw)?.1
    };
    chat_kind(&jid).is_some().then_some(jid)
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn resolve_target_jid(target: &str) -> Result<Jid> {
    let trimmed = target.trim();
    if trimmed.contains('@') {
        Jid::from_str(trimmed).map_err(|e| anyhow!("Invalid JID: {}", e))
    } else if let Some((_, jid_str)) = crate::pacing::normalize_phone_number(trimmed) {
        Jid::from_str(&jid_str).map_err(|e| anyhow!("Invalid JID: {}", e))
    } else {
        let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            Jid::from_str(&format!("{}@s.whatsapp.net", digits))
                .map_err(|e| anyhow!("Invalid JID: {}", e))
        } else {
            Err(anyhow!("Invalid target phone/JID: '{}'", target))
        }
    }
}

/// The phone number of a device JID (`<number>:<device>@s.whatsapp.net`).
pub fn device_phone(device: &str) -> &str {
    let end = device.find([':', '@']).unwrap_or(device.len());
    &device[..end]
}

/// The phone number a session database is linked to, see [`linked_device`].
pub fn linked_phone(session_db: &Path) -> rusqlite::Result<Option<String>> {
    Ok(linked_device(session_db)?.map(|device| device_phone(&device).to_string()))
}

/// The JID of the linked device whose login a session database holds. It tells logins apart: a
/// number that is linked twice has two, and a copied session has the same one. `None` when
/// there is no database or it was never linked, an error when it can't be read.
pub fn linked_device(session_db: &Path) -> rusqlite::Result<Option<String>> {
    if !session_db.exists() {
        return Ok(None);
    }
    let conn = rusqlite::Connection::open_with_flags(
        session_db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    // A store that was created but not set up yet has no tables.
    let set_up: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'device')",
        [],
        |row| row.get(0),
    )?;
    if !set_up {
        return Ok(None);
    }
    conn.query_row(
        "SELECT trim(pn) FROM device WHERE trim(pn) != '' ORDER BY id ASC LIMIT 1",
        [],
        |row| row.get(0),
    )
    .optional()
}

fn read_device_identity(path: &Path) -> (Option<String>, Option<String>) {
    if !path.exists() {
        return (None, None);
    }
    if let Ok(conn) = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        if let Ok(mut stmt) =
            conn.prepare("SELECT pn, push_name FROM device ORDER BY id ASC LIMIT 1")
        {
            if let Ok(mut rows) = stmt.query([]) {
                if let Ok(Some(row)) = rows.next() {
                    let pn_raw: String = row.get(0).unwrap_or_default();
                    let push_name: String = row.get(1).unwrap_or_default();
                    let phone = if !pn_raw.trim().is_empty() {
                        let clean = pn_raw
                            .split(':')
                            .next()
                            .unwrap_or(&pn_raw)
                            .split('@')
                            .next()
                            .unwrap_or(&pn_raw)
                            .to_string();
                        Some(clean)
                    } else {
                        None
                    };
                    let name = if !push_name.trim().is_empty() {
                        Some(push_name)
                    } else {
                        None
                    };
                    return (phone, name);
                }
            }
        }
    }
    (None, None)
}

pub fn render_ascii_qr(data: &str) -> Result<String> {
    let code = QrCode::new(data.as_bytes()).context("Failed to generate QR code")?;
    let image = code
        .render::<unicode::Dense1x2>()
        .dark_color(unicode::Dense1x2::Dark)
        .light_color(unicode::Dense1x2::Light)
        .build();
    Ok(image)
}

pub fn render_svg_qr(data: &str) -> Result<String> {
    let code = QrCode::new(data.as_bytes()).context("Failed to generate QR code")?;
    let svg = code.render::<qrcode::render::svg::Color>().build();
    Ok(svg)
}

pub fn normalize_user_jid(jid_str: &str) -> Option<String> {
    let trimmed = jid_str.trim();
    if trimmed.is_empty()
        || trimmed.ends_with("@g.us")
        || trimmed.ends_with("@broadcast")
        || trimmed.ends_with("@newsletter")
    {
        return None;
    }
    let (user_part, server_part) = trimmed.split_once('@')?;
    let clean_user = match user_part.split_once(':') {
        Some((u, _device)) => u,
        None => user_part,
    };
    Some(format!("{}@{}", clean_user, server_part))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use whatsapp_rust::bytes::Bytes;
    use whatsapp_rust::transport::{Transport, TransportError, TransportEvent, TransportFactory};
    use whatsapp_rust::types::message::{MessageInfo, MessageSource};
    use whatsapp_rust::wacore::framing::{FrameDecoder, encode_frame};
    use whatsapp_rust::wacore::handshake::{NoiseCertPolicy, NoiseCipher, NoiseHandshake};
    use whatsapp_rust::wacore::libsignal::protocol::PrivateKey;
    use whatsapp_rust::wacore_binary::consts::{NOISE_PATTERN_XX, WA_CONN_HEADER};
    use whatsapp_rust::waproto::protobuf;
    use whatsapp_rust::{NodeBuilder, async_channel};

    const GROUP: &str = "120363000000000001@g.us";
    const SELF_PN: &str = "628999@s.whatsapp.net";
    const SELF_LID: &str = "77000@lid";
    const BUDI: &str = "628111@s.whatsapp.net";
    /// A person whose LID `55001@lid` the tests map to this number.
    const RINA: &str = "6284445555@s.whatsapp.net";

    fn self_jids() -> Vec<String> {
        vec![SELF_PN.to_string(), SELF_LID.to_string()]
    }

    #[test]
    fn send_errors_name_each_cause_once() {
        use whatsapp_rust::wacore::store::error::StoreError;
        use whatsapp_rust::{ClientError, IqError, SendError};

        let hidden = SendError::from(StoreError::Database("disk is full".into()));
        assert_eq!(
            error_with_causes(&hidden),
            "database operation error: disk is full"
        );

        let printed = SendError::from(ClientError::Iq(IqError::NotConnected));
        assert_eq!(
            error_with_causes(&printed),
            "IQ request failed: client is not connected"
        );
    }

    /// Counts the connection attempts of a client.
    struct Dials(Arc<AtomicUsize>);

    impl whatsapp_rust::ConnectAdmission for Dials {
        fn delay(&self) -> Duration {
            self.0.fetch_add(1, Ordering::SeqCst);
            Duration::ZERO
        }
    }

    /// Runs an engine with a client that can't reach a server, and counts its attempts.
    async fn offline_engine(dir: &Path, linked: bool) -> (Arc<WhatsAppEngine>, Arc<AtomicUsize>) {
        let transport = whatsapp_rust::transport::TokioWebSocketTransportFactory::new();
        engine_on(dir, linked, Arc::new(transport.with_url("no server"))).await
    }

    /// Runs an engine on a transport, and counts its connection attempts.
    async fn engine_on(
        dir: &Path,
        linked: bool,
        transport: Arc<dyn TransportFactory>,
    ) -> (Arc<WhatsAppEngine>, Arc<AtomicUsize>) {
        let session_db = dir.join("session.db");
        let dials = Arc::new(AtomicUsize::new(0));
        let build = async || {
            let store = SqliteStore::open(&session_db.to_string_lossy())
                .await
                .unwrap();
            Bot::builder()
                .with_backend(store)
                .with_transport_factory_arc(Arc::clone(&transport))
                .with_noise_cert_policy(NoiseCertPolicy::DangerSkipCertChainVerify)
                .with_version((2, 3000, 1))
                .with_connect_admission(Dials(Arc::clone(&dials)))
        };
        // Creates the device that is linked below.
        drop(build().await.build().await.unwrap());
        if linked {
            let changed = rusqlite::Connection::open(&session_db)
                .unwrap()
                .execute("UPDATE device SET pn = '12025550101:7@s.whatsapp.net'", [])
                .unwrap();
            assert_eq!(changed, 1);
        }
        let archive = Archive::in_memory().unwrap();
        let (engine, events) = WhatsAppEngine::new("work", session_db.clone(), archive);
        let bot = build()
            .await
            .with_event_handler(engine.event_handler())
            .build()
            .await
            .unwrap();
        assert_eq!(bot.client().pn().is_some(), linked);
        let handle = engine.run_bot(bot, events).await;
        *engine.bot_handle.lock().await = Some(handle);
        (engine, dials)
    }

    /// As when the server drops the connection.
    fn lose_connection(engine: &WhatsAppEngine) {
        use whatsapp_rust::transport::DisconnectReason;
        let lost = wa_events::Disconnected::builder()
            .reason(DisconnectReason::Unknown)
            .build();
        let handler = engine.event_handler();
        wa_events::EventHandler::handle_event(
            &handler,
            Arc::new(wa_events::Event::Disconnected(lost)),
        );
    }

    #[tokio::test(start_paused = true)]
    async fn lost_connections_do_not_add_up_to_more_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, dials) = offline_engine(dir.path(), true).await;
        for _ in 0..5 {
            lose_connection(&engine);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        tokio::time::sleep(Duration::from_secs(600)).await;
        // One loop that waits 1, 1, 2, 3, 5, 8 s and so on, 10% more or less.
        let attempts = dials.load(Ordering::SeqCst);
        assert!((13..=14).contains(&attempts), "{attempts} attempts");
        assert_eq!(engine.get_status().await, ConnectionStatus::Connecting);

        engine.shutdown().await;
        let attempts = dials.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert_eq!(dials.load(Ordering::SeqCst), attempts);
    }

    #[tokio::test(start_paused = true)]
    async fn losing_a_connection_that_worked_ends_the_wait_of_an_older_outage() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, dials) = offline_engine(dir.path(), true).await;
        tokio::time::sleep(Duration::from_secs(1100)).await;
        let attempts = dials.load(Ordering::SeqCst);

        let connected = wa_events::Event::Connected(wa_events::Connected::builder().build());
        let handler = engine.event_handler();
        wa_events::EventHandler::handle_event(&handler, Arc::new(connected));
        tokio::time::sleep(WORKING_CONNECTION).await;
        assert_eq!(dials.load(Ordering::SeqCst), attempts);
        lose_connection(&engine);
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(dials.load(Ordering::SeqCst) >= attempts + 3);

        // One that was lost at once does not.
        tokio::time::sleep(Duration::from_secs(1100)).await;
        let attempts = dials.load(Ordering::SeqCst);
        lose_connection(&engine);
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(dials.load(Ordering::SeqCst), attempts);
        engine.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn only_an_account_without_a_number_stops_when_its_connection_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, dials) = offline_engine(dir.path(), false).await;
        let code = wa_events::PairingQrCode::builder()
            .code("2@code".to_string())
            .timeout(Duration::from_secs(20))
            .build();
        let event = wa_events::Event::PairingQrCode(code);
        engine.handle_protocol_event(Arc::new(event)).await;
        assert!(engine.qr_hint().await.is_none());
        lose_connection(&engine);
        tokio::time::sleep(Duration::from_secs(1)).await;
        let attempts = dials.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert_eq!(dials.load(Ordering::SeqCst), attempts);
        assert_eq!(engine.get_status().await, ConnectionStatus::Disconnected);
        assert!(engine.get_qr_info().await.is_none());
        let hint = engine.qr_hint().await.unwrap();
        assert!(hint.contains("whatsapp_reset_account_pairing"), "{hint}");
        engine.shutdown().await;

        // A login that can't be read may hold a number.
        let (engine, dials) = offline_engine(dir.path(), false).await;
        let unreadable = dir.path().join("unreadable.db");
        std::fs::write(&unreadable, "not a database, and longer than its header").unwrap();
        let reconnects = Reconnects {
            session_db_path: unreadable,
            client: engine.reconnects.client.clone(),
            connected_since: std::sync::Mutex::new(None),
        };
        reconnects.disconnected();
        let attempts = dials.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert!(dials.load(Ordering::SeqCst) > attempts + 5);
        engine.shutdown().await;
    }

    /// A connection that stays in memory: what the client sends, and where the server answers.
    type Dialed = (
        mpsc::UnboundedReceiver<Bytes>,
        async_channel::Sender<TransportEvent>,
    );

    /// Hands each connection that the client opens to the test.
    struct InMemory(mpsc::UnboundedSender<Dialed>);

    #[whatsapp_rust::async_trait]
    impl TransportFactory for InMemory {
        async fn create_transport(
            &self,
        ) -> Result<(Arc<dyn Transport>, async_channel::Receiver<TransportEvent>), TransportError>
        {
            let (to_server, from_client) = mpsc::unbounded_channel();
            let (to_client, from_server) = async_channel::unbounded();
            self.0.send((from_client, to_client.clone()))?;
            Ok((Arc::new(ClientEnd(to_server, to_client)), from_server))
        }
    }

    struct ClientEnd(
        mpsc::UnboundedSender<Bytes>,
        async_channel::Sender<TransportEvent>,
    );

    #[whatsapp_rust::async_trait]
    impl Transport for ClientEnd {
        async fn send(&self, data: Bytes) -> Result<(), TransportError> {
            // A test that is over reads nothing.
            let _ = self.0.send(data);
            Ok(())
        }

        async fn disconnect(&self) {
            self.1.close();
        }
    }

    /// The server's end of a connection after the handshake. It sends only what a test tells it.
    struct ServerEnd {
        to_client: async_channel::Sender<TransportEvent>,
        cipher: NoiseCipher,
        sent: u32,
        from_client: mpsc::UnboundedReceiver<Bytes>,
        frames: FrameDecoder,
        client_cipher: NoiseCipher,
        received: u32,
    }

    impl ServerEnd {
        /// Waits for the client's next connection, and does the handshake.
        async fn accept(dialed: &mut mpsc::UnboundedReceiver<Dialed>) -> Self {
            use protobuf::{Message, MessageField};
            use wa::cert_chain::{NoiseCertificate, noise_certificate::Details};

            let (mut from_client, to_client) = dialed.recv().await.unwrap();
            let mut frames = FrameDecoder::new();
            let hello = from_client.recv().await.unwrap();
            frames.feed(hello.strip_prefix(&WA_CONN_HEADER[..]).unwrap());
            let hello = codec::handshake_message_decode(&frames.decode_frame().unwrap()).unwrap();
            let client_key = hello.client_hello.into_option().unwrap().ephemeral.unwrap();

            let ephemeral = PrivateKey::deserialize(&[1; 32]).unwrap();
            let identity = PrivateKey::deserialize(&[2; 32]).unwrap();
            let public = |key: &PrivateKey| key.public_key().unwrap().public_key_bytes().to_vec();
            let certificate = |serial: u32, key: Vec<u8>| {
                let mut details = Details::default();
                details.serial = Some(serial);
                details.issuer_serial = Some(serial - 1);
                details.key = Some(key);
                let mut certificate = NoiseCertificate::default();
                certificate.details = Some(details.encode_to_vec());
                MessageField::some(certificate)
            };
            let mut chain = wa::CertChain::default();
            chain.intermediate = certificate(1, vec![3; 32]);
            chain.leaf = certificate(2, public(&identity));

            let mut noise = NoiseHandshake::new(NOISE_PATTERN_XX, &WA_CONN_HEADER).unwrap();
            noise.authenticate(&client_key);
            noise.authenticate(&public(&ephemeral));
            noise
                .mix_shared_secret(ephemeral.serialize(), &client_key)
                .unwrap();
            let mut answer = wa::handshake_message::ServerHello::default();
            answer.ephemeral = Some(public(&ephemeral));
            answer.r#static = Some(noise.encrypt(&public(&identity)).unwrap());
            noise
                .mix_shared_secret(identity.serialize(), &client_key)
                .unwrap();
            answer.payload = Some(noise.encrypt(&chain.encode_to_vec()).unwrap());
            let mut message = wa::HandshakeMessage::default();
            message.server_hello = MessageField::some(answer);
            let answer = encode_frame(&codec::handshake_message_to_vec(&message), None).unwrap();
            let _ = to_client.try_send(TransportEvent::DataReceived(answer.into()));

            frames.feed(&from_client.recv().await.unwrap());
            let finish = codec::handshake_message_decode(&frames.decode_frame().unwrap()).unwrap();
            let finish = finish.client_finish.into_option().unwrap();
            let client_key = noise.decrypt(&finish.r#static.unwrap()).unwrap();
            noise
                .mix_shared_secret(ephemeral.serialize(), &client_key)
                .unwrap();
            noise.decrypt(&finish.payload.unwrap()).unwrap();
            let (client_cipher, cipher) = noise.finish().unwrap();
            Self {
                to_client,
                cipher,
                sent: 0,
                from_client,
                frames,
                client_cipher,
                received: 0,
            }
        }

        async fn receive(&mut self) -> OwnedNodeRef {
            let mut frame = loop {
                match self.frames.decode_frame() {
                    Some(frame) => break frame,
                    None => self.frames.feed(&self.from_client.recv().await.unwrap()),
                }
            };
            self.client_cipher
                .decrypt_in_place_with_counter(self.received, &mut frame)
                .unwrap();
            self.received += 1;
            let node = whatsapp_rust::wacore_binary::util::unpack(&frame).unwrap();
            OwnedNodeRef::new(node.into_owned()).unwrap()
        }

        /// Accepts the client's next request for a pairing code.
        async fn accept_pairing_code(&mut self) {
            let request = loop {
                let node = self.receive().await;
                let tag = ["link_code_companion_reg"];
                if node.get().get_optional_child_by_tag(&tag).is_some() {
                    break node;
                }
            };
            let id = request.get().get_attr("id").unwrap().as_str().to_string();
            let reference = NodeBuilder::new("link_code_pairing_ref").bytes(*b"ref");
            let accepted =
                NodeBuilder::new("link_code_companion_reg").children([reference.build()]);
            self.send(
                NodeBuilder::new("iq")
                    .attr("from", "s.whatsapp.net")
                    .attr("type", "result")
                    .attr("id", id)
                    .children([accepted.build()]),
            );
        }

        fn send(&mut self, node: NodeBuilder) {
            let node = whatsapp_rust::wacore_binary::marshal::marshal(&node.build()).unwrap();
            let node = self.cipher.encrypt_with_counter(self.sent, &node).unwrap();
            self.sent += 1;
            let frame = encode_frame(&node, None).unwrap();
            self.to_client
                .try_send(TransportEvent::DataReceived(frame.into()))
                .expect("the client closed the connection");
        }

        fn log_in(&mut self) {
            self.send(NodeBuilder::new("success").attr("lid", "100000000000101:7@lid"));
        }

        /// A message from the phone to its linked device, as the ones that announce history, and
        /// a presence, which shows that the client is past the message.
        fn send_history_then_presence(&mut self) {
            let own = "12025550101@s.whatsapp.net";
            self.send(
                NodeBuilder::new("message")
                    .attr("from", own)
                    .attr("id", "HISTORY")
                    .attr("type", "text")
                    .attr("category", "peer"),
            );
            self.send(NodeBuilder::new("presence").attr("from", own));
        }
    }

    /// The next messages and presences that no interceptor before this one took.
    fn let_through(
        client: &Arc<Client>,
    ) -> (InterceptorHandle, mpsc::UnboundedReceiver<&'static str>) {
        let (seen, tags) = mpsc::unbounded_channel();
        let handle = client.add_stanza_interceptor(Arc::new(move |node: &OwnedNodeRef| {
            let tag = match node.tag() {
                "message" => "message",
                "presence" => "presence",
                _ => return Interception::Pass,
            };
            let _ = seen.send(tag);
            Interception::Handled
        }));
        (handle, tags)
    }

    async fn logged_in(client: &Client) {
        while !client.is_logged_in() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn soon<T>(what: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(10), what)
            .await
            .expect("it does not happen")
    }

    /// WhatsApp sends held-back history again only after another login.
    #[tokio::test(flavor = "multi_thread")]
    async fn held_back_history_comes_with_a_new_login() {
        let dir = tempfile::tempdir().unwrap();
        let (dials, mut dialed) = mpsc::unbounded_channel();
        let (engine, _) = engine_on(dir.path(), true, Arc::new(InMemory(dials))).await;
        let client = engine.get_client().await.unwrap();
        let no_wait = Duration::ZERO;

        // Logged in, but not connected yet: the server has not said that it sent everything.
        let mut server = soon(ServerEnd::accept(&mut dialed)).await;
        server.log_in();
        soon(logged_in(&client)).await;
        let held = engine.hold_history(no_wait).await.unwrap();
        let (watch, mut tags) = let_through(&client);
        server.send_history_then_presence();
        assert_eq!(soon(tags.recv()).await, Some("presence"));
        assert_eq!(engine.get_status().await, ConnectionStatus::Connecting);
        drop((held, watch));
        let mut server = soon(ServerEnd::accept(&mut dialed)).await;
        server.log_in();
        soon(logged_in(&client)).await;

        // The connection is lost, and the next login is under way: it goes on, and holds nothing
        // back.
        let held = engine.hold_history(no_wait).await.unwrap();
        let (_watch, mut tags) = let_through(&client);
        server.send_history_then_presence();
        assert_eq!(soon(tags.recv()).await, Some("presence"));
        server.to_client.close();
        let mut server = soon(ServerEnd::accept(&mut dialed)).await;
        drop(held);
        tokio::time::sleep(Duration::from_millis(500)).await;
        server.log_in();
        server.send_history_then_presence();
        assert_eq!(soon(tags.recv()).await, Some("message"));
        assert!(dialed.try_recv().is_err());
        engine.shutdown().await;
    }

    #[tokio::test]
    async fn a_pairing_code_is_gone_once_the_number_is_linked() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, _archive) = engine(dir.path());
        let code = wa_events::PairingQrCode::builder()
            .code("2@code".to_string())
            .timeout(std::time::Duration::from_secs(20))
            .build();
        let event = wa_events::Event::PairingQrCode(code);
        engine.handle_protocol_event(Arc::new(event)).await;
        let shown = engine.get_qr_info().await.unwrap();
        let html = PathBuf::from(shown.html_path.unwrap());
        assert!(html.exists());

        let paired = wa_events::PairSuccess::builder()
            .id(Jid::from_str("12025550101:7@s.whatsapp.net").unwrap())
            .lid(Jid::from_str("100000000000101:7@lid").unwrap())
            .business_name(String::new())
            .platform("android".to_string())
            .build();
        let event = wa_events::Event::PairSuccess(paired);
        engine.handle_protocol_event(Arc::new(event)).await;
        assert!(engine.get_qr_info().await.is_none());
        assert!(!html.exists());
    }

    /// What the dashboard's phone number window and the MCP tool read. The window closes its code
    /// once `/qr` has it no more.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_code_for_a_phone_number_is_shown_until_it_is_void() {
        use crate::account::AccountManager;
        use crate::mcp::{PairWithPhoneParams, WascheMcpServer};
        use crate::sidecar::SidecarHandle;
        use crate::web::WebDashboard;
        use rmcp::handler::server::wrapper::Parameters;
        use serde_json::Value;

        let dir = tempfile::tempdir().unwrap();
        let (dials, mut dialed) = mpsc::unbounded_channel();
        let (engine, _) = engine_on(dir.path(), false, Arc::new(InMemory(dials))).await;
        let mut server = soon(ServerEnd::accept(&mut dialed)).await;
        let client = engine.get_client().await.unwrap();
        client
            .wait_for_socket_ready(Duration::from_secs(10))
            .await
            .unwrap();

        let archive = Archive::in_memory().unwrap();
        // Not the folder of the session, which would become an account that goes online.
        let data = dir.path().join("data");
        let manager = AccountManager::init(data, archive.clone()).await.unwrap();
        manager.insert_engine("work", Arc::clone(&engine)).await;
        let (sidecar, _worker) = SidecarHandle::new(archive, Arc::clone(&manager));
        let dist = dir.path().to_path_buf();
        let web = Arc::new(WebDashboard::new(manager, Arc::new(sidecar), 0, dist));
        let port = web.start().await.unwrap();

        let bridge = WascheMcpServer::new_bridge(port);
        let ask = async || {
            let params = PairWithPhoneParams {
                phone_number: "+1 202-555-0101".to_string(),
                account_id: Some("work".to_string()),
            };
            let answer = bridge.whatsapp_pair_with_phone(Parameters(params)).await;
            answer.map(|answer| serde_json::from_str::<Value>(&answer).unwrap())
        };
        let shown = async || {
            let params = crate::mcp::AccountOptionalParams {
                account_id: Some("work".to_string()),
            };
            let answer = bridge.whatsapp_get_qr_code(Parameters(params)).await;
            serde_json::from_str::<Value>(&answer.unwrap()).unwrap()["pairing_code"].clone()
        };

        // The bridge blocks its thread, so the server answers in a task of its own.
        let accept = |mut server: ServerEnd| {
            tokio::spawn(async move {
                server.accept_pairing_code().await;
                server
            })
        };

        let mut codes = Vec::new();
        for _ in 0..2 {
            let accepting = accept(server);
            let answer = ask().await.unwrap();
            server = soon(accepting).await.unwrap();
            assert_eq!(answer["pairing_code"].as_str().map(str::len), Some(8));
            assert_eq!(shown().await, answer["pairing_code"]);
            codes.push(answer);
        }
        assert_ne!(codes[0], codes[1]);

        let refresh = wa_events::PairingCodeRefresh::builder()
            .force_manual(true)
            .build();
        let event = wa_events::Event::PairingCodeRefresh(refresh);
        engine.handle_protocol_event(Arc::new(event)).await;
        assert_eq!(shown().await, Value::Null);

        let accepting = accept(server);
        let answer = ask().await.unwrap();
        server = soon(accepting).await.unwrap();
        assert_eq!(shown().await, answer["pairing_code"]);
        server.to_client.close();
        let ended = async {
            while !has_ended(&client) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        soon(ended).await;
        assert_eq!(shown().await, Value::Null);
        let refused = ask().await.unwrap_err();
        assert!(refused.contains("Reset its pairing"), "{refused}");
        engine.shutdown().await;
    }

    /// The account `work` with an engine that was started, and not linked.
    async fn running_account(
        dir: &Path,
    ) -> (Arc<crate::account::AccountManager>, Arc<WhatsAppEngine>) {
        let archive = Archive::open(dir.join("archive.db")).unwrap();
        archive.add_managed_account("work", 1).unwrap();
        let manager = crate::account::AccountManager::init(dir.to_path_buf(), archive)
            .await
            .unwrap();
        let engine = manager.get_account(Some("work")).await.unwrap();
        for _ in 0..200 {
            if engine.get_client().await.is_ok() {
                return (manager, engine);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("the engine did not start");
    }

    /// Gives a client a linked number, in memory only.
    async fn link(client: &Client) {
        let pn = Jid::from_str("12025550101:7@s.whatsapp.net").unwrap();
        client
            .persistence_manager()
            .modify_device(|device| device.pn = Some(pn))
            .await;
    }

    /// Holds a part of the phone's history back until `released`, as a slow download does.
    struct SlowHistory {
        released: tokio::sync::watch::Receiver<bool>,
    }

    #[whatsapp_rust::async_trait]
    impl whatsapp_rust::HistorySyncDurabilityHook for SlowHistory {
        async fn on_notification(
            &self,
            _: &whatsapp_rust::HistorySyncKey,
            _: &whatsapp_rust::HistorySyncMetadata<'_>,
            _: &[u8],
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            let _ = self.released.clone().wait_for(|released| *released).await;
            Err("released".into())
        }

        async fn on_compressed_chunk(
            &self,
            _: &whatsapp_rust::HistorySyncKey,
            _: &whatsapp_rust::HistorySyncMetadata<'_>,
            _: &[u8],
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }
    }

    /// Stopping the engine would drop the download, and WhatsApp does not send the part again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_rename_does_not_stop_a_history_download() {
        let dir = tempfile::tempdir().unwrap();
        let (manager, engine) = running_account(dir.path()).await;
        let (release, released) = tokio::sync::watch::channel(false);
        let store = SqliteStore::open(&dir.path().join("phone.db").to_string_lossy())
            .await
            .unwrap();
        let bot = Bot::builder()
            .with_backend(store)
            .with_history_sync_durability_hook(SlowHistory { released })
            .build()
            .await
            .unwrap();
        let client = bot.client();
        link(&client).await;
        *engine.client.write().await = Some(Arc::clone(&client));
        let download = tokio::spawn(async move {
            let own = "12025550101@s.whatsapp.net";
            let key = whatsapp_rust::HistorySyncKey::new(own, own, "PART");
            let _ = client.replay_history_sync_notification(&key, &[]).await;
        });
        while !engine.is_receiving_history().await {
            assert!(!download.is_finished());
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        let (refused, listed) = tokio::join!(manager.rename_account("work", "sales"), async {
            // Nobody else waits for the download.
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let list = manager.list_accounts();
            tokio::time::timeout(std::time::Duration::from_secs(5), list).await
        });
        let error = refused.unwrap_err().to_string();
        assert!(error.contains("loading chat history"), "{error}");
        assert_eq!(listed.unwrap()[0].account_id, "work");
        let running = manager.get_account(Some("work")).await.unwrap();
        assert!(Arc::ptr_eq(&running, &engine));
        assert!(engine.get_client().await.is_ok());

        let (renamed_after_release, ()) = tokio::join!(
            async {
                manager.rename_account("work", "sales").await.unwrap();
                *release.borrow()
            },
            async {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                release.send(true).unwrap();
            }
        );
        assert!(renamed_after_release);
        manager.get_account(Some("sales")).await.unwrap();
        manager.shutdown_all().await;
    }

    /// `data` as a zlib stream of stored (uncompressed) blocks.
    fn zlib_stored(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let mut blocks = data.chunks(usize::from(u16::MAX)).peekable();
        while let Some(block) = blocks.next() {
            let len = block.len() as u16;
            out.push(u8::from(blocks.peek().is_none()));
            out.extend(len.to_le_bytes());
            out.extend((!len).to_le_bytes());
            out.extend(block);
        }
        let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), byte| {
            let a = (a + u32::from(*byte)) % 65521;
            (a, (b + a) % 65521)
        });
        out.extend((b << 16 | a).to_be_bytes());
        out
    }

    /// Renaming while a large part is stored split its chats between the two IDs.
    #[tokio::test(flavor = "multi_thread")]
    async fn history_that_is_being_stored_follows_a_rename() {
        let dir = tempfile::tempdir().unwrap();
        let (manager, engine) = running_account(dir.path()).await;
        let mut history = wa::HistorySync::default();
        for chat in 0..400 {
            let jid = format!("1202555{chat:04}@s.whatsapp.net");
            let ids: Vec<String> = (0..10).map(|n| format!("{chat}-{n}")).collect();
            let messages: Vec<(&str, bool)> = ids.iter().map(|id| (id.as_str(), false)).collect();
            history.conversations.push(conversation(&jid, &messages));
        }
        let data = codec::history_sync_to_vec(&history);
        let part = wa_events::LazyHistorySync::new(
            zlib_stored(&data).into(),
            data.len(),
            wa::history_sync::HistorySyncType::INITIAL_BOOTSTRAP as i32,
            Some(1),
            Some(100),
        );
        use wa_events::EventHandler;
        engine
            .event_handler()
            .handle_event(Arc::new(wa_events::Event::HistorySync(Box::new(part))));

        manager.rename_account("work", "sales").await.unwrap();
        while engine.is_receiving_history().await {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let messages: Vec<(String, i64)> =
            rusqlite::Connection::open(dir.path().join("archive.db"))
                .unwrap()
                .prepare("SELECT account_id, COUNT(*) FROM chat_messages GROUP BY account_id")
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect();
        assert_eq!(messages, [("sales".to_string(), 4000)]);
        manager.shutdown_all().await;
    }

    /// The library stores a new login a moment after the scan.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_number_linked_a_moment_ago_is_not_unlinked_for_a_new_code() {
        let dir = tempfile::tempdir().unwrap();
        let (manager, engine) = running_account(dir.path()).await;
        link(&engine.get_client().await.unwrap()).await;

        let reset = manager.reset_unlinked_pairing("work", None).await.unwrap();
        assert!(!reset);
        let running = manager.get_account(Some("work")).await.unwrap();
        assert!(Arc::ptr_eq(&running, &engine));
        assert!(engine.is_linked().await);
        manager.shutdown_all().await;
    }

    /// Older versions left the code of the last linking in the account's folder.
    #[tokio::test]
    async fn a_code_from_an_earlier_run_is_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, _archive) = engine(dir.path());
        std::fs::write(dir.path().join("qr.html"), "<svg></svg>").unwrap();
        assert!(engine.get_qr_info().await.is_none());
    }

    fn engine(dir: &Path) -> (Arc<WhatsAppEngine>, Archive) {
        let archive = Archive::in_memory().unwrap();
        let (engine, _events) =
            WhatsAppEngine::new("work", dir.join("session.db"), archive.clone());
        (engine, archive)
    }

    /// Records a LID → phone number mapping in the account's session store.
    fn map_lid(dir: &Path, lid_user: &str, phone: &str) {
        let conn = rusqlite::Connection::open(dir.join("session.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS lid_pn_mapping (lid TEXT PRIMARY KEY, phone_number TEXT)",
        )
        .unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO lid_pn_mapping (lid, phone_number) VALUES (?1, ?2)",
            rusqlite::params![lid_user, phone],
        )
        .unwrap();
    }

    fn jid(raw: &str) -> Jid {
        Jid::from_str(raw).unwrap()
    }

    /// A live message in `chat` from `sender`; `alt` is the other person's phone-number alias.
    fn inbound(
        id: &str,
        chat: &str,
        sender: &str,
        from_me: bool,
        alt: Option<&str>,
    ) -> wa_events::InboundMessage {
        let source = MessageSource {
            chat: jid(chat),
            sender: jid(sender),
            is_from_me: from_me,
            is_group: chat.ends_with("@g.us") || chat == "status@broadcast",
            sender_alt: alt.filter(|_| !from_me).map(jid),
            recipient_alt: alt.filter(|_| from_me).map(jid),
            ..Default::default()
        };
        let info = MessageInfo {
            source,
            id: id.into(),
            push_name: "Budi".into(),
            ..Default::default()
        };
        wa_events::InboundMessage::builder()
            .message(Arc::new(wa::Message::text(format!("text {id}"))))
            .info(Arc::new(info))
            .build()
    }

    /// `message` with its time set to `secs`.
    fn at(mut message: wa_events::InboundMessage, secs: i64) -> wa_events::InboundMessage {
        let mut info = (*message.info).clone();
        info.timestamp = whatsapp_rust::Timestamp::from_secs(secs).unwrap();
        message.info = Arc::new(info);
        message
    }

    /// A history-sync message `id` in `chat`, sent at `secs`.
    fn web_message(chat: &str, id: &str, from_me: bool, secs: u64) -> wa::WebMessageInfo {
        let mut key = wa::MessageKey::default();
        key.remote_jid = Some(chat.to_string());
        key.id = Some(id.to_string());
        key.from_me = Some(from_me);
        let mut info = wa::WebMessageInfo::default();
        info.key = protobuf::MessageField::some(key);
        info.message_timestamp = Some(secs);
        info.message = protobuf::MessageField::some(wa::Message::text(format!("text {id}")));
        info
    }

    fn conversation_of(id: &str, messages: Vec<wa::WebMessageInfo>) -> wa::Conversation {
        let mut conversation = wa::Conversation::default();
        conversation.id = id.to_string();
        for info in messages {
            let mut entry = wa::HistorySyncMsg::default();
            entry.message = protobuf::MessageField::some(info);
            conversation.messages.push(entry);
        }
        conversation
    }

    fn conversation(id: &str, messages: &[(&str, bool)]) -> wa::Conversation {
        conversation_of(
            id,
            messages
                .iter()
                .enumerate()
                .map(|(i, (message_id, from_me))| {
                    web_message(id, message_id, *from_me, 1_000 + i as u64)
                })
                .collect(),
        )
    }

    fn stored(archive: &Archive, chat: &str) -> Vec<(String, Option<String>)> {
        archive
            .list_chat_messages("work", chat, None, None, 50)
            .unwrap()
            .messages
            .into_iter()
            .map(|m| (m.message_id, m.sender_jid))
            .collect()
    }

    fn personal_jids(archive: &Archive) -> Vec<String> {
        let mut jids: Vec<_> = archive
            .personal_chats(Some("work"), None)
            .unwrap()
            .into_iter()
            .map(|c| c.jid)
            .collect();
        jids.sort();
        jids
    }

    #[tokio::test]
    async fn test_live_messages_store_personal_chats_and_skip_non_chats() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        engine.store_live_chat_messages(
            &[
                inbound("G1", GROUP, BUDI, false, None),
                inbound("P1", BUDI, "628111:3@s.whatsapp.net", false, None),
                inbound("P2", BUDI, SELF_PN, true, None),
                // A LID sender with its phone number alongside joins the phone-number chat.
                inbound("P3", "55001@lid", "55001@lid", false, Some(BUDI)),
                // No phone number known: kept as a LID chat.
                inbound("L1", "55002@lid", "55002@lid", false, None),
                inbound("S1", "status@broadcast", BUDI, false, None),
                inbound("B1", "1234567890@broadcast", SELF_PN, true, None),
                inbound("N1", "120363000000000009@newsletter", BUDI, false, None),
                inbound("O1", SELF_PN, SELF_PN, true, None),
                inbound("O2", SELF_LID, SELF_LID, false, None),
            ],
            &self_jids(),
        );

        assert_eq!(personal_jids(&archive), ["55002@lid", BUDI]);
        let budi = stored(&archive, BUDI);
        let ids: Vec<_> = budi.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["P3", "P2", "P1"]);
        assert!(
            budi.iter()
                .any(|(id, s)| id == "P3" && s.as_deref() == Some(BUDI))
        );
        assert!(
            budi.iter()
                .any(|(id, s)| id == "P1" && s.as_deref() == Some(BUDI))
        );
        assert!(
            budi.iter()
                .any(|(id, s)| id == "P2" && s.as_deref() == Some(SELF_PN))
        );
        assert_eq!(stored(&archive, GROUP).len(), 1);
        assert_eq!(archive.group_chats(Some("work"), None).unwrap().len(), 1);
        for skipped in [
            "status@broadcast",
            "1234567890@broadcast",
            SELF_PN,
            SELF_LID,
        ] {
            assert!(stored(&archive, skipped).is_empty(), "{skipped}");
        }

        // The LID's phone number becomes known: its chat joins that number's chat.
        map_lid(dir.path(), "55002", "6284445555");
        engine.merge_resolved_lid_chats();
        assert_eq!(personal_jids(&archive), [BUDI, "6284445555@s.whatsapp.net"]);
        assert_eq!(
            stored(&archive, "6284445555@s.whatsapp.net"),
            [(
                "L1".to_string(),
                Some("6284445555@s.whatsapp.net".to_string())
            )]
        );
    }

    #[test]
    fn test_history_conversations_store_personal_chats() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        let self_jids = self_jids();
        let mut resolver = JidResolver::new(&engine);
        let mut ingest = |conversation: &wa::Conversation| {
            engine
                .ingest_history_conversation("work", conversation, 0, &self_jids, &mut resolver)
                .unwrap()
        };

        let mut lid_chat = conversation("55003@lid", &[("H1", false), ("H2", true)]);
        lid_chat.pn_jid = Some("628555@s.whatsapp.net".to_string());
        lid_chat.name = Some("Rina".to_string());
        assert_eq!(ingest(&lid_chat), 2);
        assert_eq!(ingest(&conversation(BUDI, &[("H3", false)])), 1);
        for skipped in [
            "status@broadcast",
            "1234567890@broadcast",
            "120363000000000009@newsletter",
            SELF_PN,
            SELF_LID,
        ] {
            assert_eq!(
                ingest(&conversation(skipped, &[("X", false)])),
                0,
                "{skipped}"
            );
        }

        assert_eq!(personal_jids(&archive), [BUDI, "628555@s.whatsapp.net"]);
        let chats = archive.personal_chats(Some("work"), None).unwrap();
        let rina = chats
            .iter()
            .find(|c| c.jid == "628555@s.whatsapp.net")
            .unwrap();
        assert_eq!(rina.name.as_deref(), Some("Rina"));
        assert_eq!(rina.message_count, 2);
        assert_eq!(
            stored(&archive, "628555@s.whatsapp.net"),
            [
                ("H2".to_string(), Some(SELF_PN.to_string())),
                ("H1".to_string(), Some("628555@s.whatsapp.net".to_string())),
            ]
        );
        assert_eq!(
            archive
                .list_chat_messages("work", "X", None, None, 1)
                .unwrap()
                .messages
                .len(),
            0
        );
        assert_eq!(
            archive
                .personal_chats(None, None)
                .unwrap()
                .iter()
                .map(|c| c.message_count)
                .sum::<i64>(),
            3
        );
    }

    #[test]
    fn test_sent_messages_are_keyed_by_the_recipient_chat() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, _archive) = engine(dir.path());
        map_lid(dir.path(), "55004", "6286667777");
        let self_jids = self_jids();
        let mut resolver = JidResolver::new(&engine);
        let mut key =
            |raw: &str| WhatsAppEngine::stored_chat_jid(&jid(raw), None, &self_jids, &mut resolver);
        assert_eq!(key(BUDI).as_deref(), Some(BUDI));
        assert_eq!(key("628111:2@s.whatsapp.net").as_deref(), Some(BUDI));
        assert_eq!(
            key("55004@lid").as_deref(),
            Some("6286667777@s.whatsapp.net")
        );
        assert_eq!(key(GROUP).as_deref(), Some(GROUP));
        for none in [
            SELF_PN,
            SELF_LID,
            "status@broadcast",
            "1234567890@broadcast",
        ] {
            assert_eq!(key(none), None, "{none}");
        }
    }

    /// A receipt of `kind` for `ids` in `chat` from `sender` (its phone number `alt`), at `secs`.
    fn receipt(
        chat: &str,
        sender: &str,
        alt: Option<&str>,
        kind: ReceiptType,
        ids: &[&str],
        secs: i64,
    ) -> wa_events::Receipt {
        wa_events::Receipt::builder()
            .source(MessageSource {
                chat: jid(chat),
                sender: jid(sender),
                is_from_me: matches!(kind, ReceiptType::ReadSelf | ReceiptType::PlayedSelf),
                is_group: chat.ends_with("@g.us"),
                sender_alt: alt.map(jid),
                ..Default::default()
            })
            .message_ids(ids.iter().map(|id| (*id).into()).collect())
            .timestamp(whatsapp_rust::Timestamp::from_secs(secs).unwrap())
            .r#type(kind)
            .offline(false)
            .build()
    }

    /// The status of a stored message and, in a group chat, its (delivered, read) counts.
    fn ticks(
        archive: &Archive,
        chat: &str,
        id: &str,
    ) -> (Option<MessageStatus>, Option<(i64, i64)>) {
        let message = archive
            .list_chat_messages("work", chat, None, None, 50)
            .unwrap()
            .messages
            .into_iter()
            .find(|m| m.message_id == id)
            .unwrap();
        (
            message.status,
            message.receipts.map(|r| (r.delivered, r.read)),
        )
    }

    fn unread(archive: &Archive, chat: &str) -> (i64, bool) {
        let state = archive.chat_read_state("work", chat).unwrap().unwrap();
        (state.unread_count, state.marked_unread)
    }

    #[tokio::test]
    async fn test_receipts_update_ticks_and_read_points() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        map_lid(dir.path(), "55001", "6284445555");
        archive
            .sync_group_chat_overviews(
                "work",
                &[GroupChatOverview {
                    jid: GROUP.to_string(),
                    participant_count: Some(3),
                    ..Default::default()
                }],
                1,
            )
            .unwrap();
        let self_jids = self_jids();
        engine.store_live_chat_messages(
            &[
                at(inbound("G1", GROUP, SELF_PN, true, None), 100),
                at(inbound("P1", RINA, SELF_PN, true, None), 100),
                at(inbound("P2", RINA, RINA, false, None), 200),
            ],
            &self_jids,
        );
        // Own messages from another device of this number are on the server already.
        assert_eq!(
            ticks(&archive, GROUP, "G1"),
            (Some(MessageStatus::Sent), Some((0, 0)))
        );
        assert_eq!(
            ticks(&archive, RINA, "P1"),
            (Some(MessageStatus::Sent), None)
        );
        assert_eq!(unread(&archive, RINA), (1, false));

        for r in [
            // The person reads from their LID; the chat is keyed by their phone number.
            receipt(
                "55001@lid",
                "55001@lid",
                None,
                ReceiptType::Read,
                &["P1"],
                300,
            ),
            receipt(
                GROUP,
                "628222@s.whatsapp.net",
                None,
                ReceiptType::Delivered,
                &["G1"],
                300,
            ),
            receipt(
                GROUP,
                "77001@lid",
                Some("628333@s.whatsapp.net"),
                ReceiptType::Read,
                &["G1"],
                310,
            ),
            // Another device of this number got the message: not a member's receipt.
            receipt(
                GROUP,
                "628999:3@s.whatsapp.net",
                None,
                ReceiptType::Delivered,
                &["G1"],
                300,
            ),
            receipt(
                "status@broadcast",
                BUDI,
                None,
                ReceiptType::Read,
                &["G1"],
                300,
            ),
            // Read on the phone.
            receipt(RINA, SELF_PN, None, ReceiptType::ReadSelf, &["P2"], 400),
        ] {
            engine.apply_receipt(&r, &self_jids);
        }
        assert_eq!(
            ticks(&archive, RINA, "P1"),
            (Some(MessageStatus::Read), None)
        );
        // Both other members got it, one read it.
        assert_eq!(
            ticks(&archive, GROUP, "G1"),
            (Some(MessageStatus::Delivered), Some((2, 1)))
        );
        let members: Vec<_> = archive
            .message_receipts("work", GROUP, "G1")
            .unwrap()
            .unwrap()
            .members
            .into_iter()
            .map(|m| m.jid)
            .collect();
        assert_eq!(members, ["628333@s.whatsapp.net", "628222@s.whatsapp.net"]);
        assert_eq!(unread(&archive, RINA), (0, false));
    }

    #[test]
    fn test_server_acks_and_read_syncs() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        map_lid(dir.path(), "55001", "6284445555");
        let self_jids = self_jids();
        let row = |id: &str, ts: i64, from_me: bool| {
            MessageEnvelope {
                chat_jid: RINA.to_string(),
                message_id: id.to_string(),
                sender_jid: Some(if from_me { SELF_PN } else { RINA }.to_string()),
                push_name: None,
                from_me,
                timestamp_ms: ts,
                origin: if from_me {
                    MessageOrigin::Sent
                } else {
                    MessageOrigin::Live
                },
                status: from_me.then_some(MessageStatus::Pending),
            }
            .into_row("text", Some(format!("text {id}")))
        };
        archive
            .insert_chat_messages(
                "work",
                &[
                    row("S1", 1_000, true),
                    row("S2", 2_000, true),
                    row("I1", 3_000, false),
                ],
            )
            .unwrap();
        let ack = |id: &str, class: &str, error: Option<&str>| {
            wa_events::ServerAck::builder()
                .id(id.to_string())
                .class(class.to_string())
                .from(jid(RINA))
                .maybe_error(error.map(str::to_string))
                .build()
        };
        engine.apply_server_ack(&ack("S1", "message", None), &self_jids);
        engine.apply_server_ack(&ack("S2", "message", Some("479")), &self_jids);
        engine.apply_server_ack(&ack("S2", "receipt", None), &self_jids);
        assert_eq!(ticks(&archive, RINA, "S1").0, Some(MessageStatus::Sent));
        assert_eq!(ticks(&archive, RINA, "S2").0, Some(MessageStatus::Error));
        // A refusal that names no chat finds the message this device sent.
        let sent = row("S3", 2_500, true);
        assert!(engine.store_outgoing_row(Some(&sent)));
        let refusal = wa_events::ServerAck::builder()
            .id("S3".to_string())
            .error("479".to_string())
            .build();
        engine.apply_server_ack(&refusal, &self_jids);
        assert_eq!(ticks(&archive, RINA, "S3").0, Some(MessageStatus::Error));

        // Marked unread, then read, on the phone, which names the chat by the person's LID.
        let sync = |read: bool, last_secs: Option<i64>, at_secs: i64| {
            let mut action = wa::sync_action_value::MarkChatAsReadAction::default();
            action.read = Some(read);
            if let Some(secs) = last_secs {
                let mut range = wa::sync_action_value::SyncActionMessageRange::default();
                range.last_message_timestamp = Some(secs);
                action.message_range = protobuf::MessageField::some(range);
            }
            wa_events::MarkChatAsReadUpdate::builder()
                .jid(jid("55001@lid"))
                .timestamp(whatsapp_rust::Timestamp::from_secs(at_secs).unwrap())
                .action(Box::new(action))
                .from_full_sync(false)
                .build()
        };
        // The reply S2 read the chat up to it; I1 came after.
        assert_eq!(unread(&archive, RINA), (1, false));
        engine.apply_chat_read_sync(&sync(false, None, 10), &self_jids);
        assert_eq!(unread(&archive, RINA), (1, true));
        // The read covers the messages up to the range's newest one (in seconds).
        engine.apply_chat_read_sync(&sync(true, Some(2), 10), &self_jids);
        assert_eq!(unread(&archive, RINA), (1, false));
        engine.apply_chat_read_sync(&sync(true, Some(3), 10), &self_jids);
        assert_eq!(unread(&archive, RINA), (0, false));
        // Without a range, up to when it was made.
        archive
            .insert_chat_messages("work", &[row("I2", 20_000, false)])
            .unwrap();
        engine.apply_chat_read_sync(&sync(true, None, 10), &self_jids);
        assert_eq!(unread(&archive, RINA), (1, false));
        engine.apply_chat_read_sync(&sync(true, None, 30), &self_jids);
        assert_eq!(unread(&archive, RINA), (0, false));
    }

    #[test]
    fn test_history_conversations_carry_read_state() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        map_lid(dir.path(), "55001", "6284445555");
        let self_jids = self_jids();
        let mut resolver = JidResolver::new(&engine);
        let initial = wa::history_sync::HistorySyncType::INITIAL_BOOTSTRAP as i32;
        let on_demand = wa::history_sync::HistorySyncType::ON_DEMAND as i32;

        let mut own = web_message(GROUP, "H2", true, 1_001);
        own.status = Some(wa::web_message_info::Status::DELIVERY_ACK);
        for (member, read_secs) in [("55001@lid", 1_005), (SELF_PN, 1_006)] {
            let mut receipt = wa::UserReceipt::default();
            receipt.user_jid = member.to_string();
            receipt.read_timestamp = Some(read_secs);
            own.user_receipt.push(receipt);
        }
        let mut group = conversation_of(
            GROUP,
            vec![
                web_message(GROUP, "H1", false, 1_000),
                own,
                web_message(GROUP, "H3", false, 1_002),
                web_message(GROUP, "H4", false, 1_003),
            ],
        );
        group.unread_count = Some(2);
        engine
            .ingest_history_conversation("work", &group, initial, &self_jids, &mut resolver)
            .unwrap();
        // The two newest incoming messages are unread.
        assert_eq!(unread(&archive, GROUP), (2, false));
        assert_eq!(
            archive
                .chat_read_state("work", GROUP)
                .unwrap()
                .unwrap()
                .read_upto_ms,
            Some(1_000_000)
        );
        assert_eq!(
            ticks(&archive, GROUP, "H2"),
            (Some(MessageStatus::Delivered), Some((1, 1)))
        );
        let info = archive
            .message_receipts("work", GROUP, "H2")
            .unwrap()
            .unwrap();
        assert_eq!(info.members.len(), 1);
        assert_eq!(info.members[0].jid, RINA);
        assert_eq!(info.members[0].read_ms, Some(1_005_000));

        // Marked unread, with no unread count given: nothing is unread.
        let mut budi = conversation(BUDI, &[("B1", false), ("B2", false)]);
        budi.marked_as_unread = Some(true);
        engine
            .ingest_history_conversation("work", &budi, initial, &self_jids, &mut resolver)
            .unwrap();
        assert_eq!(unread(&archive, BUDI), (0, true));

        // An on-demand page only brings older messages; the read state stays.
        let mut older = conversation_of(GROUP, vec![web_message(GROUP, "H0", false, 900)]);
        older.unread_count = Some(1);
        engine
            .ingest_history_conversation("work", &older, on_demand, &self_jids, &mut resolver)
            .unwrap();
        assert_eq!(unread(&archive, GROUP), (2, false));
    }

    #[test]
    fn test_hd_photos_and_videos_show_once_live_and_from_history() {
        use crate::archive::media_fixtures::{AssociationType, media, second};
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        let self_jids = self_jids();
        let with = |mut inbound: wa_events::InboundMessage, message: wa::Message| {
            inbound.message = Arc::new(message);
            inbound
        };
        // Live: the standard photo, then the message with its HD file.
        engine.store_live_chat_messages(
            &[with(
                inbound("P", BUDI, BUDI, false, None),
                media(false, "Beach", "/sd"),
            )],
            &self_jids,
        );
        engine.store_live_chat_messages(
            &[with(
                inbound("C", BUDI, BUDI, false, None),
                second(
                    media(false, "Beach", "/hd"),
                    AssociationType::HD_IMAGE_DUAL_UPLOAD,
                    "P",
                ),
            )],
            &self_jids,
        );
        // A history page lists the newer message first: the HD file before its video.
        let history = |id: &str, secs, message: wa::Message| {
            let mut info = web_message(GROUP, id, false, secs);
            info.message = protobuf::MessageField::some(message);
            info
        };
        let group = conversation_of(
            GROUP,
            vec![
                history(
                    "VC",
                    1_002,
                    second(
                        media(true, "", "/hd-video"),
                        AssociationType::HD_VIDEO_DUAL_UPLOAD,
                        "V",
                    ),
                ),
                history("V", 1_000, media(true, "", "/sd-video")),
            ],
        );
        let mut resolver = JidResolver::new(&engine);
        assert_eq!(
            engine
                .ingest_history_conversation("work", &group, 0, &self_jids, &mut resolver)
                .unwrap(),
            1
        );

        let shown = |chat| -> Vec<(String, String, bool)> {
            archive
                .list_chat_messages("work", chat, None, None, 50)
                .unwrap()
                .messages
                .into_iter()
                .map(|m| (m.message_id, m.kind, m.hd))
                .collect()
        };
        assert_eq!(shown(BUDI), [("P".to_string(), "image".to_string(), true)]);
        assert_eq!(shown(GROUP), [("V".to_string(), "video".to_string(), true)]);
    }

    #[tokio::test]
    async fn test_full_size_media_prefers_hd_and_falls_back_to_standard() {
        use crate::archive::HdMedia;
        use crate::archive::media_fixtures::{AssociationType, media, second};
        let sd = media(true, "", "/sd");
        // The archive lists a video's better files best first: HD, streamed HD, original.
        let file = |id: &str, path: &str, association| HdMedia {
            message_id: id.to_string(),
            raw: codec::message_to_vec(&second(media(true, "", path), association, "P")),
        };
        let stored = StoredMedia {
            message_id: "P".to_string(),
            kind: "video".to_string(),
            mime_type: Some("video/mp4".to_string()),
            thumbnail: None,
            raw: Some(codec::message_to_vec(&sd)),
            sender_jid: Some(BUDI.to_string()),
            from_me: false,
            hd: vec![
                file("C5", "/hd", AssociationType::HD_VIDEO_DUAL_UPLOAD),
                file(
                    "C22",
                    "/streamed",
                    AssociationType::STREAMED_HD_VIDEO_DUAL_UPLOAD,
                ),
                file(
                    "C23",
                    "/original",
                    AssociationType::ORIGINAL_VIDEO_DUAL_UPLOAD,
                ),
            ],
        };
        let plan = |stored: &StoredMedia, quality| -> Vec<(String, String, bool)> {
            attachment_sources(stored, Some(&sd), quality)
                .into_iter()
                .map(|s| (s.message_id, s.media.direct_path, s.reupload))
                .collect()
        };
        let source = |id: &str, path: &str, reupload| (id.to_string(), path.to_string(), reupload);
        // The better files in order, then the standard one; only the first asks the phone to
        // upload it again when it expired.
        assert_eq!(
            plan(&stored, MediaQuality::Hd),
            [
                source("C5", "/hd", true),
                source("C22", "/streamed", false),
                source("C23", "/original", false),
                source("P", "/sd", false)
            ]
        );
        assert_eq!(plan(&stored, MediaQuality::Sd), [source("P", "/sd", true)]);
        let standard_only = StoredMedia {
            hd: Vec::new(),
            ..stored.clone()
        };
        assert_eq!(
            plan(&standard_only, MediaQuality::Hd),
            [source("P", "/sd", true)]
        );

        let sources = attachment_sources(&stored, Some(&sd), MediaQuality::Hd);
        let path = |s: &AttachmentSource| s.media.direct_path.clone().into_bytes();
        let (bytes, served) = first_fetched(&sources, |s| async move { Ok(path(s)) })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (bytes.as_slice(), served.message_id.as_str()),
            (&b"/hd"[..], "C5")
        );
        // Each file WhatsApp no longer serves falls back to the next one.
        let failing = |ids: &'static [&'static str]| {
            move |s: &AttachmentSource| {
                let failed = ids.contains(&s.message_id.as_str());
                let bytes = path(s);
                async move {
                    if failed {
                        Err(anyhow!("expired"))
                    } else {
                        Ok(bytes)
                    }
                }
            }
        };
        let (_, served) = first_fetched(&sources, failing(&["C5", "C22"]))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(served.message_id, "C23");
        let (bytes, served) = first_fetched(&sources, failing(&["C5", "C22", "C23"]))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (bytes.as_slice(), served.message_id.as_str()),
            (&b"/sd"[..], "P")
        );
        // Neither can be fetched: the standard file's failure is reported.
        let failure = first_fetched(&sources, |s| async move {
            Err::<Vec<u8>, _>(anyhow!("{} failed", s.message_id))
        })
        .await
        .err()
        .unwrap();
        assert_eq!(failure.to_string(), "P failed");
        assert!(
            first_fetched(&[], |_| async { Ok(Vec::new()) })
                .await
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn test_chat_jid_from_input() {
        assert_eq!(chat_jid_from_input(" +62 811-1 ").as_deref(), None);
        assert_eq!(
            chat_jid_from_input("+62 812-3456-789").as_deref(),
            Some("628123456789@s.whatsapp.net")
        );
        assert_eq!(
            chat_jid_from_input("628111:4@s.whatsapp.net").as_deref(),
            Some(BUDI)
        );
        assert_eq!(chat_jid_from_input(GROUP).as_deref(), Some(GROUP));
        assert_eq!(
            chat_jid_from_input("55001@lid").as_deref(),
            Some("55001@lid")
        );
        assert_eq!(chat_jid_from_input("status@broadcast"), None);
        assert_eq!(chat_jid_from_input("1@newsletter"), None);
    }

    const SITI: &str = "628222@s.whatsapp.net";

    /// `inbound` carrying `message` instead of its text.
    fn carrying(
        mut inbound: wa_events::InboundMessage,
        message: wa::Message,
    ) -> wa_events::InboundMessage {
        inbound.message = Arc::new(message);
        inbound
    }

    /// A protocol message of `kind` naming message `target`, editing it to `edited` when given.
    fn protocol(
        kind: wa::message::protocol_message::Type,
        target: &str,
        edited: Option<(&str, i64)>,
    ) -> wa::Message {
        let mut key = wa::MessageKey::default();
        key.id = Some(target.to_string());
        let mut protocol = wa::message::ProtocolMessage::default();
        protocol.key = protobuf::MessageField::some(key);
        protocol.r#type = Some(kind);
        if let Some((text, at_ms)) = edited {
            protocol.edited_message = protobuf::MessageField::some(wa::Message::text(text));
            protocol.timestamp_ms = Some(at_ms);
        }
        let mut message = wa::Message::default();
        message.protocol_message = protobuf::MessageField::some(protocol);
        message
    }

    fn revoke(target: &str) -> wa::Message {
        protocol(wa::message::protocol_message::Type::REVOKE, target, None)
    }

    /// An edit as WhatsApp sends it: the protocol message inside an `editedMessage` wrapper.
    fn edit(target: &str, text: &str, at_ms: i64) -> wa::Message {
        let mut wrapper = wa::message::FutureProofMessage::default();
        wrapper.message = protobuf::MessageField::some(protocol(
            wa::message::protocol_message::Type::MESSAGE_EDIT,
            target,
            Some((text, at_ms)),
        ));
        let mut message = wa::Message::default();
        message.edited_message = protobuf::MessageField::some(wrapper);
        message
    }

    /// `(id, kind, body, deleted, edited_ms)` of a stored message.
    type Shown = (
        String,
        String,
        Option<String>,
        Option<Deletion>,
        Option<i64>,
    );

    /// What a chat's messages show, newest first.
    fn contents(archive: &Archive, chat: &str) -> Vec<Shown> {
        archive
            .list_chat_messages("work", chat, None, None, 50)
            .unwrap()
            .messages
            .into_iter()
            .map(|m| (m.message_id, m.kind, m.body, m.deleted, m.edited_ms))
            .collect()
    }

    #[tokio::test]
    async fn test_live_revokes_and_edits_change_the_messages_they_name() {
        use crate::archive::media_fixtures::media;
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        let self_jids = self_jids();
        engine.store_live_chat_messages(
            &[
                at(
                    carrying(
                        inbound("P", GROUP, BUDI, false, None),
                        media(false, "Beach", "/sd"),
                    ),
                    1,
                ),
                at(inbound("T", GROUP, BUDI, false, None), 2),
                at(inbound("S", GROUP, SITI, false, None), 3),
                at(inbound("O", BUDI, SELF_PN, true, None), 4),
            ],
            &self_jids,
        );
        // The photo was opened: its file is cached in the account folder.
        let cached = engine.media_cache_path(GROUP, "P", "media");
        std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
        std::fs::write(&cached, b"jpeg").unwrap();

        engine.store_live_chat_messages(
            &[
                at(
                    carrying(inbound("RV1", GROUP, BUDI, false, None), revoke("P")),
                    10,
                ),
                at(
                    carrying(
                        inbound("ED1", GROUP, BUDI, false, None),
                        edit("T", "edited text", 11_000),
                    ),
                    11,
                ),
                // Someone else's revoke in a group comes from an admin.
                at(
                    carrying(inbound("RV2", GROUP, BUDI, false, None), revoke("S")),
                    12,
                ),
                // An edit by someone who did not send the message changes nothing.
                at(
                    carrying(
                        inbound("ED2", GROUP, SITI, false, None),
                        edit("T", "not theirs", 13_000),
                    ),
                    13,
                ),
                // In a personal chat the other person cannot delete this number's message.
                at(
                    carrying(inbound("RV3", BUDI, BUDI, false, None), revoke("O")),
                    14,
                ),
            ],
            &self_jids,
        );

        assert_eq!(
            contents(&archive, GROUP),
            [
                (
                    "S".to_string(),
                    "text".to_string(),
                    None,
                    Some(Deletion::Admin),
                    None
                ),
                (
                    "T".to_string(),
                    "text".to_string(),
                    Some("edited text".to_string()),
                    None,
                    Some(11_000)
                ),
                (
                    "P".to_string(),
                    "image".to_string(),
                    None,
                    Some(Deletion::Sender),
                    None
                ),
            ]
        );
        assert!(!cached.exists(), "the deleted photo's cached file stays");
        assert_eq!(contents(&archive, BUDI)[0].3, None);
    }

    #[tokio::test]
    async fn test_history_lists_deleted_and_edited_messages_as_themselves() {
        use wa::web_message_info::StubType;
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        let self_jids = self_jids();
        // Stored live before it was deleted.
        engine.store_live_chat_messages(
            &[at(inbound("LIVE", GROUP, BUDI, false, None), 900)],
            &self_jids,
        );
        let from_budi = |mut info: wa::WebMessageInfo| {
            info.participant = Some(BUDI.to_string());
            info
        };
        // A message deleted for everyone: a stub keyed by the revoke's id, with the message's
        // time and id.
        let stub = |key_id: &str, secs, stub: StubType, parameters: &[&str]| {
            let mut info = from_budi(web_message(GROUP, key_id, false, secs));
            info.message = protobuf::MessageField::none();
            info.message_stub_type = Some(stub);
            info.message_stub_parameters = parameters.iter().map(|p| p.to_string()).collect();
            info
        };
        let mut edited = from_budi(web_message(GROUP, "ED", false, 2_000));
        edited.message = protobuf::MessageField::some(edit("ORIG2", "final words", 2_500_000));
        let group = conversation_of(
            GROUP,
            vec![
                from_budi(web_message(GROUP, "PLAIN", false, 3_000)),
                edited,
                stub("RV", 1_000, StubType::REVOKE, &["ORIG"]),
                stub("AR", 950, StubType::ADMIN_REVOKE, &["GONE", "55009@lid"]),
                stub("RVL", 900, StubType::REVOKE, &["LIVE"]),
            ],
        );
        let mut resolver = JidResolver::new(&engine);
        engine
            .ingest_history_conversation("work", &group, 0, &self_jids, &mut resolver)
            .unwrap();

        let row = |id: &str, body: Option<&str>, deleted, edited_ms| {
            (
                id.to_string(),
                "text".to_string(),
                body.map(str::to_string),
                deleted,
                edited_ms,
            )
        };
        assert_eq!(
            contents(&archive, GROUP),
            [
                row("PLAIN", Some("text PLAIN"), None, None),
                row("ORIG2", Some("final words"), None, Some(2_500_000)),
                row("ORIG", None, Some(Deletion::Sender), None),
                row("GONE", None, Some(Deletion::Admin), None),
                row("LIVE", None, Some(Deletion::Sender), None),
            ]
        );
    }

    #[test]
    fn test_delete_for_me_on_another_device_removes_the_message() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        let self_jids = self_jids();
        engine.store_live_chat_messages(
            &[
                at(inbound("D", BUDI, BUDI, false, None), 1),
                at(inbound("K", BUDI, BUDI, false, None), 2),
            ],
            &self_jids,
        );
        let page = archive
            .list_chat_messages("work", BUDI, None, None, 50)
            .unwrap();
        let row = page
            .messages
            .iter()
            .find(|m| m.message_id == "D")
            .unwrap()
            .id;
        let update = |id: &str| {
            wa_events::DeleteMessageForMeUpdate::builder()
                .chat_jid(jid(BUDI))
                .message_id(id.to_string())
                .from_me(false)
                .timestamp(whatsapp_rust::Timestamp::from_secs(5).unwrap())
                .action(Box::default())
                .from_full_sync(false)
                .build()
        };
        engine.apply_delete_for_me(&update("D"), &self_jids);
        // One deleted before it is stored here goes once it arrives.
        engine.apply_delete_for_me(&update("LATER"), &self_jids);
        engine.store_live_chat_messages(
            &[at(inbound("LATER", BUDI, BUDI, false, None), 3)],
            &self_jids,
        );

        let ids: Vec<String> = contents(&archive, BUDI)
            .into_iter()
            .map(|(id, ..)| id)
            .collect();
        assert_eq!(ids, ["K"]);
        let removed = archive
            .list_chat_message_changes("work", BUDI, page.now_ms)
            .unwrap()
            .removed;
        assert_eq!(removed.len(), 2);
        assert_eq!(removed[0], row);
    }

    #[tokio::test]
    async fn test_full_history_sync_answers_match_their_request() {
        use wa::message::peer_data_operation_request_response_message::peer_data_operation_result::FullHistorySyncOnDemandResponseCode as C;
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        let answer = |request: Option<&str>, stanza: Option<&str>, code: Option<C>| {
            wa_events::FullHistorySyncOnDemandResponse::builder()
                .maybe_request_id(request.map(ToString::to_string))
                .maybe_stanza_id(stanza.map(ToString::to_string))
                .maybe_response_code(code)
                .build()
        };
        let latest = || {
            archive
                .latest_full_history_sync("work", now_millis())
                .unwrap()
                .unwrap()
        };

        // An answer for another request leaves this one waiting.
        archive
            .begin_full_history_sync("work", "REQ1", None, Some(90), now_millis())
            .unwrap();
        engine.apply_full_history_sync_answer(&answer(
            Some("OTHER"),
            None,
            Some(C::REQUEST_SUCCESS),
        ));
        assert_eq!(latest().response, None);

        // A regular phone's refusal, matched by the echoed request id.
        engine.apply_full_history_sync_answer(&answer(
            Some("REQ1"),
            Some("STANZA"),
            Some(C::ERROR_REQUEST_ON_NON_SMB_PRIMARY),
        ));
        let refused = latest();
        assert_eq!(refused.response, Some(FullSyncResponse::NotBusiness));
        assert!(refused.answered_ms.is_some());

        // Without request metadata the stanza id names the request; no code reads as unknown.
        archive
            .begin_full_history_sync("work", "REQ2", None, None, now_millis())
            .unwrap();
        engine.apply_full_history_sync_answer(&answer(None, Some("REQ2"), None));
        let unknown = latest();
        assert_eq!(unknown.request_id, "REQ2");
        assert_eq!(unknown.response, Some(FullSyncResponse::Unknown));
    }

    #[tokio::test]
    async fn test_full_history_sync_needs_a_connected_account_and_a_valid_period() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, archive) = engine(dir.path());
        let code = |result: Result<FullHistorySync>| {
            result
                .unwrap_err()
                .downcast::<ChatError>()
                .expect("a ChatError")
                .code()
        };
        assert_eq!(
            code(engine.request_full_history_sync(None, Some(0)).await),
            "invalid"
        );
        assert_eq!(
            code(
                engine
                    .request_full_history_sync(None, Some(MAX_FULL_SYNC_DAYS + 1))
                    .await
            ),
            "invalid"
        );
        assert_eq!(
            code(engine.request_full_history_sync(Some(0), None).await),
            "invalid"
        );
        let tomorrow = (now_secs() + 86_400) as u64;
        assert_eq!(
            code(
                engine
                    .request_full_history_sync(Some(tomorrow), Some(1))
                    .await
            ),
            "invalid"
        );
        // A date alone runs up to today, so one older than the longest period is refused.
        let too_old = (now_secs() - (i64::from(MAX_FULL_SYNC_DAYS) + 10) * 86_400) as u64;
        assert_eq!(
            code(engine.request_full_history_sync(Some(too_old), None).await),
            "invalid"
        );
        assert_eq!(
            code(
                engine
                    .request_full_history_sync(Some(1_767_225_600), None)
                    .await
            ),
            "offline"
        );
        // Nothing was recorded for the refused requests.
        assert!(
            archive
                .latest_full_history_sync("work", now_millis())
                .unwrap()
                .is_none()
        );
    }

    /// The WhatsApp library builds without a TLS provider, and then no account can connect.
    #[tokio::test]
    async fn test_whatsapp_clients_start_tls_handshakes() {
        use tokio::io::AsyncReadExt;
        use tokio::time::{Duration, timeout};
        use whatsapp_rust::http::UreqHttpClient;
        use whatsapp_rust::transport::{TokioWebSocketTransportFactory, TransportFactory};
        use whatsapp_rust::wacore::net::{HttpClient, HttpRequest};
        /// Record type of a TLS ClientHello.
        const TLS_HANDSHAKE: u8 = 0x16;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        // Reads the first byte a client sends, then hangs up.
        let first_byte = || {
            timeout(Duration::from_secs(5), async {
                listener.accept().await.unwrap().0.read_u8().await.unwrap()
            })
        };

        let socket = TokioWebSocketTransportFactory::new().with_url(format!("wss://{address}/"));
        let (sent, _) = tokio::join!(first_byte(), socket.create_transport());
        assert_eq!(sent, Ok(TLS_HANDSHAKE), "WebSocket");

        let http = UreqHttpClient::new();
        let request = HttpRequest::get(format!("https://{address}/"));
        let (sent, _) = tokio::join!(first_byte(), http.execute(request));
        assert_eq!(sent, Ok(TLS_HANDSHAKE), "HTTP");
    }
}
