//! Multi-account manager for handling concurrent WhatsApp numbers and sessions.

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{error, info, warn};

use crate::archive::{
    Archive, ChatDetail, ChatKind, ChatListItem, ChatMessage, FullHistorySync, GroupChatDetail,
    GroupSendBlock, HistorySyncRun, MessageAnchor, MessageTarget, PersonalChatDetail, chat_kind,
};
use crate::whatsapp::{
    ChatError, ChatReadOutcome, ConnectionStatus, DEFAULT_LINK_HISTORY_DAYS, DeleteScope,
    MAX_FULL_SYNC_DAYS, MediaQuality, MessageDeletion, WhatsAppEngine, chat_jid_from_input,
    check_editable, deletion_for_everyone,
};

/// Cached group chat metadata younger than this is served without asking WhatsApp.
const GROUP_METADATA_TTL_SECS: i64 = 600;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountSummary {
    pub account_id: String,
    pub status: ConnectionStatus,
    pub phone_number: Option<String>,
    pub push_name: Option<String>,
    pub is_active: bool,
    /// Days of history the phone is asked for when this number is linked.
    #[serde(default = "default_link_history_days")]
    pub link_history_days: u32,
    /// The history the phone is sending, or sent last (after linking or a full sync request).
    #[serde(default)]
    pub history_sync: Option<HistorySyncRun>,
}

fn default_link_history_days() -> u32 {
    DEFAULT_LINK_HISTORY_DAYS
}

/// The days of history asked for when an account's number is linked, after a change.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct LinkHistory {
    pub days: u32,
    /// The number is linked already, so the period applies when it is linked again
    /// (after a pairing reset); otherwise the next QR or pairing code carries it.
    pub linked: bool,
}

fn check_link_history_days(days: u32) -> Result<()> {
    if !(1..=MAX_FULL_SYNC_DAYS).contains(&days) {
        return Err(ChatError::Invalid(format!(
            "link_history_days must be between 1 and {MAX_FULL_SYNC_DAYS}"
        ))
        .into());
    }
    Ok(())
}

/// A failed `?refresh=1` of one account's group chat list.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatRefreshError {
    pub account_id: String,
    pub error: String,
}

/// Group chats, then personal chats, each tagged with its `kind`.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatList {
    pub chats: Vec<ChatListItem>,
    pub total: usize,
    pub refresh_errors: Vec<ChatRefreshError>,
}

pub struct AccountManager {
    base_data_dir: PathBuf,
    archive: Archive,
    accounts: Arc<RwLock<HashMap<String, Arc<WhatsAppEngine>>>>,
    active_account: Arc<RwLock<String>>,
}

impl AccountManager {
    pub async fn init(base_data_dir: PathBuf, archive: Archive) -> Result<Arc<Self>> {
        let accounts_dir = base_data_dir.join("accounts");
        std::fs::create_dir_all(&accounts_dir).with_context(|| {
            format!("Failed to create accounts directory at {:?}", accounts_dir)
        })?;

        // 1. Migrate legacy root session.db into accounts/default if needed
        let legacy_session = base_data_dir.join("session.db");
        let default_account_dir = accounts_dir.join("default");
        if legacy_session.exists() && !default_account_dir.exists() {
            info!("Migrating legacy single-account session.db to accounts/default");
            std::fs::create_dir_all(&default_account_dir)?;
            let _ = std::fs::rename(&legacy_session, default_account_dir.join("session.db"));
            let legacy_wal = base_data_dir.join("session.db-wal");
            let legacy_shm = base_data_dir.join("session.db-shm");
            if legacy_wal.exists() {
                let _ = std::fs::rename(&legacy_wal, default_account_dir.join("session.db-wal"));
            }
            if legacy_shm.exists() {
                let _ = std::fs::rename(&legacy_shm, default_account_dir.join("session.db-shm"));
            }
        }

        // Always ensure 'default' directory exists
        std::fs::create_dir_all(&default_account_dir)?;

        let manager = Arc::new(Self {
            base_data_dir,
            archive: archive.clone(),
            accounts: Arc::new(RwLock::new(HashMap::new())),
            active_account: Arc::new(RwLock::new("default".to_string())),
        });

        // 2. Discover registered accounts from database
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;

        let mut db_accounts = archive.get_managed_accounts().unwrap_or_default();

        // Initial migration only: If database has no managed_accounts, scan disk once
        if db_accounts.is_empty() {
            if let Ok(entries) = std::fs::read_dir(&accounts_dir) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        if let Some(name) = entry.file_name().to_str() {
                            let name = name.trim();
                            if !name.is_empty() && entry.path().join("session.db").exists() {
                                if !db_accounts.contains(&name.to_string()) {
                                    let _ = archive.add_managed_account(name, now);
                                    db_accounts.push(name.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }

        // Purge any residual/orphaned account directories on disk not in managed_accounts
        if let Ok(entries) = std::fs::read_dir(&accounts_dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    if let Some(name) = entry.file_name().to_str() {
                        let name = name.trim();
                        if !name.is_empty() && !db_accounts.contains(&name.to_string()) {
                            info!(
                                "Purging unmanaged account workspace on startup: {:?}",
                                entry.path()
                            );
                            let _ = std::fs::remove_dir_all(entry.path());
                        }
                    }
                }
            }
        }
        for acc_id in &db_accounts {
            if let Err(e) = manager.spawn_account_engine(&acc_id).await {
                error!("Failed to initialize WhatsApp account '{}': {}", acc_id, e);
            }
        }

        if let Some(first_acc) = db_accounts.first() {
            let mut active = manager.active_account.write().await;
            if !db_accounts.contains(&*active) {
                *active = first_acc.clone();
            }
        }

        Ok(manager)
    }

    async fn spawn_account_engine(&self, account_id: &str) -> Result<Arc<WhatsAppEngine>> {
        let account_dir = self.base_data_dir.join("accounts").join(account_id);
        std::fs::create_dir_all(&account_dir)?;
        let session_path = account_dir.join("session.db");

        info!(
            "Spawning WhatsApp engine for account '{}' at {:?}",
            account_id, session_path
        );
        let _ = self
            .archive
            .sync_account_contacts(account_id, &session_path);
        let (engine, event_rx) =
            WhatsAppEngine::new(account_id, session_path, self.archive.clone());
        let engine_clone = Arc::clone(&engine);
        let acc_name = account_id.to_string();
        tokio::spawn(async move {
            if let Err(e) = engine_clone.start(event_rx).await {
                error!("Account '{}' WhatsApp engine error: {}", acc_name, e);
            }
        });

        let mut lock = self.accounts.write().await;
        lock.insert(account_id.to_string(), Arc::clone(&engine));
        Ok(engine)
    }

    /// Wipes the account's pairing and starts a new pairing session; `link_history_days`, when
    /// given, becomes the history asked for when the number is linked again.
    pub async fn reset_account_pairing(
        &self,
        account_id: &str,
        link_history_days: Option<u32>,
    ) -> Result<Arc<WhatsAppEngine>> {
        if let Some(days) = link_history_days {
            check_link_history_days(days)?;
        }
        let clean_id = account_id.trim();
        let mut lock = self.accounts.write().await;
        if let Some(engine) = lock.remove(clean_id) {
            engine.shutdown().await;
            drop(engine);
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(150)).await;

        let account_dir = self.base_data_dir.join("accounts").join(clean_id);
        let session_path = account_dir.join("session.db");
        if session_path.exists() {
            if let Ok(conn) = rusqlite::Connection::open(&session_path) {
                let _ = conn.execute("UPDATE device SET pn = '', lid = '', push_name = ''", []);
                let _ = conn.execute("DELETE FROM sessions", []);
                let _ = conn.execute("DELETE FROM prekeys", []);
                let _ = conn.execute("DELETE FROM signed_prekeys", []);
                let _ = conn.execute("DELETE FROM sender_keys", []);
                let _ = conn.execute("DELETE FROM app_state_keys", []);
                let _ = conn.execute("DELETE FROM lid_pn_mapping", []);
            }
            let _ = std::fs::remove_file(&session_path);
            let _ = std::fs::remove_file(account_dir.join("session.db-wal"));
            let _ = std::fs::remove_file(account_dir.join("session.db-shm"));
            let _ = std::fs::remove_file(account_dir.join("qr.html"));
        }
        std::fs::create_dir_all(&account_dir)?;
        drop(lock);

        if let Some(days) = link_history_days {
            self.archive.set_link_history_days(clean_id, days)?;
        }
        info!("Reset session and pairing store for account '{}'", clean_id);
        self.spawn_account_engine(clean_id).await
    }

    /// Registers an account and starts pairing it; `link_history_days` is the history its phone
    /// is asked for when linked (a year when absent).
    pub async fn add_account(
        &self,
        account_id: &str,
        link_history_days: Option<u32>,
    ) -> Result<Arc<WhatsAppEngine>> {
        if let Some(days) = link_history_days {
            check_link_history_days(days)?;
        }
        let clean_id = account_id.trim();
        if clean_id.is_empty() {
            return Err(anyhow!("Account ID cannot be empty"));
        }
        if !clean_id
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        {
            return Err(anyhow!(
                "Account ID must be alphanumeric or contain '-' and '_'"
            ));
        }

        let lock = self.accounts.read().await;
        if lock.contains_key(clean_id) {
            return Err(anyhow!("Account '{}' already exists", clean_id));
        }
        drop(lock);

        let account_dir = self.base_data_dir.join("accounts").join(clean_id);
        let session_path = account_dir.join("session.db");
        if session_path.exists() {
            if let Ok(conn) = rusqlite::Connection::open(&session_path) {
                let _ = conn.execute("UPDATE device SET pn = '', lid = '', push_name = ''", []);
                let _ = conn.execute("DELETE FROM sessions", []);
                let _ = conn.execute("DELETE FROM prekeys", []);
                let _ = conn.execute("DELETE FROM signed_prekeys", []);
                let _ = conn.execute("DELETE FROM sender_keys", []);
                let _ = conn.execute("DELETE FROM app_state_keys", []);
                let _ = conn.execute("DELETE FROM lid_pn_mapping", []);
            }
            let _ = std::fs::remove_file(&session_path);
            let _ = std::fs::remove_file(account_dir.join("session.db-wal"));
            let _ = std::fs::remove_file(account_dir.join("session.db-shm"));
            let _ = std::fs::remove_file(account_dir.join("qr.html"));
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let _ = self.archive.add_managed_account(clean_id, now);
        if let Some(days) = link_history_days {
            self.archive.set_link_history_days(clean_id, days)?;
        }

        let engine = self.spawn_account_engine(clean_id).await?;
        info!("Added new WhatsApp account '{}'", clean_id);
        Ok(engine)
    }

    /// Sets the days of history the phone is asked for when the account's number is linked.
    /// An unlinked account's pairing session restarts so its next QR or pairing code carries
    /// the period; a linked one keeps running and uses it when it is linked again.
    pub async fn set_link_history_days(&self, account_id: &str, days: u32) -> Result<LinkHistory> {
        check_link_history_days(days)?;
        if !self.archive.set_link_history_days(account_id, days)? {
            return Err(ChatError::NotFound(format!("Account '{account_id}' not found")).into());
        }
        let engine = self.accounts.read().await.get(account_id).cloned();
        let Some(engine) = engine else {
            return Ok(LinkHistory {
                days,
                linked: false,
            });
        };
        let linked = engine.read_stored_identity().0.is_some()
            || matches!(
                engine.get_status().await,
                ConnectionStatus::Connected { .. }
            );
        if !linked {
            let removed = self.accounts.write().await.remove(account_id);
            if let Some(old) = removed {
                old.shutdown().await;
            }
            tokio::time::sleep(tokio::time::Duration::from_millis(150)).await;
            self.spawn_account_engine(account_id).await?;
            info!("Restarted pairing for account '{account_id}' to ask for {days} days of history");
        }
        Ok(LinkHistory { days, linked })
    }

    pub async fn remove_account(&self, account_id: &str) -> Result<()> {
        let clean_id = account_id.trim();
        let _ = self.archive.remove_managed_account(clean_id);

        let maybe_engine = {
            let mut lock = self.accounts.write().await;
            lock.remove(clean_id)
        };

        if let Some(engine) = maybe_engine {
            engine.shutdown().await;
            drop(engine);
        }

        let _ = self.archive.remove_managed_account(clean_id);

        let mut active = self.active_account.write().await;
        if *active == clean_id {
            let lock = self.accounts.read().await;
            *active = lock
                .keys()
                .next()
                .cloned()
                .unwrap_or_else(|| "default".to_string());
        }

        tokio::time::sleep(tokio::time::Duration::from_millis(250)).await;

        let account_dir = self.base_data_dir.join("accounts").join(clean_id);
        if account_dir.exists() {
            let session_path = account_dir.join("session.db");
            if session_path.exists() {
                if let Ok(conn) = rusqlite::Connection::open(&session_path) {
                    let _ = conn.execute_batch(
                        "
                        DELETE FROM device;
                        DELETE FROM identities;
                        DELETE FROM sessions;
                        DELETE FROM prekeys;
                        DELETE FROM sender_keys;
                        DELETE FROM signed_prekeys;
                    ",
                    );
                    drop(conn);
                }
            }
            for i in 1..=6 {
                tokio::time::sleep(tokio::time::Duration::from_millis(250)).await;
                if let Err(e) = std::fs::remove_dir_all(&account_dir) {
                    if i == 6 {
                        warn!(
                            "Could not completely remove account workspace directory {:?}: {}",
                            account_dir, e
                        );
                    }
                } else {
                    info!(
                        "Successfully removed account directory workspace {:?}",
                        account_dir
                    );
                    break;
                }
            }
        }

        info!("Removed WhatsApp account '{}'", clean_id);
        Ok(())
    }

    pub async fn rename_account(&self, old_id: &str, new_id: &str) -> Result<()> {
        let old_clean = old_id.trim();
        let new_clean = new_id.trim();

        if new_clean.is_empty() {
            return Err(anyhow!("New account ID cannot be empty"));
        }
        if !new_clean
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        {
            return Err(anyhow!(
                "Account ID must be alphanumeric or contain '-' and '_'"
            ));
        }
        if old_clean == new_clean {
            return Ok(());
        }

        let mut lock = self.accounts.write().await;
        if lock.contains_key(new_clean) {
            return Err(anyhow!("Account '{}' already exists", new_clean));
        }

        let engine = lock
            .remove(old_clean)
            .ok_or_else(|| anyhow!("Account '{}' not found", old_clean))?;

        self.archive.rename_managed_account(old_clean, new_clean)?;
        engine.set_account_id(new_clean);

        let old_dir = self.base_data_dir.join("accounts").join(old_clean);
        let new_dir = self.base_data_dir.join("accounts").join(new_clean);
        if old_dir.exists() && !new_dir.exists() {
            let _ = std::fs::rename(&old_dir, &new_dir);
        }

        lock.insert(new_clean.to_string(), engine);
        drop(lock);

        let mut active = self.active_account.write().await;
        if *active == old_clean {
            *active = new_clean.to_string();
        }

        info!(
            "Renamed WhatsApp account '{}' to '{}'",
            old_clean, new_clean
        );
        Ok(())
    }

    pub async fn set_active_account(&self, account_id: &str) -> Result<()> {
        let clean_id = account_id.trim();
        let lock = self.accounts.read().await;
        if !lock.contains_key(clean_id) {
            return Err(anyhow!(
                "Account '{}' not found. Available accounts: {:?}",
                clean_id,
                lock.keys().collect::<Vec<_>>()
            ));
        }
        drop(lock);

        let mut active = self.active_account.write().await;
        *active = clean_id.to_string();
        info!("Switched active WhatsApp account to '{}'", clean_id);
        Ok(())
    }

    pub fn base_data_dir(&self) -> &Path {
        &self.base_data_dir
    }

    pub async fn get_active_account_id(&self) -> String {
        self.active_account.read().await.clone()
    }

    pub async fn get_account(&self, account_id: Option<&str>) -> Result<Arc<WhatsAppEngine>> {
        let target_id = match account_id {
            Some(id) if !id.trim().is_empty() => id.trim().to_string(),
            _ => self.get_active_account_id().await,
        };

        let lock = self.accounts.read().await;
        match lock.get(&target_id) {
            Some(engine) => Ok(Arc::clone(engine)),
            None => Err(anyhow!(
                "Account '{}' not found. Use 'whatsapp_list_accounts' to see configured accounts or 'whatsapp_add_account' to create it.",
                target_id
            )),
        }
    }

    pub async fn list_accounts(&self) -> Vec<AccountSummary> {
        let active_id = self.get_active_account_id().await;
        // Auto-heal: Ensure all registered accounts in managed_accounts are active in memory
        let db_accs = self.archive.get_managed_accounts().unwrap_or_default();
        let mut missing = Vec::new();
        let mut deleted = Vec::new();
        {
            let lock = self.accounts.read().await;
            for acc_id in &db_accs {
                if !lock.contains_key(acc_id) {
                    missing.push(acc_id.clone());
                }
            }
            for id in lock.keys() {
                if !db_accs.contains(id) {
                    deleted.push(id.clone());
                }
            }
        }
        for acc_id in missing {
            let _ = self.spawn_account_engine(&acc_id).await;
        }
        if !deleted.is_empty() {
            let mut lock = self.accounts.write().await;
            for id in deleted {
                if let Some(engine) = lock.remove(&id) {
                    engine.shutdown().await;
                }
            }
        }

        let lock = self.accounts.read().await;

        let mut summaries = Vec::new();
        for (id, engine) in lock.iter() {
            if !db_accs.contains(id) {
                continue;
            }
            let status = engine.get_status().await;
            let (stored_phone, stored_name) = engine.read_stored_identity();
            let (phone, name) = match &status {
                ConnectionStatus::Connected {
                    phone_number,
                    push_name,
                } => (
                    phone_number.clone().or(stored_phone),
                    push_name.clone().or(stored_name),
                ),
                _ => (stored_phone, stored_name),
            };
            summaries.push(AccountSummary {
                account_id: id.clone(),
                status,
                phone_number: phone,
                push_name: name,
                is_active: *id == active_id,
                link_history_days: self
                    .archive
                    .link_history_days(id)
                    .ok()
                    .flatten()
                    .unwrap_or(DEFAULT_LINK_HISTORY_DAYS),
                history_sync: self.archive.history_sync_run(id, now_ms()).ok().flatten(),
            });
        }

        summaries.sort_by(|a, b| a.account_id.cmp(&b.account_id));
        summaries
    }

    pub async fn sync_account_contacts(&self, account_id: Option<&str>) -> Result<usize> {
        let target_id = match account_id {
            Some(id) if !id.trim().is_empty() && id != "all" => id.trim().to_string(),
            _ => self.get_active_account_id().await,
        };

        let engine = self.get_account(Some(&target_id)).await?;
        let count = self
            .archive
            .sync_account_contacts(&target_id, engine.session_db_path())?;
        Ok(count)
    }

    pub async fn sync_all_contacts(&self) -> Result<usize> {
        let lock = self.accounts.read().await;
        let mut total = 0;
        for (acc_id, engine) in lock.iter() {
            let count = self
                .archive
                .sync_account_contacts(acc_id, engine.session_db_path())?;
            total += count;
        }
        Ok(total)
    }

    pub async fn get_contact_avatar_url(&self, jid_str: &str) -> Result<Option<String>> {
        if let Ok(Some(cached_url)) = self.archive.get_contact_avatar(jid_str) {
            return Ok(Some(cached_url));
        }

        let active_id = self.get_active_account_id().await;
        if let Ok(engine) = self.get_account(Some(&active_id)).await {
            if let Ok(Some(url)) = engine.get_contact_avatar_url(jid_str).await {
                return Ok(Some(url));
            }
        }

        let lock = self.accounts.read().await;
        for (acc_id, engine) in lock.iter() {
            if *acc_id == active_id {
                continue;
            }
            if let Ok(Some(url)) = engine.get_contact_avatar_url(jid_str).await {
                return Ok(Some(url));
            }
        }

        Ok(None)
    }

    /// The canonical chat JID `raw` names (a chat JID or a phone number): a LID becomes the
    /// phone-number JID when the account knows it. `None` when `raw` names no chat.
    pub async fn resolve_chat_jid(&self, account_id: &str, raw: &str) -> Option<String> {
        let jid = chat_jid_from_input(raw)?;
        if jid.ends_with("@lid")
            && let Ok(engine) = self.get_account(Some(account_id)).await
            && let Some((pn, _)) = engine.resolve_contact_identity(&jid)
        {
            return Some(pn);
        }
        Some(jid)
    }

    /// Stored chats of one account (`None` / `"all"` = every account): group chats, then
    /// personal chats, or only the given `kind`. With `refresh`, each selected connected
    /// account lists its groups from WhatsApp first; disconnected accounts are served from the
    /// cache.
    pub async fn list_chats(
        &self,
        account_id: Option<&str>,
        kind: Option<ChatKind>,
        query: Option<&str>,
        refresh: bool,
    ) -> Result<ChatList> {
        let account = account_id
            .map(str::trim)
            .filter(|a| !a.is_empty() && *a != "all");
        let mut refresh_errors = Vec::new();
        let mut chats = Vec::new();
        if kind != Some(ChatKind::Personal) {
            if refresh {
                let targets = match account {
                    Some(a) => vec![a.to_string()],
                    None => self.archive.get_managed_accounts()?,
                };
                for id in targets {
                    let Ok(engine) = self.get_account(Some(&id)).await else {
                        continue;
                    };
                    if !engine.is_connected().await {
                        continue;
                    }
                    if let Err(e) = engine.refresh_group_chats().await {
                        refresh_errors.push(ChatRefreshError {
                            account_id: id,
                            error: e.to_string(),
                        });
                    }
                }
            }
            let groups = self.archive.group_chats(account, query)?;
            chats.extend(groups.into_iter().map(ChatListItem::Group));
        }
        if kind != Some(ChatKind::Group) {
            let personal = self.archive.personal_chats(account, query)?;
            chats.extend(personal.into_iter().map(ChatListItem::Personal));
        }
        Ok(ChatList {
            total: chats.len(),
            chats,
            refresh_errors,
        })
    }

    /// A group or personal chat's detail, see [`Self::group_chat_detail`] and
    /// [`Self::personal_chat_detail`].
    pub async fn chat_detail(
        &self,
        account_id: &str,
        jid: &str,
        refresh: bool,
    ) -> Result<ChatDetail> {
        Ok(match chat_kind(jid) {
            Some(ChatKind::Personal) => {
                ChatDetail::Personal(Box::new(self.personal_chat_detail(account_id, jid).await?))
            }
            _ => ChatDetail::Group(Box::new(
                self.group_chat_detail(account_id, jid, refresh).await?,
            )),
        })
    }

    /// A personal chat with its contact details. A chat with no stored message yet is
    /// returned empty; this number's own JID and unknown accounts are not found.
    pub async fn personal_chat_detail(
        &self,
        account_id: &str,
        jid: &str,
    ) -> Result<PersonalChatDetail> {
        let not_found =
            || ChatError::NotFound(format!("Chat '{jid}' not found for account '{account_id}'"));
        if chat_kind(jid) != Some(ChatKind::Personal)
            || !self
                .archive
                .get_managed_accounts()?
                .iter()
                .any(|a| a == account_id)
        {
            return Err(not_found().into());
        }
        let engine = self.get_account(Some(account_id)).await.ok();
        let connected = match &engine {
            Some(engine) => {
                if engine.self_jids().await.iter().any(|s| s == jid) {
                    return Err(not_found().into());
                }
                engine.is_connected().await
            }
            None => false,
        };
        let mut detail = self.archive.get_personal_chat_detail(account_id, jid)?;
        detail.connected = connected;
        detail.send_block_reason = (!connected).then_some("offline");
        Ok(detail)
    }

    /// A group chat with metadata and members. Metadata is fetched from WhatsApp when the
    /// account is connected and the cache is missing, stale (older than 10 minutes) or
    /// `refresh` is set; otherwise the cache is served.
    pub async fn group_chat_detail(
        &self,
        account_id: &str,
        jid: &str,
        refresh: bool,
    ) -> Result<GroupChatDetail> {
        let not_found = || {
            ChatError::NotFound(format!(
                "Group chat '{jid}' not found for account '{account_id}'"
            ))
        };
        if !jid.ends_with("@g.us") {
            return Err(not_found().into());
        }
        let engine = self.get_account(Some(account_id)).await.ok();
        let connected = match &engine {
            Some(engine) => engine.is_connected().await,
            None => false,
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let stale = match self.archive.group_chat_fetched_at(account_id, jid)? {
            Some(Some(fetched_at)) => now - fetched_at >= GROUP_METADATA_TTL_SECS,
            _ => true,
        };
        // A group this number left cannot be fetched; only an explicit refresh tries.
        let left = self.archive.group_send_block(account_id, jid)? == Some(GroupSendBlock::Left);
        let mut fetch_error = None;
        if let Some(engine) = engine
            .as_ref()
            .filter(|_| connected && (refresh || (stale && !left)))
            && let Err(e) = engine.fetch_group_metadata(jid).await
        {
            fetch_error = Some(e.to_string());
        }
        let self_jids = match &engine {
            Some(engine) => engine.self_jids().await,
            None => Vec::new(),
        };
        let Some(mut detail) = self
            .archive
            .get_group_chat_detail(account_id, jid, &self_jids)?
        else {
            return Err(match fetch_error {
                Some(error) => ChatError::FetchFailed(error),
                None => not_found(),
            }
            .into());
        };
        detail.connected = connected;
        detail.send_block_reason = if connected {
            self.archive
                .group_send_block(account_id, jid)?
                .map(GroupSendBlock::as_str)
        } else {
            Some("offline")
        };
        detail.fetch_error = fetch_error;
        Ok(detail)
    }

    /// The running engine of a managed account; a managed account without one counts as
    /// offline, any other account is not found.
    async fn chat_engine(&self, account_id: &str) -> Result<Arc<WhatsAppEngine>> {
        match self.get_account(Some(account_id)).await {
            Ok(engine) => Ok(engine),
            Err(e) => {
                let managed = self.archive.get_managed_accounts()?;
                Err(if managed.iter().any(|a| a == account_id) {
                    ChatError::Offline
                } else {
                    ChatError::NotFound(e.to_string())
                }
                .into())
            }
        }
    }

    /// Asks the account's primary phone for older history of a chat, anchored on the oldest
    /// stored message.
    pub async fn request_chat_history(
        &self,
        account_id: &str,
        jid: &str,
        count: i32,
    ) -> Result<MessageAnchor> {
        self.chat_engine(account_id)
            .await?
            .request_chat_history(jid, count)
            .await
    }

    /// Asks the account's primary phone for a full history sync (see
    /// [`WhatsAppEngine::request_full_history_sync`]).
    pub async fn request_full_history_sync(
        &self,
        account_id: &str,
        from: Option<u64>,
        days: Option<u32>,
    ) -> Result<FullHistorySync> {
        self.chat_engine(account_id)
            .await?
            .request_full_history_sync(from, days)
            .await
    }

    /// Fails with [`ChatError::NotFound`] when the account is not managed.
    fn check_managed(&self, account_id: &str) -> Result<()> {
        if !self
            .archive
            .get_managed_accounts()?
            .iter()
            .any(|a| a == account_id)
        {
            return Err(ChatError::NotFound(format!("Account '{account_id}' not found")).into());
        }
        Ok(())
    }

    /// The account's latest full history sync request; readable while it is offline.
    pub fn latest_full_history_sync(&self, account_id: &str) -> Result<Option<FullHistorySync>> {
        self.check_managed(account_id)?;
        self.archive.latest_full_history_sync(account_id, now_ms())
    }

    /// The history the account's phone is sending, or sent last; readable while it is offline.
    pub fn history_sync_run(&self, account_id: &str) -> Result<Option<HistorySyncRun>> {
        self.check_managed(account_id)?;
        self.archive.history_sync_run(account_id, now_ms())
    }

    /// Marks a stored chat read (sending read receipts) or, with `read` false, unread, on every
    /// device of the account. See [`WhatsAppEngine::mark_chat_read`].
    pub async fn mark_chat_read(
        &self,
        account_id: &str,
        jid: &str,
        read: bool,
    ) -> Result<ChatReadOutcome> {
        self.chat_engine(account_id)
            .await?
            .mark_chat_read(jid, read)
            .await
    }

    /// Applies a chat setting change (`archive`, `unarchive`, `pin`, `unpin`, `mute`, `unmute`,
    /// or `set_disappearing`) through the account's connected engine.
    pub async fn apply_chat_setting(
        &self,
        account_id: &str,
        jid: &str,
        action: crate::whatsapp::ChatSettingAction,
        duration_seconds: Option<u64>,
    ) -> Result<()> {
        self.chat_engine(account_id)
            .await?
            .apply_chat_setting(jid, action, duration_seconds)
            .await
    }

    /// Adds, replaces, or removes (`emoji == ""`) this account's reaction on a stored message.
    pub async fn react_chat_message(
        &self,
        account_id: &str,
        jid: &str,
        message_id: &str,
        emoji: &str,
    ) -> Result<()> {
        let target = self.message_target(account_id, jid, message_id)?;
        self.chat_engine(account_id)
            .await?
            .react_message(&target, emoji)
            .await
    }

    /// Stars or unstars a stored message across linked devices.
    pub async fn star_chat_message(
        &self,
        account_id: &str,
        jid: &str,
        message_id: &str,
        starred: bool,
    ) -> Result<()> {
        let target = self.message_target(account_id, jid, message_id)?;
        self.chat_engine(account_id)
            .await?
            .star_message(&target, starred)
            .await
    }

    /// Pins a stored message in its chat for a supported WhatsApp duration.
    pub async fn pin_chat_message(
        &self,
        account_id: &str,
        jid: &str,
        message_id: &str,
        duration_seconds: Option<u64>,
    ) -> Result<u64> {
        let target = self.message_target(account_id, jid, message_id)?;
        self.chat_engine(account_id)
            .await?
            .pin_message(&target, duration_seconds)
            .await
    }

    /// Unpins a stored message in its chat.
    pub async fn unpin_chat_message(
        &self,
        account_id: &str,
        jid: &str,
        message_id: &str,
    ) -> Result<()> {
        let target = self.message_target(account_id, jid, message_id)?;
        self.chat_engine(account_id)
            .await?
            .unpin_message(&target)
            .await
    }

    /// Applies one membership change on a real WhatsApp `@g.us` group chat.
    pub async fn manage_group_members(
        &self,
        account_id: &str,
        group_jid: &str,
        action: crate::whatsapp::GroupMemberAction,
        member_ids: &[String],
    ) -> Result<Vec<crate::whatsapp::GroupMemberOutcome>> {
        self.chat_engine(account_id)
            .await?
            .manage_group_members(group_jid, action, member_ids)
            .await
    }

    /// Reads the own-account profile summary (name, About if known, photo status).
    pub async fn get_profile(
        &self,
        account_id: Option<&str>,
    ) -> Result<crate::whatsapp::ProfileSummary> {
        let engine = self.get_account(account_id).await?;
        engine.get_profile().await
    }

    /// Updates the linked account's display name.
    pub async fn set_profile_name(
        &self,
        account_id: Option<&str>,
        name: &str,
    ) -> Result<crate::whatsapp::ProfileSummary> {
        let engine = self.get_account(account_id).await?;
        engine.set_profile_name(name).await
    }

    /// Updates the linked account's About/status text.
    pub async fn set_profile_about(
        &self,
        account_id: Option<&str>,
        text: &str,
    ) -> Result<crate::whatsapp::ProfileSummary> {
        let engine = self.get_account(account_id).await?;
        engine.set_profile_about(text).await
    }

    /// Uploads a new profile photo (JPEG bytes) for the linked account.
    pub async fn set_profile_photo(
        &self,
        account_id: Option<&str>,
        bytes: Vec<u8>,
    ) -> Result<crate::whatsapp::ProfileSummary> {
        let engine = self.get_account(account_id).await?;
        engine.set_profile_photo(bytes).await
    }

    /// Removes the linked account's profile photo.
    pub async fn remove_profile_photo(
        &self,
        account_id: Option<&str>,
    ) -> Result<crate::whatsapp::ProfileSummary> {
        let engine = self.get_account(account_id).await?;
        engine.remove_profile_photo().await
    }

    /// Deletes a stored message for everyone or for this number (see
    /// [`WhatsAppEngine::delete_message_for_everyone`] and
    /// [`WhatsAppEngine::delete_message_for_me`]). WhatsApp's rules are checked first: an
    /// unknown message is not found, and one this number may not delete for everyone, or no
    /// longer may, is refused; only then is the account needed online.
    pub async fn delete_chat_message(
        &self,
        account_id: &str,
        jid: &str,
        message_id: &str,
        scope: DeleteScope,
    ) -> Result<MessageDeletion> {
        let target = self.message_target(account_id, jid, message_id)?;
        Ok(match scope {
            DeleteScope::Everyone => {
                let deletion = deletion_for_everyone(&target, now_ms())?;
                let message = self
                    .chat_engine(account_id)
                    .await?
                    .delete_message_for_everyone(&target, deletion)
                    .await?;
                MessageDeletion::Everyone {
                    message: Box::new(message),
                }
            }
            DeleteScope::Me => {
                let removed = self
                    .chat_engine(account_id)
                    .await?
                    .delete_message_for_me(&target)
                    .await?;
                MessageDeletion::Me { removed }
            }
        })
    }

    /// Replaces the text or caption of an own stored message with `text` (trimmed, not
    /// empty), see [`WhatsAppEngine::edit_message`]. WhatsApp's rules are checked before the
    /// account is needed online. Returns the message as it shows now.
    pub async fn edit_chat_message(
        &self,
        account_id: &str,
        jid: &str,
        message_id: &str,
        text: &str,
    ) -> Result<ChatMessage> {
        let text = text.trim();
        if text.is_empty() {
            return Err(ChatError::Invalid("The new text can't be empty".into()).into());
        }
        let target = self.message_target(account_id, jid, message_id)?;
        check_editable(&target, now_ms())?;
        self.chat_engine(account_id)
            .await?
            .edit_message(&target, text)
            .await
    }

    /// The stored message `message_id` of a chat, or [`ChatError::NotFound`].
    fn message_target(
        &self,
        account_id: &str,
        jid: &str,
        message_id: &str,
    ) -> Result<MessageTarget> {
        self.archive
            .message_target(account_id, jid, message_id)?
            .ok_or_else(|| ChatError::NotFound("Message not found".into()).into())
    }

    /// Avatar URL of a chat: the cached one (`wa_group_chats` for a group, the contact for a
    /// person) unless `refresh`, else a lookup through the account while it is connected
    /// (cached when found). CDN URLs expire, so callers refresh when a cached one stops loading.
    pub async fn chat_avatar_url(
        &self,
        account_id: &str,
        jid: &str,
        refresh: bool,
    ) -> Result<Option<String>> {
        let group = chat_kind(jid) == Some(ChatKind::Group);
        if !refresh {
            let cached = if group {
                self.archive.group_chat_avatar(account_id, jid)?
            } else {
                self.archive.get_contact_avatar(jid)?
            };
            if cached.is_some() {
                return Ok(cached);
            }
        }
        let Ok(engine) = self.get_account(Some(account_id)).await else {
            return Ok(None);
        };
        if !engine.is_connected().await {
            return Ok(None);
        }
        // A person's avatar is cached on the contact by the lookup itself.
        let url = engine.get_contact_avatar_url(jid).await?;
        if group && let Some(url) = &url {
            self.archive.set_group_chat_avatar(account_id, jid, url)?;
        }
        Ok(url)
    }

    /// A stored message's attachment or preview picture, through the account's engine (cached
    /// downloads are served while it is offline). No running engine counts as offline.
    pub async fn chat_media(
        &self,
        account_id: &str,
        jid: &str,
        message_id: &str,
        preview: bool,
        quality: MediaQuality,
    ) -> Result<(Vec<u8>, String)> {
        let engine = self
            .get_account(Some(account_id))
            .await
            .map_err(|_| ChatError::Offline)?;
        engine.chat_media(jid, message_id, preview, quality).await
    }

    pub async fn shutdown_all(&self) {
        let mut lock = self.accounts.write().await;
        for (id, engine) in lock.drain() {
            info!(
                "Gracefully shutting down WhatsApp engine for account '{}'...",
                id
            );
            engine.shutdown().await;
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
