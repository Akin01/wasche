use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use std::sync::Arc;
use tempfile::tempdir;

use wasche::account::AccountManager;
use wasche::archive::{Archive, Contact};
use wasche::mcp::WascheMcpServer;
use wasche::sidecar::SidecarHandle;
use wasche::tools::{
    delete_message::DeleteMessageArgs,
    list_campaign::ListCampaignArgs,
    list_contact::ListContactArgs,
    manage_account::ManageAccountArgs,
    manage_campaign::ManageCampaignArgs,
    manage_campaign_audience::ManageCampaignAudienceArgs,
    manage_contact::ManageContactArgs,
    manage_group_member::ManageGroupMemberArgs,
    manage_profile::ManageProfileArgs,
    open_dashboard::OpenDashboardArgs,
    send_message::SendMessageArgs,
    status::StatusArgs,
    update_message::UpdateMessageArgs,
};

fn text_of(res: &CallToolResult) -> String {
    res.content
        .first()
        .and_then(|c| c.as_text())
        .map(|t| t.text.clone())
        .unwrap_or_default()
}

async fn setup_test_server() -> WascheMcpServer {
    let dir = tempdir().unwrap();
    let archive_path = dir.path().join("archive.db");

    let archive = Archive::open(archive_path).unwrap();
    let account_manager = AccountManager::init(dir.path().to_path_buf(), archive.clone())
        .await
        .unwrap();
    let _ = account_manager.add_account("default", None).await;
    let (sidecar_handle, _worker) = SidecarHandle::new(archive, account_manager.clone());

    WascheMcpServer::new(account_manager, Arc::new(sidecar_handle))
}

/// Verifies every registered MCP tool exposes a flat JSON object schema with no `oneOf`,
/// no `default`, and `additionalProperties: false`, and that exactly 19 tools are registered.
#[tokio::test]
async fn test_mcp_schema_contracts_all_19_tools() {
    let tools = WascheMcpServer::list_registered_tools();
    assert_eq!(tools.len(), 19, "Expected exactly 19 registered MCP tools");

    for tool in &tools {
        assert!(
            !tool.description.as_deref().unwrap_or("").trim().is_empty(),
            "Tool '{}' must have a description",
            tool.name
        );
        let schema = serde_json::Value::Object(tool.input_schema.as_ref().clone());
        let raw = schema.to_string();
        assert!(
            !raw.contains("\"oneOf\""),
            "Tool '{}' schema must not use oneOf: {raw}",
            tool.name
        );
        assert!(
            !raw.contains("\"default\""),
            "Tool '{}' schema must not use default: {raw}",
            tool.name
        );
        assert_eq!(
            schema.get("additionalProperties"),
            Some(&serde_json::Value::Bool(false)),
            "Tool '{}' schema must set additionalProperties: false: {raw}",
            tool.name
        );
    }
}

#[tokio::test]
async fn test_mcp_status_and_unknown_account_error() {
    let server = setup_test_server().await;
    let ok = server.status(Parameters(StatusArgs::default())).await;
    assert_eq!(ok.is_error, Some(false));
    let body = text_of(&ok);
    assert!(body.contains("=== Wasche Status (1) ==="));
    assert!(body.contains("Account ID: default"));

    let err = server
        .status(Parameters(StatusArgs {
            account_id: Some("ghost".into()),
        }))
        .await;
    assert_eq!(err.is_error, Some(true));
    let err_text = text_of(&err);
    assert!(err_text.contains("=== ERROR: Account Not Found (status) ==="));
    assert!(err_text.contains("How to fix:"));
}

#[tokio::test]
async fn test_mcp_multi_account_management() {
    let server = setup_test_server().await;

    let added = server
        .manage_account(Parameters(ManageAccountArgs {
            action: "add".into(),
            account_id: Some("sales".into()),
            link_history_days: Some(730),
            ..Default::default()
        }))
        .await;
    assert_eq!(added.is_error, Some(false));
    assert!(text_of(&added).contains("Account ID: sales"));

    let invalid_days = server
        .manage_account(Parameters(ManageAccountArgs {
            action: "add".into(),
            account_id: Some("bad".into()),
            link_history_days: Some(0),
            ..Default::default()
        }))
        .await;
    assert_eq!(invalid_days.is_error, Some(true));

    let switched = server
        .manage_account(Parameters(ManageAccountArgs {
            action: "set_active".into(),
            account_id: Some("sales".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(switched.is_error, Some(false));

    let renamed = server
        .manage_account(Parameters(ManageAccountArgs {
            action: "rename".into(),
            account_id: Some("sales".into()),
            new_account_id: Some("support".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(renamed.is_error, Some(false));

    let list = text_of(&server.status(Parameters(StatusArgs::default())).await);
    assert!(list.contains("Account ID: support | Active: Yes"));
    assert!(!list.contains("Account ID: sales"));
}

#[tokio::test]
async fn test_mcp_broadcast_lifecycle_and_audience() {
    let server = setup_test_server().await;

    let created = server
        .manage_campaign(Parameters(ManageCampaignArgs {
            action: "create".into(),
            name: Some("Black Friday Promo".into()),
            template: Some("Hi {name}, use code {promo}!".into()),
            recipients: Some(vec![
                serde_json::json!({ "phone": "+62 812-3456-7890", "name": "Budi", "custom_fields": { "promo": "BF50" } }),
                serde_json::json!({ "phone": "+1 (415) 555-2671", "name": "Charlie", "custom_fields": { "promo": "BF30" } }),
            ]),
            min_delay_secs: Some(15),
            max_delay_secs: Some(30),
            ..Default::default()
        }))
        .await;
    assert_eq!(created.is_error, Some(false));
    let created_txt = text_of(&created);
    assert!(created_txt.contains("Campaign ID: 1"));
    assert!(created_txt.contains("Recipients: 2"));

    let status = server
        .list_campaign(Parameters(ListCampaignArgs {
            view: "status".into(),
            campaign_id: Some("1".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(status.is_error, Some(false));
    assert!(text_of(&status).contains("Black Friday Promo"));

    let recs = server
        .list_campaign(Parameters(ListCampaignArgs {
            view: "recipients".into(),
            campaign_id: Some("1".into()),
            query: Some("Budi".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(recs.is_error, Some(false));
    assert!(text_of(&recs).contains("Budi"));
    assert!(!text_of(&recs).contains("Charlie"));

    // Verify `limit + 1` pagination emits `Next offset: 1` when 2 recipients exist.
    let page1 = server
        .list_campaign(Parameters(ListCampaignArgs {
            view: "recipients".into(),
            campaign_id: Some("1".into()),
            limit: Some(1),
            ..Default::default()
        }))
        .await;
    assert_eq!(page1.is_error, Some(false));
    let page1_txt = text_of(&page1);
    assert!(page1_txt.contains("=== Campaign Recipients (1) ==="));
    assert!(page1_txt.contains("Next offset: 1"));

    // Verify direct-mode duplicate copies attachments via SidecarHandle.
    let dup = server
        .manage_campaign(Parameters(ManageCampaignArgs {
            action: "duplicate".into(),
            campaign_id: Some("1".into()),
            name: Some("Promo Copy".into()),
            include_recipients: Some(false),
            ..Default::default()
        }))
        .await;
    assert_eq!(dup.is_error, Some(false), "{}", text_of(&dup));
    assert!(text_of(&dup).contains("Campaign ID: 2"));
    let dup_del = server
        .manage_campaign(Parameters(ManageCampaignArgs {
            action: "delete".into(),
            campaign_id: Some("2".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(dup_del.is_error, Some(false));

    let paused = server
        .manage_campaign(Parameters(ManageCampaignArgs {
            action: "pause".into(),
            campaign_id: Some("1".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(paused.is_error, Some(false));

    let bad_delay = server
        .manage_campaign(Parameters(ManageCampaignArgs {
            action: "update_delay".into(),
            campaign_id: Some("1".into()),
            min_delay_secs: Some(60),
            max_delay_secs: Some(10),
            ..Default::default()
        }))
        .await;
    assert_eq!(bad_delay.is_error, Some(true));

    let add_sender = server
        .manage_campaign_audience(Parameters(ManageCampaignAudienceArgs {
            action: "add_sender".into(),
            campaign_id: "1".into(),
            account_id: Some("work".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(add_sender.is_error, Some(false));

    let deleted = server
        .manage_campaign(Parameters(ManageCampaignArgs {
            action: "delete".into(),
            campaign_id: Some("1".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(deleted.is_error, Some(false));
    let after = text_of(
        &server
            .list_campaign(Parameters(ListCampaignArgs {
                view: "campaigns".into(),
                ..Default::default()
            }))
            .await,
    );
    assert!(after.contains("No campaigns found."));
}

#[tokio::test]
async fn test_mcp_contacts_groups_and_csv_import() {
    let dir = tempdir().unwrap();
    let archive = Archive::open(dir.path().join("archive.db")).unwrap();
    archive
        .upsert_contact(&Contact {
            id: "6281234567890@s.whatsapp.net".into(),
            full_name: Some("Alice Smith".into()),
            first_name: Some("Alice".into()),
            push_name: Some("~alice".into()),
            phone_number: Some("+6281234567890".into()),
            avatar_url: None,
            updated_at: 1000,
            groups: Vec::new(),
        })
        .unwrap();

    let manager = AccountManager::init(dir.path().to_path_buf(), archive.clone())
        .await
        .unwrap();
    let (sidecar, _worker) = SidecarHandle::new(archive, manager.clone());
    let server = WascheMcpServer::new(manager, Arc::new(sidecar));

    // Create custom contact group via manage_contact
    let grp = server
        .manage_contact(Parameters(ManageContactArgs {
            action: "create_group".into(),
            group_name: Some("VIP".into()),
            color: Some("#53bdeb".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(grp.is_error, Some(false));

    // Add Alice to VIP
    let add = server
        .manage_contact(Parameters(ManageContactArgs {
            action: "add_to_group".into(),
            group_name: Some("VIP".into()),
            contacts: Some(vec!["+6281234567890".into()]),
            ..Default::default()
        }))
        .await;
    assert_eq!(add.is_error, Some(false));

    // List groups via merged list_contact(view: "groups")
    let groups = text_of(
        &server
            .list_contact(Parameters(ListContactArgs {
                view: Some("groups".into()),
                ..Default::default()
            }))
            .await,
    );
    assert!(groups.contains("VIP | Members: 1 | Color: #53bdeb"));

    // Import contacts from CSV into a new group
    let csv_path = dir.path().join("contacts.csv");
    std::fs::write(&csv_path, "phone,name\n+628987654321,Budi\nbadphone,Nope\n").unwrap();
    let imp = server
        .manage_contact(Parameters(ManageContactArgs {
            action: "import".into(),
            file_path: Some(csv_path.to_string_lossy().into_owned()),
            new_group_name: Some("Imported".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(imp.is_error, Some(false));
    assert!(text_of(&imp).contains("Imported: 1 | Skipped (invalid): 1"));

    // Update contact name
    let upd = server
        .manage_contact(Parameters(ManageContactArgs {
            action: "update".into(),
            contact: Some("+628987654321".into()),
            name: Some("Budi Santoso".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(upd.is_error, Some(false));
    assert!(text_of(&upd).contains("Name: Budi Santoso"));
}

#[tokio::test]
async fn test_mcp_error_recovery_formats() {
    let server = setup_test_server().await;

    let bad_edit = server
        .update_message(Parameters(UpdateMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            message_id: "M1".into(),
            action: "edit".into(),
            ..Default::default()
        }))
        .await;
    assert_eq!(bad_edit.is_error, Some(true));
    let txt = text_of(&bad_edit);
    assert!(txt.contains("=== ERROR: Invalid Arguments (update_message) ==="));
    assert!(txt.contains("What failed:"));
    assert!(txt.contains("How to fix:"));

    let bad_send = server
        .send_message(Parameters(SendMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            ..Default::default()
        }))
        .await;
    assert_eq!(bad_send.is_error, Some(true));

    let bad_del = server
        .delete_message(Parameters(DeleteMessageArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            message_id: "M1".into(),
            scope: "invalid".into(),
            ..Default::default()
        }))
        .await;
    assert_eq!(bad_del.is_error, Some(true));

    let bad_group = server
        .manage_group_member(Parameters(ManageGroupMemberArgs {
            chat_id: "6281@s.whatsapp.net".into(),
            action: "add".into(),
            member_ids: Some(vec!["6282@s.whatsapp.net".into()]),
            ..Default::default()
        }))
        .await;
    assert_eq!(bad_group.is_error, Some(true));

    let offline_profile = server
        .manage_profile(Parameters(ManageProfileArgs {
            action: "set_about".into(),
            text: Some("Away".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(offline_profile.is_error, Some(true));
    assert!(text_of(&offline_profile).contains("=== ERROR:"));
}

#[tokio::test]
async fn test_mcp_bridge_mode_instantiation_and_dashboard() {
    let bridge = WascheMcpServer::new_bridge(3030);
    let res = bridge
        .open_dashboard(Parameters(OpenDashboardArgs::default()))
        .await;
    assert_eq!(res.is_error, Some(false));
    assert!(text_of(&res).contains("3030"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_web_put_contact_name() {
    let dir = tempdir().unwrap();
    let archive_path = dir.path().join("archive.db");

    let archive = Archive::open(archive_path).unwrap();
    let account_manager = AccountManager::init(dir.path().to_path_buf(), archive.clone())
        .await
        .unwrap();
    let (sidecar_handle, _worker) = SidecarHandle::new(archive.clone(), account_manager.clone());

    let web = Arc::new(wasche::web::WebDashboard::new(
        account_manager,
        Arc::new(sidecar_handle),
        13888,
        dir.path().to_path_buf(),
    ));

    let bound_port = web.start().await.unwrap();

    let body = serde_json::to_vec(&serde_json::json!({ "name": "Ahmad Yani" })).unwrap();
    let status = tokio::task::spawn_blocking(move || {
        let resp = ureq::put(&format!(
            "http://127.0.0.1:{}/api/contacts/628111222333@s.whatsapp.net",
            bound_port
        ))
        .content_type("application/json")
        .send(body.as_slice())
        .unwrap();
        resp.status()
    })
    .await
    .unwrap();

    assert_eq!(status, 200);

    let contact = archive
        .get_contact("628111222333@s.whatsapp.net")
        .unwrap()
        .unwrap();
    assert_eq!(contact.full_name.as_deref(), Some("Ahmad Yani"));
    assert_eq!(contact.first_name.as_deref(), Some("Ahmad"));
}

#[tokio::test]
async fn test_delivery_log_upsert_on_retry() {
    let dir = tempdir().unwrap();
    let archive = Archive::open(dir.path().join("archive.db")).unwrap();

    let campaign_id = archive
        .create_campaign("default", "Test Campaign", "Hello", None, 10, 20, None, 1000)
        .unwrap();
    let run = archive
        .create_or_get_active_run(campaign_id, 1, 1000)
        .unwrap();

    let mut log = wasche::archive::DeliveryLog {
        id: 0,
        campaign_id,
        run_id: Some(run.id),
        recipient_id: Some(1),
        jid: "6281234567890@s.whatsapp.net".to_string(),
        phone_number: "+6281234567890".to_string(),
        display_name: Some("Test User".to_string()),
        status: "retrying".to_string(),
        error_reason: Some("Retry #1/2 in 30s: Connection timeout".to_string()),
        message_id: None,
        sender_account: Some("default".to_string()),
        timestamp: 1000,
    };

    archive.record_delivery_log(&log).unwrap();
    assert_eq!(archive.list_logs_for_run(run.id, None, None, 10).unwrap().len(), 1);

    log.error_reason = Some("Retry #2/2 in 60s: Connection timeout".to_string());
    log.timestamp = 1030;
    archive.record_delivery_log(&log).unwrap();
    assert_eq!(archive.list_logs_for_run(run.id, None, None, 10).unwrap().len(), 1);

    log.status = "failed".to_string();
    log.error_reason = Some("Permanent failure".to_string());
    log.timestamp = 1090;
    archive.record_delivery_log(&log).unwrap();
    let logs = archive.list_logs_for_run(run.id, None, None, 10).unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].status, "failed");
    assert_eq!(archive.get_run(run.id).unwrap().unwrap().failed_count, 1);
}

#[tokio::test]
async fn test_jid_normalization_and_contact_dedup() {
    use wasche::whatsapp::normalize_user_jid;

    assert_eq!(
        normalize_user_jid("199046115373105:57@lid"),
        Some("199046115373105@lid".to_string())
    );
    assert_eq!(
        normalize_user_jid("6285389229489:2@s.whatsapp.net"),
        Some("6285389229489@s.whatsapp.net".to_string())
    );
    assert_eq!(normalize_user_jid("123456789-987654321@g.us"), None);

    let dir = tempdir().unwrap();
    let archive_path = dir.path().join("archive.db");
    let archive = Archive::open(&archive_path).unwrap();

    let _ = archive.upsert_contact(&Contact {
        id: "199046115373105:57@lid".to_string(),
        full_name: None,
        first_name: None,
        push_name: Some("zhidan".to_string()),
        phone_number: Some("+199046115373105:57@lid".to_string()),
        avatar_url: None,
        updated_at: 1000,
        groups: Vec::new(),
    });
    let _ = archive.upsert_contact(&Contact {
        id: "6285389229489@s.whatsapp.net".to_string(),
        full_name: Some("Zhidan Tavatoni".to_string()),
        first_name: None,
        push_name: None,
        phone_number: Some("+6285389229489".to_string()),
        avatar_url: None,
        updated_at: 1000,
        groups: Vec::new(),
    });

    drop(archive);
    let archive2 = Archive::open(&archive_path).unwrap();
    let contacts = archive2.list_contacts(None, None, None, 50, 0).unwrap();
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].id, "6285389229489@s.whatsapp.net");
    assert_eq!(contacts[0].full_name.as_deref(), Some("Zhidan Tavatoni"));
}

#[tokio::test]
async fn test_account_typing_mutual_exclusion() {
    let dir = tempdir().unwrap();
    let archive = Archive::open(dir.path().join("archive.db")).unwrap();

    let campaign_id = archive
        .create_campaign("Grlossy", "Single Account Campaign", "Hello", None, 10, 20, None, 1000)
        .unwrap();

    let recipients = vec![
        wasche::archive::NewRecipient {
            jid: "6285389229489@s.whatsapp.net".to_string(),
            phone_number: "+6285389229489".to_string(),
            display_name: Some("Zhidan".to_string()),
            custom_fields_json: None,
        },
        wasche::archive::NewRecipient {
            jid: "6281288214415@s.whatsapp.net".to_string(),
            phone_number: "+6281288214415".to_string(),
            display_name: Some("Dicky".to_string()),
            custom_fields_json: None,
        },
    ];
    archive.add_recipients(campaign_id, &recipients).unwrap();

    let r1 = archive
        .claim_next_recipient(campaign_id, "Grlossy", 1000)
        .unwrap()
        .unwrap();
    assert_eq!(r1.status, "typing");
    assert!(archive.claim_next_recipient(campaign_id, "Grlossy", 1001).unwrap().is_none());

    archive
        .update_recipient_status(r1.id, "sent", None, Some(1010))
        .unwrap();
    assert!(archive.claim_next_recipient(campaign_id, "Grlossy", 1011).unwrap().is_some());
}

#[tokio::test]
async fn test_direct_duplicate_campaign_copies_attachments() {
    let dir = tempdir().unwrap();
    let archive = Archive::open(dir.path().join("archive.db")).unwrap();
    let manager = AccountManager::init(dir.path().to_path_buf(), archive.clone())
        .await
        .unwrap();
    let _ = manager.add_account("default", None).await;
    let (sidecar, _worker) = SidecarHandle::new(archive.clone(), manager.clone());
    let server = WascheMcpServer::new(manager, Arc::new(sidecar));

    let created = server
        .manage_campaign(Parameters(ManageCampaignArgs {
            action: "create".into(),
            name: Some("With File".into()),
            template: Some("Hi".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(created.is_error, Some(false), "{}", text_of(&created));

    let src_file = dir.path().join("flyer.txt");
    std::fs::write(&src_file, "flyer payload").unwrap();
    let attached = server
        .manage_campaign_audience(Parameters(ManageCampaignAudienceArgs {
            action: "attach_media".into(),
            campaign_id: "1".into(),
            file_path: Some(src_file.to_string_lossy().into_owned()),
            send_as: Some("document".into()),
            ..Default::default()
        }))
        .await;
    assert_eq!(attached.is_error, Some(false), "{}", text_of(&attached));

    let dup = server
        .manage_campaign(Parameters(ManageCampaignArgs {
            action: "duplicate".into(),
            campaign_id: Some("1".into()),
            name: Some("With File Copy".into()),
            include_recipients: Some(false),
            ..Default::default()
        }))
        .await;
    assert_eq!(dup.is_error, Some(false), "{}", text_of(&dup));

    let copy = archive.get_campaign(2).unwrap().unwrap();
    let attachments = wasche::archive::parse_campaign_attachments(copy.attachment_path.as_deref());
    assert_eq!(attachments.len(), 1, "expected copied attachment on duplicate campaign");
    let copied_path = std::path::PathBuf::from(&attachments[0].file_path);
    assert!(
        copied_path.exists(),
        "copied attachment file should exist at {:?}",
        copied_path
    );
    assert_eq!(std::fs::read_to_string(&copied_path).unwrap(), "flyer payload");
}
