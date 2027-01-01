//! An account's login (`accounts/<id>/session.db`) survives renames, restarts and IDs that
//! differ only in case.
//!
//! No test links a number. `store_login` writes a session that names a phone number but that the
//! engine can't open, so an account with one never connects.

use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tempfile::{TempDir, tempdir};

use wasche::account::AccountManager;
use wasche::archive::Archive;
use wasche::whatsapp::{WhatsAppEngine, linked_phone};

const PHONE_A: &str = "12025550101";
const PHONE_B: &str = "12025550102";

fn folder(dir: &TempDir, id: &str) -> PathBuf {
    dir.path().join("accounts").join(id)
}

fn store_login(dir: &TempDir, id: &str, phone: &str) {
    store_device(dir, id, &format!("{phone}:7@s.whatsapp.net"));
}

/// A login is told apart by its device: a copied session has the same one.
fn store_device(dir: &TempDir, id: &str, device: &str) {
    std::fs::create_dir_all(folder(dir, id)).unwrap();
    let conn = Connection::open(folder(dir, id).join("session.db")).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE device (id INTEGER PRIMARY KEY, pn TEXT, push_name TEXT);
         INSERT INTO device (pn, push_name) VALUES ('{device}', 'Sales');"
    ))
    .unwrap();
}

fn login(dir: &TempDir, id: &str) -> Option<String> {
    linked_phone(&folder(dir, id).join("session.db")).unwrap()
}

/// The folder names under `accounts/` as stored on disk.
fn folders(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.path().join("accounts"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn archive(dir: &TempDir) -> Archive {
    Archive::open(dir.path().join("archive.db")).unwrap()
}

/// An archive with these accounts registered, in this order.
fn archive_with(dir: &TempDir, ids: &[&str]) -> Archive {
    let archive = archive(dir);
    for (created_at, id) in (1..).zip(ids) {
        archive.add_managed_account(id, created_at).unwrap();
    }
    archive
}

async fn start(dir: &TempDir, archive: &Archive) -> Arc<AccountManager> {
    AccountManager::init(dir.path().to_path_buf(), archive.clone())
        .await
        .unwrap()
}

async fn restart(
    dir: &TempDir,
    archive: &Archive,
    manager: Arc<AccountManager>,
) -> Arc<AccountManager> {
    manager.shutdown_all().await;
    drop(manager);
    start(dir, archive).await
}

async fn wait_until_started(engine: &WhatsAppEngine) {
    for _ in 0..100 {
        if engine.get_client().await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the engine did not start");
}

async fn listed(manager: &AccountManager) -> Vec<String> {
    let accounts = manager.list_accounts().await;
    accounts.into_iter().map(|a| a.account_id).collect()
}

async fn engine_folder(manager: &AccountManager, id: &str) -> PathBuf {
    let engine = manager.get_account(Some(id)).await.unwrap();
    engine.session_db_path().parent().unwrap().to_path_buf()
}

async fn is_failed(manager: &AccountManager, id: &str) -> bool {
    failure(manager, id).await.is_some()
}

/// Why the account was not started; `None` when it was.
async fn failure(manager: &AccountManager, id: &str) -> Option<String> {
    let engine = manager.get_account(Some(id)).await.unwrap();
    engine.failure().await
}

/// Stores a message that the account sent from this number.
fn store_own_message(dir: &TempDir, account: &str, phone: &str) {
    Connection::open(dir.path().join("archive.db"))
        .unwrap()
        .execute(
            "INSERT INTO chat_messages
                (account_id, chat_jid, message_id, sender_jid, from_me, timestamp_ms, kind, origin)
             VALUES (?1, '12025550150@s.whatsapp.net', 'A', ?2, 1, 1, 'text', 'sent')",
            [account, &format!("{phone}@s.whatsapp.net")],
        )
        .unwrap();
}

/// Makes moving a folder in `accounts/` fail until it is dropped; `None` when that is not
/// possible (root ignores permissions).
fn block_moves(dir: &TempDir, id: &str) -> Option<impl Drop> {
    struct Unblock<F: FnMut()>(F);
    impl<F: FnMut()> Drop for Unblock<F> {
        fn drop(&mut self) {
            (self.0)()
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // As SQLite opens its files: shared for reading and writing, not for deletion.
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(folder(dir, id).join("session.db"))
            .ok();
        assert!(file.is_some());
        Some(Unblock(move || drop(file.take())))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = id;
        let accounts = dir.path().join("accounts");
        let set = |path: &std::path::Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        set(&accounts, 0o555);
        let blocked = std::fs::create_dir(accounts.join("probe")).is_err();
        let unblock = Unblock(move || set(&accounts, 0o755));
        blocked.then_some(unblock)
    }
}

#[tokio::test]
async fn rename_moves_an_open_session_and_it_survives_a_restart() {
    let dir = tempdir().unwrap();
    let archive = archive(&dir);
    let manager = start(&dir, &archive).await;
    manager.add_account("default", None).await.unwrap();
    let engine = manager.add_account("sales", None).await.unwrap();
    manager.set_active_account("sales").await.unwrap();
    wait_until_started(&engine).await;
    drop(engine);
    // Recognizes this session among new ones.
    Connection::open(folder(&dir, "sales").join("session.db"))
        .unwrap()
        .execute_batch("CREATE TABLE marker (id INTEGER)")
        .unwrap();
    let has_marker = || {
        Connection::open(folder(&dir, "support").join("session.db"))
            .unwrap()
            .prepare("SELECT id FROM marker")
            .is_ok()
    };

    // The dashboard lists the accounts all the time.
    let (renamed, _) = tokio::join!(
        manager.rename_account("sales", "support"),
        manager.list_accounts()
    );
    renamed.unwrap();

    assert_eq!(listed(&manager).await, ["default", "support"]);
    assert_eq!(folders(&dir), ["default", "support"]);
    assert!(has_marker());
    assert_eq!(manager.get_active_account_id().await, "support");
    assert_eq!(
        engine_folder(&manager, "support").await,
        folder(&dir, "support")
    );
    wait_until_started(&manager.get_account(Some("support")).await.unwrap()).await;

    let manager = restart(&dir, &archive, manager).await;
    assert_eq!(listed(&manager).await, ["default", "support"]);
    assert_eq!(folders(&dir), ["default", "support"]);
    assert!(has_marker());
    manager.shutdown_all().await;
}

/// An account renamed right after it was added has an engine that is still starting. It must not
/// come up on the old folder.
#[tokio::test]
async fn rename_stops_an_engine_that_is_still_starting() {
    let dir = tempdir().unwrap();
    let archive = archive(&dir);
    let manager = start(&dir, &archive).await;
    let old = manager.add_account("sales", None).await.unwrap();
    manager.rename_account("sales", "support").await.unwrap();

    wait_until_started(&manager.get_account(Some("support")).await.unwrap()).await;
    assert!(old.get_client().await.is_err());
    assert_eq!(folders(&dir), ["support"]);
    manager.shutdown_all().await;
}

#[tokio::test]
async fn rename_changes_nothing_when_the_folder_cannot_be_moved() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales"]);
    store_login(&dir, "sales", PHONE_A);
    let manager = start(&dir, &archive).await;
    let Some(block) = block_moves(&dir, "sales") else {
        return;
    };

    let error = manager
        .rename_account("sales", "support")
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("Could not move the folder"),
        "{error}"
    );
    assert_eq!(archive.get_managed_accounts().unwrap(), ["sales"]);
    assert_eq!(listed(&manager).await, ["sales"]);
    assert_eq!(folders(&dir), ["sales"]);
    assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));
    assert_eq!(manager.get_active_account_id().await, "sales");
    assert_eq!(
        engine_folder(&manager, "sales").await,
        folder(&dir, "sales")
    );

    drop(block);
    manager.rename_account("sales", "support").await.unwrap();
    let manager = restart(&dir, &archive, manager).await;
    assert_eq!(listed(&manager).await, ["support"]);
    assert_eq!(login(&dir, "support").as_deref(), Some(PHONE_A));
}

/// The database refuses the new ID after the folder has moved: the folder moves back.
#[tokio::test]
async fn rename_moves_the_folder_back_when_the_database_fails() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales"]);
    store_login(&dir, "sales", PHONE_A);
    let manager = start(&dir, &archive).await;
    Connection::open(dir.path().join("archive.db"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE UPDATE OF account_id ON managed_accounts
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();

    let error = manager
        .rename_account("sales", "support")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("refused"), "{error}");
    assert_eq!(listed(&manager).await, ["sales"]);
    assert_eq!(folders(&dir), ["sales"]);
    assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));
}

#[tokio::test]
async fn rename_does_not_replace_a_login_that_belongs_to_no_account() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales"]);
    store_login(&dir, "sales", PHONE_A);
    store_login(&dir, "support", PHONE_B);
    let manager = start(&dir, &archive).await;

    let error = manager
        .rename_account("sales", "support")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("another login"), "{error}");
    assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));
    assert_eq!(login(&dir, "support").as_deref(), Some(PHONE_B));
}

#[tokio::test]
async fn a_start_after_an_unfinished_rename_finds_the_login() {
    // The account in the database, and the folder its login is in.
    for (account, left_in) in [("sales", "support"), ("support", "sales")] {
        let dir = tempdir().unwrap();
        let archive = archive_with(&dir, &["default", account]);
        store_login(&dir, "default", PHONE_B);
        store_login(&dir, left_in, PHONE_A);
        // A folder without a login is still cleaned up.
        std::fs::create_dir_all(folder(&dir, "removed")).unwrap();

        let manager = start(&dir, &archive).await;
        assert_eq!(login(&dir, account).as_deref(), Some(PHONE_A));
        assert_eq!(login(&dir, "default").as_deref(), Some(PHONE_B));
        assert_eq!(folders(&dir), ["default", account]);
        drop(manager);
    }
}

#[tokio::test]
async fn stored_messages_tell_which_account_a_login_belongs_to() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["first", "second"]);
    store_own_message(&dir, "first", PHONE_A);
    store_own_message(&dir, "second", PHONE_B);
    store_login(&dir, "old-second", PHONE_B);
    store_login(&dir, "old-first", PHONE_A);
    store_login(&dir, "stranger", "12025550103");

    let _manager = start(&dir, &archive).await;
    assert_eq!(login(&dir, "first").as_deref(), Some(PHONE_A));
    assert_eq!(login(&dir, "second").as_deref(), Some(PHONE_B));
    assert_eq!(folders(&dir), ["first", "second", "stranger"]);
}

#[tokio::test]
async fn a_login_whose_account_is_unclear_is_kept_and_can_be_added_again() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["first", "second"]);
    store_login(&dir, "old-first", PHONE_A);
    store_login(&dir, "old-second", PHONE_B);

    let manager = start(&dir, &archive).await;
    assert_eq!(login(&dir, "old-first").as_deref(), Some(PHONE_A));
    assert_eq!(login(&dir, "old-second").as_deref(), Some(PHONE_B));

    manager.add_account("old-first", None).await.unwrap();
    assert_eq!(login(&dir, "old-first").as_deref(), Some(PHONE_A));

    // Removing an account still deletes its login.
    manager.remove_account("old-first").await.unwrap();
    assert!(!folder(&dir, "old-first").exists());
    manager.shutdown_all().await;
}

#[tokio::test]
async fn ids_that_differ_only_in_case_from_another_account_are_refused() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["default", "büro", "sales"]);
    store_login(&dir, "default", PHONE_A);
    store_login(&dir, "büro", PHONE_B);
    store_login(&dir, "sales", "12025550103");
    let manager = start(&dir, &archive).await;

    for variant in ["DEFAULT", "Default", "BÜRO"] {
        let errors = [
            manager.add_account(variant, None).await.err().unwrap(),
            manager.rename_account("sales", variant).await.unwrap_err(),
        ];
        for error in errors {
            assert!(
                error.to_string().contains("only in upper and lower case"),
                "{error}"
            );
        }
        // No such account: the folder it would use is the other account's.
        assert!(manager.remove_account(variant).await.is_err());
        assert!(manager.reset_account_pairing(variant, None).await.is_err());
    }

    assert_eq!(listed(&manager).await, ["büro", "default", "sales"]);
    assert_eq!(login(&dir, "default").as_deref(), Some(PHONE_A));
    assert_eq!(login(&dir, "büro").as_deref(), Some(PHONE_B));
    assert_eq!(login(&dir, "sales").as_deref(), Some("12025550103"));
}

#[tokio::test]
async fn changing_only_the_case_of_an_id_keeps_the_login() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["akin"]);
    store_login(&dir, "akin", PHONE_A);
    let manager = start(&dir, &archive).await;

    manager.rename_account("akin", "Akin").await.unwrap();
    assert_eq!(folders(&dir), ["Akin"]);
    let manager = restart(&dir, &archive, manager).await;
    assert_eq!(listed(&manager).await, ["Akin"]);
    assert_eq!(folders(&dir), ["Akin"]);
    assert_eq!(login(&dir, "Akin").as_deref(), Some(PHONE_A));
}

/// Databases of older versions can have two IDs that differ only in case. They share one folder
/// where case is ignored, and have one each elsewhere.
#[tokio::test]
async fn existing_ids_that_differ_only_in_case_keep_their_logins() {
    for removed in ["default", "DEFAULT"] {
        let kept = if removed == "default" {
            "DEFAULT"
        } else {
            "default"
        };
        let dir = tempdir().unwrap();
        let archive = archive_with(&dir, &["default", "DEFAULT"]);
        store_login(&dir, "default", PHONE_A);
        let shared = folder(&dir, "DEFAULT").exists();
        let phone = |id| {
            if shared || id == "default" {
                PHONE_A
            } else {
                PHONE_B
            }
        };
        if !shared {
            store_login(&dir, "DEFAULT", PHONE_B);
        }

        let manager = start(&dir, &archive).await;
        assert_eq!(login(&dir, "default").as_deref(), Some(PHONE_A));
        assert_eq!(login(&dir, "DEFAULT").as_deref(), Some(phone("DEFAULT")));
        assert!(!is_failed(&manager, "default").await);
        assert_eq!(is_failed(&manager, "DEFAULT").await, shared);

        if shared {
            assert!(manager.reset_account_pairing(removed, None).await.is_err());
            assert!(manager.rename_account(removed, "sales").await.is_err());
        }
        manager.remove_account(removed).await.unwrap();
        assert_eq!(listed(&manager).await, [kept]);
        assert_eq!(login(&dir, kept).as_deref(), Some(phone(kept)));
        assert!(!is_failed(&manager, kept).await);

        let manager = restart(&dir, &archive, manager).await;
        assert_eq!(login(&dir, kept).as_deref(), Some(phone(kept)));
        drop(manager);
    }
}

#[tokio::test]
async fn rename_waits_for_campaigns_and_follows_in_their_sender_lists() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales", "sales-2"]);
    store_login(&dir, "sales", PHONE_A);
    store_login(&dir, "sales-2", PHONE_B);
    let manager = start(&dir, &archive).await;
    let campaign = |senders: &str| {
        archive
            .create_campaign(senders, "Promo", "Hi", None, 25, 90, None, 1)
            .unwrap()
    };
    let alone = campaign("sales");
    let pool = campaign("sales-2, sales");
    let other = campaign("sales-2");

    // No sidecar runs in this test, so nothing is sent.
    archive.update_campaign_status(pool, "running", 1).unwrap();
    let error = manager
        .rename_account("sales", "support")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Pause the campaign"), "{error}");
    assert_eq!(listed(&manager).await, ["sales", "sales-2"]);

    archive.update_campaign_status(pool, "paused", 1).unwrap();
    manager.rename_account("sales", "support").await.unwrap();
    let senders = |id| archive.get_campaign(id).unwrap().unwrap().account_id;
    assert_eq!(senders(alone), "support");
    assert_eq!(senders(pool), "sales-2, support");
    assert_eq!(senders(other), "sales-2");
}

#[tokio::test]
async fn a_copy_of_a_login_in_use_is_not_added() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales"]);
    store_login(&dir, "sales", PHONE_A);
    store_login(&dir, "sales-copy", PHONE_A);
    // The same number, linked a second time: a login of its own.
    store_device(&dir, "sales-2", &format!("{PHONE_A}:9@s.whatsapp.net"));
    let manager = start(&dir, &archive).await;

    let error = manager.add_account("sales-copy", None).await.err().unwrap();
    assert!(
        error.to_string().contains("account 'sales' uses"),
        "{error}"
    );
    assert_eq!(listed(&manager).await, ["sales"]);
    assert_eq!(archive.get_managed_accounts().unwrap(), ["sales"]);
    assert_eq!(login(&dir, "sales-copy").as_deref(), Some(PHONE_A));

    manager.add_account("sales-2", None).await.unwrap();
    assert!(!is_failed(&manager, "sales-2").await);
    assert_eq!(login(&dir, "sales-2").as_deref(), Some(PHONE_A));
}

/// The account that has no session could be the copy's, as nothing tells its number.
#[tokio::test]
async fn a_start_does_not_give_an_account_a_copy_of_a_login_in_use() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["new", "sales"]);
    store_login(&dir, "sales", PHONE_A);
    store_login(&dir, "sales-copy", PHONE_A);

    let manager = start(&dir, &archive).await;
    assert_eq!(login(&dir, "new"), None);
    assert!(!is_failed(&manager, "new").await);
    assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));
    assert_eq!(login(&dir, "sales-copy").as_deref(), Some(PHONE_A));
    manager.shutdown_all().await;
}

/// An archive without accounts registers every folder that has a session, copies included.
#[tokio::test]
async fn registered_accounts_with_one_login_run_it_once() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales", "sales-copy"]);
    store_login(&dir, "sales", PHONE_A);
    store_login(&dir, "sales-copy", PHONE_A);

    let manager = start(&dir, &archive).await;
    assert!(!is_failed(&manager, "sales").await);
    let reason = failure(&manager, "sales-copy").await.unwrap();
    assert!(reason.contains("account 'sales' uses"), "{reason}");

    manager.remove_account("sales").await.unwrap();
    assert!(!is_failed(&manager, "sales-copy").await);
    assert_eq!(login(&dir, "sales-copy").as_deref(), Some(PHONE_A));
}

#[tokio::test]
async fn two_kept_copies_of_one_login_are_ambiguous() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales"]);
    store_own_message(&dir, "sales", PHONE_A);
    store_login(&dir, "old-sales", PHONE_A);
    store_login(&dir, "sales-copy", PHONE_A);

    let manager = start(&dir, &archive).await;
    let reason = failure(&manager, "sales").await.unwrap();
    for id in ["old-sales", "sales-copy"] {
        let kept = format!("{} (number +{PHONE_A})", folder(&dir, id).display());
        assert!(reason.contains(&kept), "{reason}");
    }
    let own = format!("rename its folder to {}.", folder(&dir, "sales").display());
    assert!(reason.contains(&own), "{reason}");

    // As the reason says: rename the right folder. The other one is a copy then.
    let _ = std::fs::remove_dir(folder(&dir, "sales"));
    std::fs::rename(folder(&dir, "old-sales"), folder(&dir, "sales")).unwrap();
    listed(&manager).await;
    assert!(!is_failed(&manager, "sales").await);
    assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));
    assert_eq!(login(&dir, "sales-copy").as_deref(), Some(PHONE_A));
}

/// A program holds the kept folder open while the daemon starts.
#[tokio::test]
async fn a_login_that_cannot_be_moved_at_a_start_is_not_replaced() {
    for restarted in [false, true] {
        let dir = tempdir().unwrap();
        let archive = archive_with(&dir, &["sales"]);
        store_login(&dir, "support", PHONE_A);
        for id in ["default", "sales"] {
            std::fs::create_dir_all(folder(&dir, id)).unwrap();
        }
        let Some(block) = block_moves(&dir, "support") else {
            return;
        };

        let mut manager = start(&dir, &archive).await;
        // Listing the accounts starts those without an engine.
        assert_eq!(listed(&manager).await, ["sales"]);
        let reason = failure(&manager, "sales").await.unwrap();
        assert!(reason.contains("accounts/support"), "{reason}");
        assert!(!folder(&dir, "sales").join("session.db").exists());
        assert_eq!(login(&dir, "support").as_deref(), Some(PHONE_A));

        drop(block);
        if restarted {
            manager = restart(&dir, &archive, manager).await;
        }
        listed(&manager).await;
        assert!(!is_failed(&manager, "sales").await);
        assert!(!folder(&dir, "support").exists());
        assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));
    }
}

/// The database refuses the new ID, and the folder can't be moved back.
#[tokio::test(flavor = "multi_thread")]
async fn a_rename_that_cannot_be_undone_keeps_the_login() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales"]);
    store_login(&dir, "sales", PHONE_A);
    let manager = start(&dir, &archive).await;
    let database = Connection::open(dir.path().join("archive.db")).unwrap();
    // The rename waits for this lock after it has moved the folder.
    database
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE UPDATE OF account_id ON managed_accounts
             BEGIN SELECT RAISE(ABORT, 'refused'); END;
             BEGIN IMMEDIATE;",
        )
        .unwrap();
    let accounts = dir.path().join("accounts");
    let (unblock, blocked) = std::sync::mpsc::channel::<()>();
    let error = std::thread::scope(|threads| {
        let dir = &dir;
        threads.spawn(move || {
            while !accounts.join("support").exists() {
                std::thread::sleep(Duration::from_millis(10));
            }
            let block = block_moves(dir, "support");
            database.execute_batch("ROLLBACK").unwrap();
            let _ = blocked.recv();
            drop(block);
        });
        let error = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                let error = manager.rename_account("sales", "support").await;
                let state = (
                    listed(&manager).await,
                    failure(&manager, "sales").await,
                    folder(dir, "sales").join("session.db").exists(),
                );
                (error.unwrap_err().to_string(), state)
            })
        });
        unblock.send(()).unwrap();
        error
    });
    let (error, (accounts, reason, new_session)) = error;
    assert!(error.contains("refused"), "{error}");
    if !error.contains("could not be moved back") {
        return; // Root ignores the permissions that block the move.
    }
    assert_eq!(accounts, ["sales"]);
    let reason = reason.unwrap();
    assert!(reason.contains("accounts/support"), "{reason}");
    assert!(!new_session);

    listed(&manager).await;
    assert!(!is_failed(&manager, "sales").await);
    assert_eq!(folders(&dir), ["sales"]);
    assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));
}

/// When the owner is unclear, both accounts wait. Either can be linked again without losing the
/// kept logins.
#[tokio::test]
async fn an_account_that_waits_for_a_login_can_be_linked_again() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["first", "second"]);
    store_login(&dir, "old-first", PHONE_A);
    store_login(&dir, "old-second", PHONE_B);
    let mut manager = start(&dir, &archive).await;
    for id in ["first", "second"] {
        let reason = failure(&manager, id).await.unwrap();
        for (kept, phone) in [("old-first", PHONE_A), ("old-second", PHONE_B)] {
            let kept = format!("{} (number +{phone})", folder(&dir, kept).display());
            assert!(reason.contains(&kept), "{reason}");
        }
    }

    manager.reset_account_pairing("first", None).await.unwrap();
    // A new account is not mistaken for one that lost its login.
    manager.add_account("new", None).await.unwrap();
    for _ in 0..2 {
        listed(&manager).await;
        for id in ["first", "new"] {
            assert!(!is_failed(&manager, id).await, "{id}");
            assert_eq!(login(&dir, id), None);
        }
        assert!(is_failed(&manager, "second").await);
        assert_eq!(login(&dir, "old-first").as_deref(), Some(PHONE_A));
        assert_eq!(login(&dir, "old-second").as_deref(), Some(PHONE_B));
        manager = restart(&dir, &archive, manager).await;
    }
    manager.shutdown_all().await;
}

/// That one of two possible owners was linked again or removed says nothing about the other:
/// giving it the kept login could connect it with the wrong number.
#[tokio::test]
async fn a_login_is_not_given_to_the_account_that_is_left_over() {
    for removed in [false, true] {
        let dir = tempdir().unwrap();
        let archive = archive_with(&dir, &["first", "second"]);
        store_login(&dir, "old", PHONE_A);
        let mut manager = start(&dir, &archive).await;
        if removed {
            manager.remove_account("first").await.unwrap();
        } else {
            manager.reset_account_pairing("first", None).await.unwrap();
        }
        for _ in 0..2 {
            listed(&manager).await;
            assert!(is_failed(&manager, "second").await);
            assert_eq!(login(&dir, "old").as_deref(), Some(PHONE_A));
            manager = restart(&dir, &archive, manager).await;
        }

        // A message sent from the number tells whose login it is.
        store_own_message(&dir, "second", PHONE_A);
        listed(&manager).await;
        assert!(!is_failed(&manager, "second").await);
        assert_eq!(login(&dir, "second").as_deref(), Some(PHONE_A));
        manager.shutdown_all().await;
    }
}

/// An account that was never linked is not a possible owner.
#[tokio::test]
async fn a_new_account_does_not_keep_a_login_from_its_owner() {
    let dir = tempdir().unwrap();
    let archive = archive(&dir);
    let manager = start(&dir, &archive).await;
    manager.add_account("new", None).await.unwrap();
    manager.shutdown_all().await;
    drop(manager);
    archive.add_managed_account("sales", i64::MAX).unwrap();
    store_login(&dir, "old", PHONE_A);

    let manager = start(&dir, &archive).await;
    assert!(!is_failed(&manager, "new").await);
    assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));
    manager.shutdown_all().await;
}

/// An account that waits for its login has no folder to move.
#[tokio::test]
async fn an_account_that_waits_for_a_login_can_be_renamed_and_removed() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales"]);
    store_login(&dir, "old", PHONE_A);
    store_login(&dir, "older", PHONE_B);
    let manager = start(&dir, &archive).await;

    manager.rename_account("sales", "support").await.unwrap();
    assert_eq!(listed(&manager).await, ["support"]);
    assert!(is_failed(&manager, "support").await);
    manager.remove_account("support").await.unwrap();
    assert!(listed(&manager).await.is_empty());
    assert_eq!(login(&dir, "old").as_deref(), Some(PHONE_A));
    assert_eq!(login(&dir, "older").as_deref(), Some(PHONE_B));
}

#[tokio::test]
async fn removing_an_account_whose_login_cannot_be_deleted_fails() {
    let dir = tempdir().unwrap();
    let archive = archive_with(&dir, &["sales"]);
    store_login(&dir, "sales", PHONE_A);
    let manager = start(&dir, &archive).await;
    let lock = Connection::open(folder(&dir, "sales").join("session.db")).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    #[cfg(unix)]
    let writable = {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode;
        std::fs::set_permissions(folder(&dir, "sales"), mode(0o555)).unwrap();
        // Root ignores permissions.
        std::fs::write(folder(&dir, "sales").join("probe"), "").is_ok()
    };
    #[cfg(not(unix))]
    let writable = false;
    if writable {
        return;
    }

    let error = manager.remove_account("sales").await.unwrap_err();
    assert!(error.to_string().contains("was not removed"), "{error}");
    assert_eq!(listed(&manager).await, ["sales"]);
    assert_eq!(login(&dir, "sales").as_deref(), Some(PHONE_A));

    drop(lock);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(folder(&dir, "sales"), mode).unwrap();
    }
    manager.remove_account("sales").await.unwrap();
    assert!(!folder(&dir, "sales").exists());
}
