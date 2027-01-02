//! Multi-account manager for handling concurrent WhatsApp numbers and sessions.

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;
use tracing::{error, info, warn};

use crate::archive::{
    Archive, ChatDetail, ChatKind, ChatListItem, ChatMessage, FullHistorySync, GroupChatDetail,
    GroupSendBlock, HistorySyncRun, MessageAnchor, MessageTarget, PersonalChatDetail, chat_kind,
};
use crate::whatsapp::{
    ChatError, ChatReadOutcome, ConnectionStatus, DEFAULT_LINK_HISTORY_DAYS, DeleteScope,
    HeldHistory, MAX_FULL_SYNC_DAYS, MediaQuality, MessageDeletion, WhatsAppEngine,
    chat_jid_from_input, check_editable, deletion_for_everyone, device_phone, linked_device,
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

/// Whether two account IDs differ at most in upper and lower case. They are one folder on
/// Windows, and on macOS by default.
fn same_id(a: &str, b: &str) -> bool {
    let fold = |id: &str| id.to_uppercase().to_lowercase();
    fold(a) == fold(b)
}

/// Whether both paths exist and name one folder.
fn same_folder(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    let identity = |path: &Path| {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).map(|m| (m.dev(), m.ino()))
    };
    // The path as stored on disk, whatever case it was asked for in.
    #[cfg(not(unix))]
    let identity = |path: &Path| path.canonicalize();
    matches!((identity(a), identity(b)), (Ok(a), Ok(b)) if a == b)
}

/// Moves an account folder, if there is one. Windows refuses while a file in it is open, which
/// a task of the stopped engine, a virus scanner or an indexer can cause for a moment: tries
/// `attempts` times, 0.1 seconds apart.
async fn move_folder(from: &Path, to: &Path, mut attempts: u32) -> std::io::Result<()> {
    if !from.exists() {
        return Ok(());
    }
    loop {
        match std::fs::rename(from, to) {
            Err(_) if attempts > 1 => attempts -= 1,
            result => return result,
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    }
}

/// Attempts to move a folder that an account needs right now.
const MOVE_ATTEMPTS: u32 = 20;

/// How long a rename waits for history that is being downloaded or stored.
const HISTORY_WAIT: Duration = Duration::from_secs(10);

/// Marks the folder of a kept login that may be more than one account's, see
/// [`AccountManager::login_of`].
const UNCLEAR_OWNER: &str = "unclear-owner";

/// A login in a folder that belongs to no registered account.
struct KeptLogin {
    folder: PathBuf,
    /// See [`linked_device`].
    device: rusqlite::Result<String>,
}

impl KeptLogin {
    /// Whether it can be the login of an account whose messages were sent from `numbers`.
    fn fits(&self, numbers: &[String]) -> bool {
        match &self.device {
            Ok(device) => numbers.is_empty() || numbers.iter().any(|n| n == device_phone(device)),
            Err(_) => true,
        }
    }
}

/// What a registered account has to start with, see [`AccountManager::login_of`].
enum Login {
    /// Its own folder, linked or not.
    Own,
    /// The login in this folder, which belongs to no account.
    Kept(PathBuf),
    /// It must not start, for this reason.
    Blocked(String),
}

/// An account folder as messages name it.
fn folder_label(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default();
    format!("accounts/{}", name.to_string_lossy())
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

        manager.purge_unmanaged_folders(&db_accounts)?;
        {
            let mut accounts = manager.accounts.write().await;
            manager
                .start_missing(&mut accounts, &db_accounts, MOVE_ATTEMPTS)
                .await;
        }
        manager.log_kept_logins(&db_accounts)?;

        if let Some(first_acc) = db_accounts.first() {
            let mut active = manager.active_account.write().await;
            if !db_accounts.contains(&*active) {
                *active = first_acc.clone();
            }
        }

        Ok(manager)
    }

    fn account_folder(&self, account_id: &str) -> PathBuf {
        self.base_data_dir.join("accounts").join(account_id)
    }

    /// The registered accounts whose folder is `account_id`'s, in the order they were added,
    /// `account_id` included. More than one only for IDs that differ in case, which older
    /// versions accepted, on a file system that ignores case. The first one runs the login.
    fn accounts_sharing_folder<'a>(
        &self,
        registered: &'a [String],
        account_id: &str,
    ) -> Vec<&'a String> {
        let folder = self.account_folder(account_id);
        registered
            .iter()
            .filter(|id| *id == account_id || same_folder(&self.account_folder(id), &folder))
            .collect()
    }

    /// Refuses to re-pair or rename an account whose login another account uses too.
    fn check_own_folder(&self, registered: &[String], account_id: &str) -> Result<()> {
        let sharing = self.accounts_sharing_folder(registered, account_id);
        if let Some(other) = sharing.into_iter().find(|id| *id != account_id) {
            return Err(anyhow!(
                "Accounts '{account_id}' and '{other}' share one login, because their IDs differ only in upper and lower case. Remove one of them first; the other keeps the login."
            ));
        }
        Ok(())
    }

    /// Refuses a new ID that is taken, or that differs only in case from one of `accounts`.
    fn check_id_free<'a>(
        &self,
        new_id: &str,
        mut accounts: impl Iterator<Item = &'a String>,
    ) -> Result<()> {
        let folder = self.account_folder(new_id);
        match accounts
            .find(|id| same_id(id, new_id) || same_folder(&self.account_folder(id), &folder))
        {
            None => Ok(()),
            Some(id) if id == new_id => Err(anyhow!("Account '{new_id}' already exists")),
            Some(id) => Err(anyhow!(
                "Account '{id}' already exists, and '{new_id}' differs from it only in upper and lower case. Choose another ID."
            )),
        }
    }

    fn session_path(&self, account_id: &str) -> PathBuf {
        self.account_folder(account_id).join("session.db")
    }

    /// Gives the account a session file, empty if it has none. An account without one has lost
    /// its login or never had a session (see [`Self::login_of`]).
    fn ensure_session_file(&self, account_id: &str) -> Result<PathBuf> {
        std::fs::create_dir_all(self.account_folder(account_id))?;
        let session_path = self.session_path(account_id);
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&session_path)?;
        Ok(session_path)
    }

    /// The first of `accounts` whose session holds the login of `device`.
    fn account_using<'a>(
        &self,
        mut accounts: impl Iterator<Item = &'a String>,
        device: &str,
    ) -> Option<&'a String> {
        accounts.find(
            |id| matches!(linked_device(&self.session_path(id)), Ok(Some(used)) if used == device),
        )
    }

    /// The folders in `accounts/` that belong to no registered account.
    fn unmanaged_folders(&self, registered: &[String]) -> Result<Vec<PathBuf>> {
        let mut folders = Vec::new();
        for entry in std::fs::read_dir(self.base_data_dir.join("accounts"))?.flatten() {
            let folder = entry.path();
            let managed = registered.iter().any(|id| {
                entry.file_name() == id.as_str() || same_folder(&self.account_folder(id), &folder)
            });
            if !managed && folder.is_dir() {
                folders.push(folder);
            }
        }
        Ok(folders)
    }

    /// Deletes the folders that belong to no account, except those with a login: a rename that
    /// did not finish leaves the account's only login in one.
    fn purge_unmanaged_folders(&self, registered: &[String]) -> Result<()> {
        for folder in self.unmanaged_folders(registered)? {
            if matches!(linked_device(&folder.join("session.db")), Ok(None)) {
                info!(
                    "Purging unmanaged account workspace on startup: {:?}",
                    folder
                );
                let _ = std::fs::remove_dir_all(&folder);
            }
        }
        Ok(())
    }

    fn kept_logins(&self, registered: &[String]) -> Result<Vec<KeptLogin>> {
        let folders = self.unmanaged_folders(registered)?;
        Ok(folders
            .into_iter()
            .filter_map(|folder| {
                let device = linked_device(&folder.join("session.db")).transpose()?;
                Some(KeptLogin { folder, device })
            })
            .collect())
    }

    fn log_kept_logins(&self, registered: &[String]) -> Result<()> {
        for KeptLogin { folder, device } in self.kept_logins(registered)? {
            match device {
                Err(e) => warn!(
                    "Kept {folder:?}, which belongs to no account: its session can't be read ({e})"
                ),
                Ok(device) => match self.account_using(registered.iter(), &device) {
                    Some(id) => warn!(
                        "Kept {folder:?}: it holds a copy of the login that account '{id}' uses, so it can't be added as an account. Delete the folder if you don't need the copy."
                    ),
                    None => warn!(
                        "Kept {folder:?}: it holds a WhatsApp login but belongs to no account. Add an account with the folder's name to use it, or delete the folder."
                    ),
                },
            }
        }
        Ok(())
    }

    /// Finds the login a registered account starts with. Two clients on one login break it, so
    /// of accounts with the same login only the first may start.
    ///
    /// An account without a session file whose login may be in a folder that belongs to no
    /// account (see [`Self::purge_unmanaged_folders`]) must not start on a new session, which
    /// would hide that login for good. It gets the login back when that is unambiguous: no other
    /// login fits the account, and the login can't be another account's. A login whose owner was
    /// unclear once stays so until stored messages name it: that a possible owner was linked
    /// again or removed since does not make it the other account's.
    fn login_of(&self, registered: &[String], account_id: &str) -> Result<Login> {
        let sharing = self.accounts_sharing_folder(registered, account_id);
        if let Some(first) = sharing.first().filter(|id| **id != account_id) {
            return Ok(Login::Blocked(format!(
                "Shares its login with '{first}', because the two IDs differ only in upper and lower case. Remove one of them; the other keeps the login."
            )));
        }
        let session_path = self.session_path(account_id);
        if session_path.exists() {
            let earlier = registered.iter().take_while(|id| *id != account_id);
            let device = linked_device(&session_path).ok().flatten();
            return Ok(
                match device.and_then(|device| self.account_using(earlier, &device)) {
                    Some(first) => Login::Blocked(format!(
                        "Has a copy of the login that account '{first}' uses, and one login can't run twice. Remove one of the two accounts, or reset the pairing of this one to link it again."
                    )),
                    None => Login::Own,
                },
            );
        }

        let numbers = self.archive.own_numbers(account_id)?;
        let mut fitting = self.kept_logins(registered)?;
        fitting.retain(|login| {
            login.fits(&numbers)
                && !matches!(&login.device, Ok(device) if self.account_using(registered.iter(), device).is_some())
        });
        if fitting.is_empty() {
            return Ok(Login::Own);
        }
        if let [
            KeptLogin {
                folder,
                device: Ok(device),
            },
        ] = fitting.as_slice()
        {
            let phone = device_phone(device);
            let known = numbers.iter().any(|n| n == phone);
            let mut certain = known || !folder.join(UNCLEAR_OWNER).exists();
            for other in registered.iter().filter(|id| !sharing.contains(id)) {
                let maybe_theirs = match linked_device(&self.session_path(other)) {
                    Ok(Some(linked)) => !known && device_phone(&linked) == phone,
                    _ => {
                        let theirs = self.archive.own_numbers(other)?;
                        let lost = theirs.is_empty() && !self.session_path(other).exists();
                        theirs.iter().any(|n| n == phone) || (lost && !known)
                    }
                };
                certain &= !maybe_theirs;
            }
            if certain {
                return Ok(Login::Kept(folder.clone()));
            }
        }
        // In full, because the user has to find them.
        let full_path = |folder: &Path| {
            std::path::absolute(folder)
                .unwrap_or_else(|_| folder.to_path_buf())
                .display()
                .to_string()
        };
        let mut folders = Vec::new();
        for KeptLogin { folder, device } in &fitting {
            let _ = std::fs::write(folder.join(UNCLEAR_OWNER), "");
            let number = match device {
                Ok(device) => format!("number +{}", device_phone(device)),
                Err(_) => "its number can't be read".to_string(),
            };
            folders.push(format!("{} ({number})", full_path(folder)));
        }
        Ok(Login::Blocked(format!(
            "Its login may be in {}, but it is not certain which login belongs to which account. To use one, rename its folder to {}. To link the number again instead, reset the pairing for a new QR code; no folder is deleted.",
            folders.join(" or "),
            full_path(&self.account_folder(account_id))
        )))
    }

    /// Starts a registered account's engine and puts it in `accounts`. An account that must not
    /// start (see [`Self::login_of`]) gets an engine that only says why. A login in another
    /// folder is moved back first, in up to `move_attempts`.
    async fn spawn_account_engine(
        &self,
        accounts: &mut HashMap<String, Arc<WhatsAppEngine>>,
        account_id: &str,
        move_attempts: u32,
    ) -> Result<Arc<WhatsAppEngine>> {
        let registered = self.archive.get_managed_accounts()?;
        let blocked = match self.login_of(&registered, account_id)? {
            Login::Own => None,
            Login::Blocked(reason) => Some(reason),
            Login::Kept(folder) => {
                let target = self.account_folder(account_id);
                // Only an empty folder can be in the way; anything else makes the move fail.
                let _ = std::fs::remove_dir(&target);
                match move_folder(&folder, &target, move_attempts).await {
                    Ok(()) => {
                        info!("Moved the login in {folder:?} to its account '{account_id}'");
                        None
                    }
                    Err(e) => Some(format!(
                        "Its login is in {}, which can't be moved to accounts/{account_id}: {e}. Close programs that use the folder, and the account connects again. To link the number again instead, reset the pairing for a new QR code; the folder is not deleted.",
                        folder_label(&folder)
                    )),
                }
            }
        };
        if let Some(reason) = blocked {
            if let Some(engine) = accounts.get(account_id)
                && engine.failure().await.as_ref() == Some(&reason)
            {
                return Ok(Arc::clone(engine));
            }
            warn!("Account '{account_id}' is not started. {reason}");
            let (engine, _) = WhatsAppEngine::new(
                account_id,
                self.session_path(account_id),
                self.archive.clone(),
            );
            engine.set_failed(reason).await;
            accounts.insert(account_id.to_string(), Arc::clone(&engine));
            return Ok(engine);
        }

        let session_path = self.ensure_session_file(account_id)?;
        let _ = std::fs::remove_file(self.account_folder(account_id).join(UNCLEAR_OWNER));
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

        accounts.insert(account_id.to_string(), Arc::clone(&engine));
        Ok(engine)
    }

    /// Whether [`Self::start_missing`] has something to do.
    async fn is_start_missing(
        &self,
        accounts: &HashMap<String, Arc<WhatsAppEngine>>,
        registered: &[String],
    ) -> bool {
        for id in registered {
            let Some(engine) = accounts.get(id) else {
                return true;
            };
            if let Some(error) = engine.failure().await
                && !matches!(self.login_of(registered, id), Ok(Login::Blocked(reason)) if reason == error)
            {
                return true;
            }
        }
        false
    }

    /// Starts the registered accounts that have no engine, and tries those again that could not
    /// start before.
    async fn start_missing(
        &self,
        accounts: &mut HashMap<String, Arc<WhatsAppEngine>>,
        registered: &[String],
        move_attempts: u32,
    ) {
        for id in registered {
            if let Some(engine) = accounts.get(id)
                && engine.failure().await.is_none()
            {
                continue;
            }
            if let Err(e) = self.spawn_account_engine(accounts, id, move_attempts).await {
                error!("Failed to initialize WhatsApp account '{}': {}", id, e);
            }
        }
    }

    /// Wipes the account's pairing and starts a new pairing session. A login the account waits
    /// for in another folder (see [`Self::login_of`]) stays there; `link_history_days`, when
    /// given, becomes the history asked for when the number is linked again.
    pub async fn reset_account_pairing(
        &self,
        account_id: &str,
        link_history_days: Option<u32>,
    ) -> Result<Arc<WhatsAppEngine>> {
        let (engine, _) = self
            .reset_pairing(account_id, link_history_days, false)
            .await?;
        Ok(engine)
    }

    /// As [`Self::reset_account_pairing`], but only while no number is linked: one that was
    /// linked a moment ago keeps its login. Returns whether the pairing was reset.
    pub async fn reset_unlinked_pairing(
        &self,
        account_id: &str,
        link_history_days: Option<u32>,
    ) -> Result<bool> {
        let (_, reset) = self
            .reset_pairing(account_id, link_history_days, true)
            .await?;
        Ok(reset)
    }

    async fn reset_pairing(
        &self,
        account_id: &str,
        link_history_days: Option<u32>,
        only_unlinked: bool,
    ) -> Result<(Arc<WhatsAppEngine>, bool)> {
        if let Some(days) = link_history_days {
            check_link_history_days(days)?;
        }
        let clean_id = account_id.trim();
        let mut lock = self.accounts.write().await;
        let registered = self.archive.get_managed_accounts()?;
        if !registered.iter().any(|id| id == clean_id) {
            return Err(anyhow!("Account '{}' not found", clean_id));
        }
        self.check_own_folder(&registered, clean_id)?;
        if only_unlinked
            && let Some(engine) = lock.get(clean_id)
            && engine.is_linked().await
        {
            return Ok((Arc::clone(engine), false));
        }
        if let Some(engine) = lock.remove(clean_id) {
            engine.shutdown().await;
            drop(engine);
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(150)).await;

        let account_dir = self.account_folder(clean_id);
        let session_path = account_dir.join("session.db");
        // Again: the number can have been linked until the engine stopped.
        if only_unlinked && !matches!(linked_device(&session_path), Ok(None)) {
            let engine = self
                .spawn_account_engine(&mut lock, clean_id, MOVE_ATTEMPTS)
                .await?;
            return Ok((engine, false));
        }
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
        self.ensure_session_file(clean_id)?;

        if let Some(days) = link_history_days {
            self.archive.set_link_history_days(clean_id, days)?;
        }
        info!("Reset session and pairing store for account '{}'", clean_id);
        let engine = self
            .spawn_account_engine(&mut lock, clean_id, MOVE_ATTEMPTS)
            .await?;
        Ok((engine, true))
    }

    /// Registers an account and starts pairing it; `link_history_days` is the history its phone
    /// is asked for when linked (a year when absent). A login that was kept in a folder of this
    /// name (see [`Self::purge_unmanaged_folders`]) is used again instead: the engine has a
    /// stored identity then. A copy of a login that another account uses is refused.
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

        let mut lock = self.accounts.write().await;
        let registered = self.archive.get_managed_accounts()?;
        self.check_id_free(clean_id, lock.keys().chain(&registered))?;

        let account_dir = self.account_folder(clean_id);
        let session_path = account_dir.join("session.db");
        let kept_login = linked_device(&session_path).with_context(|| {
            format!(
                "The folder accounts/{clean_id} holds a session that can't be read. Move or delete the folder, then add the account again."
            )
        })?;
        if let Some(device) = &kept_login {
            if let Some(other) = self.account_using(registered.iter(), device) {
                return Err(anyhow!(
                    "The folder accounts/{clean_id} holds a copy of the login that account '{other}' uses, and one login can't run twice. Choose another ID, or move that folder out of accounts/."
                ));
            }
            info!("Account '{}' uses the login kept in its folder", clean_id);
        } else if session_path.exists() {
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

        self.ensure_session_file(clean_id)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        self.archive.add_managed_account(clean_id, now)?;
        if let Some(days) = link_history_days {
            self.archive.set_link_history_days(clean_id, days)?;
        }

        let engine = self
            .spawn_account_engine(&mut lock, clean_id, MOVE_ATTEMPTS)
            .await?;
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
            let mut accounts = self.accounts.write().await;
            if let Some(old) = accounts.remove(account_id) {
                old.shutdown().await;
                tokio::time::sleep(tokio::time::Duration::from_millis(150)).await;
                self.spawn_account_engine(&mut accounts, account_id, MOVE_ATTEMPTS)
                    .await?;
                info!(
                    "Restarted pairing for account '{account_id}' to ask for {days} days of history"
                );
            }
        }
        Ok(LinkHistory { days, linked })
    }

    /// Removes an account with its login and stored chats. A login that another account shares
    /// (see [`Self::accounts_sharing_folder`]) stays with that account. Fails, and keeps the
    /// account, when the login can't be deleted.
    pub async fn remove_account(&self, account_id: &str) -> Result<()> {
        let clean_id = account_id.trim();
        let mut accounts = self.accounts.write().await;
        let registered = self.archive.get_managed_accounts()?;
        if !registered.iter().any(|id| id == clean_id) {
            return Err(anyhow!("Account '{}' not found", clean_id));
        }
        let sharing = self.accounts_sharing_folder(&registered, clean_id);

        if let Some(engine) = accounts.remove(clean_id) {
            engine.shutdown().await;
            drop(engine);
        }

        // Before the database: a login left behind by an interrupted removal would be kept.
        let account_dir = self.account_folder(clean_id);
        if sharing.len() == 1 && account_dir.exists() {
            tokio::time::sleep(tokio::time::Duration::from_millis(250)).await;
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
            if !matches!(linked_device(&session_path), Ok(None)) {
                if let Err(e) = self
                    .spawn_account_engine(&mut accounts, clean_id, MOVE_ATTEMPTS)
                    .await
                {
                    error!("Failed to restart WhatsApp account '{clean_id}': {e}");
                }
                return Err(anyhow!(
                    "Account '{clean_id}' was not removed: its login in the folder accounts/{clean_id} can't be deleted. Close programs that use the folder, then try again."
                ));
            }
        }

        self.archive.remove_managed_account(clean_id)?;
        // One that shared the login, or had a copy of it, can start now.
        let registered = self.archive.get_managed_accounts()?;
        self.start_missing(&mut accounts, &registered, 1).await;

        let mut active = self.active_account.write().await;
        if *active == clean_id {
            *active = accounts
                .keys()
                .next()
                .cloned()
                .unwrap_or_else(|| "default".to_string());
        }

        info!("Removed WhatsApp account '{}'", clean_id);
        Ok(())
    }

    /// Gives an account a new ID, with everything stored under the old one. The engine is
    /// stopped for the move, because Windows does not move a folder with an open file, and
    /// reconnects under the new ID; when a step fails it goes on under the old one. The folder
    /// moves before the database changes, so a daemon that dies in between finds an account
    /// without a session and a login without an account, which the next start joins again (see
    /// [`Self::login_of`]). Waits for history that is being received, and fails when that takes
    /// longer than [`HISTORY_WAIT`] (see [`WhatsAppEngine::hold_history`]).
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

        // Held from the last check to the end: a campaign worker needs it to get an engine, so
        // none starts sending from this account in between.
        let mut lock = self.accounts.write().await;
        self.prepare_rename(&mut lock, old_clean, new_clean).await?;
        let mut held: Option<HeldHistory> = None;
        while let Some(engine) = lock.get(old_clean).cloned()
            && !held.as_ref().is_some_and(|held| held.belongs_to(&engine))
        {
            // Not for the wait, which others would share.
            drop(lock);
            held = engine.hold_history(HISTORY_WAIT).await;
            if held.is_none() {
                return Err(anyhow!(
                    "Account '{old_clean}' is loading chat history from the phone, and a rename now would lose a part of it. The account keeps its ID. Try again in a minute."
                ));
            }
            lock = self.accounts.write().await;
            self.prepare_rename(&mut lock, old_clean, new_clean).await?;
        }

        let old_dir = self.account_folder(old_clean);
        let new_dir = self.account_folder(new_clean);
        let engine = lock.remove(old_clean);
        if let Some(engine) = &engine {
            engine.shutdown().await;
        }
        let moved = match move_folder(&old_dir, &new_dir, MOVE_ATTEMPTS).await {
            Err(e) => Err(anyhow!(
                "Could not move the folder of account '{old_clean}': {e}. The account keeps its ID and its login. Close programs that use the folder, then try again."
            )),
            Ok(()) => match self.archive.rename_managed_account(old_clean, new_clean) {
                Ok(()) => Ok(()),
                Err(e) => match move_folder(&new_dir, &old_dir, MOVE_ATTEMPTS).await {
                    Ok(()) => Err(anyhow!(
                        "Could not rename account '{old_clean}': {e}. The account keeps its ID and its login."
                    )),
                    Err(back) => Err(anyhow!(
                        "Could not rename account '{old_clean}': {e}. Its login is in the folder accounts/{new_clean}, which could not be moved back: {back}. Close programs that use the folder, and the account gets its login back."
                    )),
                },
            },
        };
        if let Err(e) = moved {
            if let Err(start) = self.spawn_account_engine(&mut lock, old_clean, 1).await {
                error!("Failed to restart WhatsApp account '{old_clean}': {start}");
            }
            return Err(e);
        }
        if let Some(engine) = engine {
            // Events it received before it stopped are still being stored.
            engine.set_account_id(new_clean);
        }
        let mut active = self.active_account.write().await;
        if *active == old_clean {
            *active = new_clean.to_string();
        }
        drop(active);
        self.spawn_account_engine(&mut lock, new_clean, MOVE_ATTEMPTS)
            .await?;

        info!(
            "Renamed WhatsApp account '{}' to '{}'",
            old_clean, new_clean
        );
        Ok(())
    }

    /// Checks that an account can be renamed now, and makes its login and the new folder ready.
    async fn prepare_rename(
        &self,
        lock: &mut HashMap<String, Arc<WhatsAppEngine>>,
        old_clean: &str,
        new_clean: &str,
    ) -> Result<()> {
        let registered = self.archive.get_managed_accounts()?;
        if !registered.iter().any(|id| id == old_clean) {
            return Err(anyhow!("Account '{}' not found", old_clean));
        }
        self.check_id_free(
            new_clean,
            lock.keys().chain(&registered).filter(|id| *id != old_clean),
        )?;
        self.check_own_folder(&registered, old_clean)?;
        if let Some((id, name)) = self.archive.campaign_sending_from(old_clean)? {
            return Err(anyhow!(
                "Account '{old_clean}' is sending campaign #{id} ('{name}'). Pause the campaign or let it finish, then rename the account."
            ));
        }

        // After a rename that failed halfway, its login may still be in the folder of the new ID.
        if let Some(engine) = lock.get(old_clean)
            && engine.failure().await.is_some()
        {
            self.spawn_account_engine(lock, old_clean, MOVE_ATTEMPTS)
                .await?;
        }

        let old_dir = self.account_folder(old_clean);
        let new_dir = self.account_folder(new_clean);
        if new_dir.exists() && !same_folder(&old_dir, &new_dir) {
            if !matches!(linked_device(&new_dir.join("session.db")), Ok(None)) {
                return Err(anyhow!(
                    "The folder accounts/{new_clean} holds another login that belongs to no account. Choose another ID, or move that folder away."
                ));
            }
            std::fs::remove_dir_all(&new_dir).with_context(|| {
                format!("Could not delete the unused folder accounts/{new_clean}")
            })?;
        }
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

    /// Lets a test run an account on a connection of its own.
    #[cfg(test)]
    pub(crate) async fn insert_engine(&self, account_id: &str, engine: Arc<WhatsAppEngine>) {
        let mut accounts = self.accounts.write().await;
        accounts.insert(account_id.to_string(), engine);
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
        // Auto-heal: Ensure all registered accounts in managed_accounts are active in memory, and
        // start those whose login was not available before.
        // The database is read under the lock: a list from before a rename would start an
        // engine for the old ID and stop the new one's.
        let mut lock = self.accounts.read().await;
        let mut db_accs = self.archive.get_managed_accounts().unwrap_or_default();
        if db_accs.len() != lock.len() || self.is_start_missing(&lock, &db_accs).await {
            drop(lock);
            let mut accounts = self.accounts.write().await;
            db_accs = self.archive.get_managed_accounts().unwrap_or_default();
            self.start_missing(&mut accounts, &db_accs, 1).await;
            for (_, engine) in accounts.extract_if(|id, _| !db_accs.contains(id)) {
                engine.shutdown().await;
            }
            lock = accounts.downgrade();
        }
        let active_id = self.get_active_account_id().await;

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
