//! Raw-text formatter for `manage_group_member`.

use crate::tools::shared::banner;
use crate::whatsapp::GroupMemberOutcome;

pub fn format_outcomes(
    account_id: &str,
    chat_id: &str,
    action: &str,
    outcomes: &[GroupMemberOutcome],
) -> String {
    let mut lines = vec![
        banner("Group Membership Updated", None),
        format!("Account ID: {account_id}"),
        format!("Chat ID: {chat_id}"),
        format!("Action: {action}"),
    ];
    if action == "leave" {
        lines.push("Status: Left group".to_string());
        return lines.join("\n");
    }
    for item in outcomes {
        lines.push(format!("Member ID: {} | {}", item.member_id, item.status));
    }
    lines.join("\n")
}
