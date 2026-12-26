//! Raw-text formatter for `status`.

use std::collections::BTreeMap;

use crate::account::AccountSummary;
use crate::archive::HistorySyncRunState;
use crate::tools::shared::banner;
use crate::whatsapp::ConnectionStatus;

/// Formats connection state, history sync progress, and archived contact counts cleanly.
pub fn format_status(accounts: &[AccountSummary], contact_counts: &BTreeMap<String, usize>) -> String {
    if accounts.is_empty() {
        return [
            banner("Wasche Status", Some(0)),
            "No WhatsApp accounts are registered yet.".to_string(),
            "Next step: Use manage_account (action: \"add\") or open_dashboard to link a number.".to_string(),
        ]
        .join("\n");
    }

    let mut lines = vec![banner("Wasche Status", Some(accounts.len()))];
    for account in accounts {
        let state = match &account.status {
            ConnectionStatus::Connected { .. } => "Connected",
            ConnectionStatus::Connecting => "Connecting",
            ConnectionStatus::PairingQr { .. } => "Pairing (QR ready)",
            ConnectionStatus::Disconnected => "Disconnected",
            ConnectionStatus::Failed { .. } => "Failed",
        };
        let mut head = format!(
            "Account ID: {} | Active: {} | Connection: {state}",
            account.account_id,
            if account.is_active { "Yes" } else { "No" }
        );
        if let Some(phone) = account.phone_number.as_deref().filter(|s| !s.is_empty()) {
            head.push_str(&format!(" | Phone: {phone}"));
        }
        if let Some(name) = account.push_name.as_deref().filter(|s| !s.is_empty()) {
            head.push_str(&format!(" | Name: {name}"));
        }
        lines.push(head);

        if let Some(sync) = &account.history_sync {
            let sync_state = match sync.state {
                HistorySyncRunState::Receiving => "receiving",
                HistorySyncRunState::Done => "done",
                HistorySyncRunState::Quiet => "quiet",
            };
            let progress = sync
                .progress
                .map(|p| format!(", progress: {p}%"))
                .unwrap_or_default();
            lines.push(format!(
                "  History sync: {sync_state} (parts: {}, messages: {}{progress}, window: {} days)",
                sync.parts, sync.messages, account.link_history_days
            ));
        } else {
            lines.push(format!(
                "  History sync: idle (window: {} days)",
                account.link_history_days
            ));
        }

        let contacts = contact_counts.get(&account.account_id).copied().unwrap_or(0);
        lines.push(format!("  Contacts archived: {contacts}"));

        if let ConnectionStatus::Failed { error } = &account.status {
            lines.push(format!("  Error: {error}"));
        }
    }
    lines.join("\n")
}
