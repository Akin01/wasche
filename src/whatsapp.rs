//! WhatsApp protocol integration, client lifecycle, QR pairing, and message transmission.

use anyhow::{Context, Result, anyhow};
use qrcode::QrCode;
use qrcode::render::unicode;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use tokio::sync::{RwLock, mpsc};
use tracing::{debug, info, warn};

use whatsapp_rust::pair::NATIVE_CAMERA_DEEP_LINK_PREFIX;
use whatsapp_rust::prelude::{
    Bot, BotHandle, Client, Jid, MessageBuilderExt, MessageExt, SendOptions, wa,
};
use whatsapp_rust::store::SqliteStore;
use whatsapp_rust::types::events as wa_events;
use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
use whatsapp_rust::wacore::store::DevicePropsOverride;
use whatsapp_rust::wacore_binary::JidExt;
use whatsapp_rust::waproto::codec;
use whatsapp_rust::{
    AppStateResyncMode, GroupHierarchy, GroupMetadata, GroupOverview, ParticipantType,
    ProfilePictureRequest, ProfilePictureTarget, ProfilePictureType, SubgroupKind, WAPatchName,
};

use crate::archive::{
    Archive, ChatMessageRow, Contact, GroupChatHistoryInfo, GroupChatMetadata, GroupChatOverview,
    GroupChatParticipantRow, GroupSendBlock, MessageAnchor, MessageOrigin, StoredMedia,
};

/// Group-chat failures that callers surface as distinct HTTP statuses / tool errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupChatError {
    /// The account is not connected to WhatsApp (409).
    Offline,
    /// No message of the chat is stored, so there is no anchor for a history request (422).
    NoAnchor,
    /// Sending to the group chat is not allowed for this number (403).
    SendBlocked(GroupSendBlock),
    /// The group chat is neither cached nor fetchable (404).
    NotFound(String),
    /// Fetching from WhatsApp failed and nothing is cached (502).
    FetchFailed(String),
}

impl GroupChatError {
    /// Stable machine-readable code for API responses.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::NoAnchor => "no_anchor",
            Self::SendBlocked(_) => "group_send_blocked",
            Self::NotFound(_) => "not_found",
            Self::FetchFailed(_) => "fetch_failed",
        }
    }
}

impl std::fmt::Display for GroupChatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Offline => f.write_str("The WhatsApp account is not connected"),
            Self::NoAnchor => f.write_str(
                "No message of this group chat is stored yet; history becomes syncable after the first new message arrives",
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
            Self::NotFound(msg) | Self::FetchFailed(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for GroupChatError {}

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

pub struct WhatsAppEngine {
    /// Managed account this engine belongs to; contact syncs link to it. Updated on rename.
    account_id: std::sync::RwLock<String>,
    archive: Archive,
    session_db_path: PathBuf,
    client: Arc<RwLock<Option<Arc<Client>>>>,
    status: Arc<RwLock<ConnectionStatus>>,
    qr_info: Arc<RwLock<Option<QrInfo>>>,
    bot_handle: Arc<tokio::sync::Mutex<Option<BotHandle>>>,
    event_tx: mpsc::UnboundedSender<Arc<wa_events::Event>>,
    /// Media cache files whose download failed this run (expired on the CDN): previews do not
    /// ask again until a restart, or until a full-size open re-uploads and caches them.
    media_misses: std::sync::Mutex<HashSet<PathBuf>>,
    /// Bounds parallel media downloads: a scrolled chat requests many previews at once, and
    /// each holds its file in memory until it is cached.
    media_downloads: tokio::sync::Semaphore,
}

struct EngineEventHandler {
    tx: mpsc::UnboundedSender<Arc<wa_events::Event>>,
}

impl wa_events::EventHandler for EngineEventHandler {
    fn handle_event(&self, event: Arc<wa_events::Event>) {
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
            session_db_path,
            client: Arc::new(RwLock::new(None)),
            status: Arc::new(RwLock::new(ConnectionStatus::Disconnected)),
            qr_info: Arc::new(RwLock::new(None)),
            bot_handle: Arc::new(tokio::sync::Mutex::new(None)),
            event_tx: tx,
            media_misses: std::sync::Mutex::new(HashSet::new()),
            media_downloads: tokio::sync::Semaphore::new(4),
        });

        (engine, rx)
    }

    pub fn account_id(&self) -> String {
        self.account_id.read().unwrap().clone()
    }

    pub fn set_account_id(&self, account_id: &str) {
        *self.account_id.write().unwrap() = account_id.to_string();
    }

    pub async fn shutdown(&self) {
        let release = if let Some(client) = self.client.read().await.as_ref() {
            Some(client.store_release())
        } else {
            None
        };

        if let Some(handle) = self.bot_handle.lock().await.take() {
            let _ = handle.shutdown().await;
        }

        *self.client.write().await = None;
        *self.status.write().await = ConnectionStatus::Disconnected;
        *self.qr_info.write().await = None;

        if let Some(r) = release {
            let _ = tokio::time::timeout(tokio::time::Duration::from_millis(1500), r.wait()).await;
        }
    }
    pub async fn start(
        self: &Arc<Self>,
        mut event_rx: mpsc::UnboundedReceiver<Arc<wa_events::Event>>,
    ) -> Result<()> {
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

        let event_handler = EngineEventHandler {
            tx: self.event_tx.clone(),
        };

        let bot = Bot::builder()
            .with_backend(store)
            .with_device_props(
                DevicePropsOverride::new()
                    .with_os("Windows".to_string())
                    .with_platform_type(wa::device_props::PlatformType::CHROME),
            )
            .with_event_handler(event_handler)
            .build()
            .await
            .context("Failed to build WhatsApp Bot")?;

        let handle = bot.spawn();
        let client = handle.client();

        *self.client.write().await = Some(client);
        *self.bot_handle.lock().await = Some(handle);
        *self.status.write().await = ConnectionStatus::Connecting;

        // Process incoming events in a background loop
        let this = Arc::clone(self);
        tokio::spawn(async move {
            while let Some(event) = event_rx.recv().await {
                this.handle_protocol_event(event).await;
            }
        });

        Ok(())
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
                *self.qr_info.write().await = None;
                *self.status.write().await = ConnectionStatus::Connecting;
                info!("WhatsApp successfully paired with device id: {}", pair.id);
            }
            E::PairingQrCodesExhausted(exhausted) => {
                *self.qr_info.write().await = None;
                warn!(
                    "WhatsApp pairing QR codes exhausted (disconnected: {})",
                    exhausted.disconnected
                );
                if exhausted.disconnected {
                    if let Some(client) = self.client.read().await.clone() {
                        tokio::spawn(async move {
                            let _ = client.reconnect_immediately().await;
                        });
                    }
                }
            }
            E::Connected(_) => {
                *self.qr_info.write().await = None;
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
                self.store_live_group_messages(&batch.messages);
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
                    Ok(Ok(stored)) => {
                        info!("Stored {stored} group chat messages from a history sync")
                    }
                    Ok(Err(e)) => warn!("Group chat history sync ingestion failed: {e}"),
                    Err(e) => warn!("Group chat history sync task failed: {e}"),
                }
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
                            Some(update.timestamp.timestamp()),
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
            E::Disconnected(d) => {
                info!("WhatsApp client disconnected: {:?}", d);
                let (stored_phone, _) = self.read_stored_identity();
                if stored_phone.is_some() {
                    *self.status.write().await = ConnectionStatus::Connecting;
                } else {
                    *self.status.write().await = ConnectionStatus::Disconnected;
                }
                if let Some(client) = self.client.read().await.clone() {
                    let status_ref = Arc::clone(&self.status);
                    tokio::spawn(async move {
                        let mut backoff_secs = 2u64;
                        const MAX_BACKOFF_SECS: u64 = 60u64;
                        loop {
                            tokio::time::sleep(tokio::time::Duration::from_secs(backoff_secs))
                                .await;
                            {
                                let current_status = status_ref.read().await;
                                if matches!(
                                    *current_status,
                                    ConnectionStatus::Connected { .. }
                                        | ConnectionStatus::Disconnected
                                ) {
                                    break;
                                }
                            }
                            info!(
                                "Attempting to reconnect WhatsApp client (backoff: {}s)...",
                                backoff_secs
                            );
                            let _ = client.reconnect_immediately().await;
                            backoff_secs = std::cmp::min(backoff_secs * 2, MAX_BACKOFF_SECS);
                        }
                    });
                }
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

    pub async fn get_status(&self) -> ConnectionStatus {
        self.status.read().await.clone()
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

    pub async fn get_qr_info(&self) -> Option<QrInfo> {
        let in_memory = self.qr_info.read().await.clone();
        if in_memory.is_some() {
            return in_memory;
        }

        if let Some(parent) = self.session_db_path.parent() {
            let html_path = parent.join("qr.html");
            if html_path.exists() {
                if let Ok(html) = std::fs::read_to_string(&html_path) {
                    if let Some(start) = html.find("<svg") {
                        if let Some(end) = html.find("</svg>") {
                            let svg = html[start..=end + 5].to_string();
                            let info = QrInfo {
                                raw_code: String::new(),
                                deep_link: String::new(),
                                ascii_qr: String::new(),
                                svg_qr: svg,
                                html_path: Some(html_path.to_string_lossy().to_string()),
                            };
                            return Some(info);
                        }
                    }
                }
            }
        }
        None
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
        let sent_row = self.sent_group_row(&client, &jid, &message, message_id.as_str());

        let req = whatsapp_rust::SendRequest::new(&jid, message).with_options(options);
        client
            .send(req)
            .await
            .map_err(|e| anyhow!("Send failed: {}", e))?;
        self.store_sent_row(sent_row);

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
        let sent_row = self.sent_group_row(&client, &jid, &message, message_id.as_str());
        let req = whatsapp_rust::SendRequest::new(&jid, message).with_options(options);
        client
            .send(req)
            .await
            .map_err(|e| anyhow!("Send media failed: {}", e))?;
        self.store_sent_row(sent_row);

        Ok(message_id.into_string())
    }

    pub async fn pair_with_phone(&self, phone: &str) -> Result<String> {
        let client = self.get_client().await?;
        let code = client
            .pair_with_code(whatsapp_rust::pair_code::PairCodeOptions {
                phone_number: phone.to_string(),
                ..Default::default()
            })
            .await
            .map_err(|e| anyhow!("Failed to pair with phone number: {}", e))?;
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

/// Group chats (`…@g.us`): listing, metadata, history and the send guard.
impl WhatsAppEngine {
    /// The client, or [`GroupChatError::Offline`] when the account is not connected.
    async fn connected_client(&self) -> Result<Arc<Client>> {
        if !self.is_connected().await {
            return Err(GroupChatError::Offline.into());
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
            if let Err(e) = this.list_group_chats().await {
                warn!("Group chat list refresh failed: {e}");
            }
        });
    }

    /// Lists every group chat this number participates in and stores the list; groups no
    /// longer returned get `left_at`.
    pub async fn list_group_chats(&self) -> Result<Vec<GroupOverview>> {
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
    /// so it is the fallback when the real picture cannot be fetched. Downloads are cached in
    /// the account folder; expired media opened full size is re-uploaded by the phone.
    pub async fn chat_media(
        &self,
        group_jid: &str,
        message_id: &str,
        preview: bool,
    ) -> Result<(Vec<u8>, String)> {
        let jid = parse_group_jid(group_jid)?;
        let stored = self
            .archive
            .chat_message_media(&self.account_id(), &jid.to_string(), message_id)?
            .ok_or_else(|| GroupChatError::NotFound("The message is not stored".into()))?;
        let message = stored
            .raw
            .as_deref()
            .and_then(|raw| codec::message_decode(raw).ok());
        let base = message.as_ref().map(|m| m.get_base_message());
        let not_found = |what: &str| -> anyhow::Error {
            GroupChatError::NotFound(format!("This message has no {what}")).into()
        };
        if !preview {
            let media = base
                .and_then(StoredMediaRef::attachment)
                .ok_or_else(|| not_found("attachment"))?;
            let bytes = self
                .fetch_media(&jid, message_id, &stored, &media, true)
                .await?;
            return Ok((bytes, media.mime));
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
                GroupChatError::FetchFailed("WhatsApp no longer serves this file".into()).into(),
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
                    .map_err(|e| GroupChatError::FetchFailed(format!("{first}; re-upload: {e}")))?;
                media
                    .download(&client, &direct_path)
                    .await
                    .map_err(|e| GroupChatError::FetchFailed(e.to_string()))?
            }
            Err(e) => {
                if !reupload {
                    self.media_misses.lock().unwrap().insert(cache);
                }
                return Err(GroupChatError::FetchFailed(e.to_string()).into());
            }
        };
        if let Some(dir) = cache.parent() {
            let _ = tokio::fs::create_dir_all(dir).await;
        }
        if let Err(e) = tokio::fs::write(&cache, &bytes).await {
            warn!("Could not cache media {message_id}: {e}");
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
            return Err(GroupChatError::FetchFailed("No preview frame".into()).into());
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
            MediaRetryResult::Success { direct_path } => Ok(direct_path),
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
    pub async fn request_group_history(
        &self,
        group_jid: &str,
        count: i32,
    ) -> Result<MessageAnchor> {
        let client = self.connected_client().await?;
        let jid = parse_group_jid(group_jid)?;
        let account_id = self.account_id();
        let chat_jid = jid.to_string();
        // Without an anchor the phone leaves the request unanswered.
        let anchor = self
            .archive
            .oldest_chat_message(&account_id, &chat_jid)?
            .ok_or(GroupChatError::NoAnchor)?;
        self.archive
            .mark_group_history_requested(&account_id, &chat_jid, now_millis())?;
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

    /// Rejects a send to a group chat this number cannot post to. The group list (and the
    /// metadata, for announcement-only groups) is fetched first when it is not cached yet.
    async fn ensure_group_send_allowed(&self, jid: &Jid) -> Result<()> {
        if !jid.is_group() {
            return Ok(());
        }
        if !self.is_connected().await {
            return Err(GroupChatError::Offline.into());
        }
        let account_id = self.account_id();
        let group = jid.to_string();
        if self
            .archive
            .group_chat_fetched_at(&account_id, &group)?
            .is_none()
            && let Err(e) = self.list_group_chats().await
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
            Some(reason) => Err(GroupChatError::SendBlocked(reason).into()),
            None => Ok(()),
        }
    }

    /// The chat-message row for an outgoing group message, stored once the send succeeds.
    fn sent_group_row(
        &self,
        client: &Client,
        jid: &Jid,
        message: &wa::Message,
        message_id: &str,
    ) -> Option<ChatMessageRow> {
        if !jid.is_group() {
            return None;
        }
        let envelope = MessageEnvelope {
            chat_jid: jid.to_string(),
            message_id: message_id.to_string(),
            sender_jid: client.pn().map(|pn| format!("{}@s.whatsapp.net", pn.user)),
            push_name: Some(client.push_name()).filter(|n| !n.trim().is_empty()),
            from_me: true,
            timestamp_ms: now_millis(),
            origin: MessageOrigin::Sent,
        };
        message_to_row(message, envelope, &mut JidResolver::new(self))
    }

    fn store_sent_row(&self, row: Option<ChatMessageRow>) {
        let Some(row) = row else { return };
        if let Err(e) = self
            .archive
            .insert_chat_messages(&self.account_id(), std::slice::from_ref(&row))
        {
            warn!("Failed to store sent group chat message: {e}");
        }
    }

    /// Stores live group messages (`origin = 'live'`); an unknown group triggers a list refresh.
    fn store_live_group_messages(self: &Arc<Self>, messages: &[wa_events::InboundMessage]) {
        let mut resolver = JidResolver::new(self);
        let rows: Vec<ChatMessageRow> = messages
            .iter()
            // Status updates arrive flagged as group messages too; only `@g.us` chats are kept.
            .filter(|m| m.info.source.is_group && m.info.source.chat.is_group())
            .filter_map(|m| {
                let source = &m.info.source;
                let envelope = MessageEnvelope {
                    chat_jid: source.chat.to_non_ad_string(),
                    message_id: m.info.id.as_str().to_string(),
                    sender_jid: Some(
                        resolver
                            .participant(&source.sender, source.sender_alt.as_ref())
                            .0,
                    ),
                    push_name: Some(m.info.push_name.to_string()).filter(|n| !n.trim().is_empty()),
                    from_me: source.is_from_me,
                    timestamp_ms: m.info.timestamp.timestamp_millis(),
                    origin: MessageOrigin::Live,
                };
                message_to_row(&m.message, envelope, &mut resolver)
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        let account_id = self.account_id();
        if let Err(e) = self.archive.insert_chat_messages(&account_id, &rows) {
            warn!("Failed to store live group chat messages: {e}");
            return;
        }
        let now = now_secs();
        let chats: HashSet<&str> = rows.iter().map(|r| r.chat_jid.as_str()).collect();
        let inserted = chats
            .into_iter()
            .filter(|jid| {
                self.archive
                    .ensure_group_chat(&account_id, jid, now)
                    .unwrap_or(false)
            })
            .count();
        if inserted > 0 {
            // Seen before it was listed.
            self.spawn_group_list_refresh();
        }
    }

    /// Stores the group conversations of a history sync (initial or on-demand). Blocking:
    /// inflates and decodes the payload. Returns how many messages were new.
    fn ingest_history_sync(
        &self,
        sync: &wa_events::LazyHistorySync,
        self_jids: &[String],
    ) -> Result<usize> {
        let account_id = self.account_id();
        let now = now_secs();
        let mut resolver = JidResolver::new(self);
        let mut stream = sync.stream();
        let mut stored = 0;
        while let Some(bytes) = stream
            .next_conversation_bytes()
            .map_err(|e| anyhow!("History sync decode failed: {e}"))?
        {
            // Skip 1:1 chats without decoding their messages.
            if let Some(id) = conversation_id(bytes).filter(|id| !id.ends_with("@g.us")) {
                debug!(
                    "History sync (type {}): skipping chat {id}",
                    sync.sync_type()
                );
                continue;
            }
            let conversation = codec::conversation_decode(bytes)
                .map_err(|e| anyhow!("History sync conversation decode failed: {e}"))?;
            if !conversation.id.ends_with("@g.us") {
                continue;
            }
            let (info, rows) = history_conversation_rows(&conversation, self_jids, &mut resolver);
            let inserted =
                self.archive
                    .ingest_group_chat_history(&account_id, &info, &rows, now)?;
            let status = conversation
                .end_of_history_transfer_type
                .map(history_status_name);
            debug!(
                "History sync (type {}) for {}: {} messages, {} new, end of transfer: {:?}",
                sync.sync_type(),
                conversation.id,
                conversation.messages.len(),
                inserted,
                status
            );
            if sync.sync_type() == wa::history_sync::HistorySyncType::ON_DEMAND as i32 {
                self.archive.record_group_history_answer(
                    &account_id,
                    &conversation.id,
                    now_millis(),
                    inserted,
                    status,
                )?;
            }
            stored += inserted;
        }
        Ok(stored)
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
        }
    }
}

/// Longest quoted-message preview stored with a reply.
const QUOTED_BODY_MAX_CHARS: usize = 200;

/// Maps a message to a chat-message row: kind, text or caption, file name, MIME type,
/// embedded JPEG thumbnail, quoted reply and the encoded message. `None` for messages a chat
/// does not show (protocol messages, bare sender-key distributions).
fn message_to_row(
    message: &wa::Message,
    envelope: MessageEnvelope,
    resolver: &mut JidResolver,
) -> Option<ChatMessageRow> {
    let base = message.get_base_message();
    if base.protocol_message.is_set() {
        return None;
    }
    let (kind, file_name, mime_type, thumbnail) = if let Some(m) = base.image_message.as_option() {
        ("image", None, m.mimetype.clone(), m.jpeg_thumbnail.clone())
    } else if let Some(m) = base.video_message.as_option() {
        ("video", None, m.mimetype.clone(), m.jpeg_thumbnail.clone())
    } else if let Some(m) = base.document_message.as_option() {
        let name = m.file_name.clone().or_else(|| m.title.clone());
        (
            "document",
            name,
            m.mimetype.clone(),
            m.jpeg_thumbnail.clone(),
        )
    } else if let Some(m) = base.audio_message.as_option() {
        ("audio", None, m.mimetype.clone(), None)
    } else if let Some(m) = base.sticker_message.as_option() {
        ("sticker", None, m.mimetype.clone(), None)
    } else if base.reaction_message.is_set() {
        ("reaction", None, None, None)
    } else if base.text_content().is_some() {
        ("text", None, None, None)
    } else if is_bare_envelope(base) {
        return None;
    } else {
        ("other", None, None, None)
    };
    let reaction = base.reaction_message.as_option();
    let body = match reaction {
        Some(r) => r.text.clone(),
        None => base
            .text_content()
            .or_else(|| base.get_caption())
            .map(str::to_string),
    };
    let mut row = envelope.into_row(kind, body.filter(|b| !b.is_empty()));
    row.file_name = file_name.filter(|n| !n.is_empty());
    row.mime_type = mime_type.filter(|m| !m.is_empty());
    row.thumbnail = thumbnail.filter(|t| !t.is_empty());
    if let Some(target) = reaction.and_then(|r| r.key.as_option()) {
        row.quoted_id = target.id.clone();
    } else if let Some(context) = message.context_info() {
        row.quoted_id = context.stanza_id.clone().filter(|id| !id.is_empty());
        row.quoted_sender = context
            .participant
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(|p| resolver.canonical(p).0);
        row.quoted_body = context.quoted_message.as_option().and_then(|quoted| {
            let quoted = quoted.get_base_message();
            quoted
                .text_content()
                .or_else(|| quoted.get_caption())
                .map(|text| truncate_chars(text, QUOTED_BODY_MAX_CHARS))
        });
    }
    row.raw = Some(codec::message_to_vec(message));
    Some(row)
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

/// A message carrying nothing but sender-key distribution / context metadata.
fn is_bare_envelope(message: &wa::Message) -> bool {
    let mut rest = message.clone();
    rest.sender_key_distribution_message = Default::default();
    rest.message_context_info = Default::default();
    codec::message_encoded_len(&rest) == 0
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

/// Group info and message rows of one history-sync group conversation.
fn history_conversation_rows(
    conversation: &wa::Conversation,
    self_jids: &[String],
    resolver: &mut JidResolver,
) -> (GroupChatHistoryInfo, Vec<ChatMessageRow>) {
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
    let info = GroupChatHistoryInfo {
        jid: conversation.id.clone(),
        subject: non_empty(&conversation.name),
        description: non_empty(&conversation.description),
        is_parent: conversation.is_parent_group.unwrap_or(false),
        parent_jid: non_empty(&conversation.parent_group_id),
        creator: non_empty(&conversation.created_by).map(|c| resolver.canonical(&c).0),
        creation_time: conversation.created_at.and_then(|t| i64::try_from(t).ok()),
        participants,
        self_role,
    };
    let rows = conversation
        .messages
        .iter()
        .filter_map(|m| m.message.as_option())
        .filter_map(|m| history_message_row(&conversation.id, m, self_jids, resolver))
        .collect();
    (info, rows)
}

fn history_message_row(
    chat_jid: &str,
    info: &wa::WebMessageInfo,
    self_jids: &[String],
    resolver: &mut JidResolver,
) -> Option<ChatMessageRow> {
    let key = info.key.as_option()?;
    let message_id = key.id.clone().filter(|id| !id.is_empty())?;
    let from_me = key.from_me.unwrap_or(false);
    let timestamp_ms = i64::try_from(info.message_timestamp?)
        .ok()?
        .checked_mul(1000)?;
    let sender_jid = if from_me {
        self_jids.first().cloned()
    } else {
        info.participant
            .as_deref()
            .or(key.participant.as_deref())
            .filter(|p| !p.is_empty())
            .map(|p| resolver.canonical(p).0)
    };
    let envelope = MessageEnvelope {
        chat_jid: chat_jid.to_string(),
        message_id,
        sender_jid,
        push_name: info.push_name.clone().filter(|n| !n.trim().is_empty()),
        from_me,
        timestamp_ms,
        origin: MessageOrigin::History,
    };
    match info.message.as_option() {
        Some(message) => message_to_row(message, envelope, resolver),
        None => info.message_stub_type.map(|stub| {
            let mut text = format!("{stub:?}").to_lowercase().replace('_', " ");
            if !info.message_stub_parameters.is_empty() {
                text = format!("{text}: {}", info.message_stub_parameters.join(", "));
            }
            envelope.into_row("system", Some(text))
        }),
    }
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
