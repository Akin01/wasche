//! MCP (Model Context Protocol) Server implementation using `rmcp`.

use anyhow::Result;
use rmcp::{handler::server::wrapper::Parameters, schemars, tool, tool_router};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::account::AccountManager;
use crate::archive::{
    BroadcastCampaign, ChatKind, ContactGroup, ContactImportEntry, InvalidPhoneEntry,
    MessageAround, MessageSearchSort, NewRecipient, SNIPPET_MATCH_END, SNIPPET_MATCH_START,
};
use crate::import::{ColumnOverrides, ParsedSheet};
use crate::pacing::normalize_phone_number;
use crate::sidecar::SidecarHandle;
use crate::whatsapp::{ConnectionStatus, DeleteScope};

#[derive(Clone)]
pub struct WascheMcpServer {
    account_manager: Option<Arc<AccountManager>>,
    sidecar: Option<Arc<SidecarHandle>>,
    bridge_port: Option<u16>,
    web_port: u16,
}

impl WascheMcpServer {
    pub fn new(account_manager: Arc<AccountManager>, sidecar: Arc<SidecarHandle>) -> Self {
        Self {
            account_manager: Some(account_manager),
            sidecar: Some(sidecar),
            bridge_port: None,
            web_port: 3030,
        }
    }

    pub fn with_web_port(mut self, port: u16) -> Self {
        self.web_port = port;
        self
    }

    pub fn new_bridge(port: u16) -> Self {
        Self {
            account_manager: None,
            sidecar: None,
            bridge_port: Some(port),
            web_port: port,
        }
    }

    fn bridge_url(&self, path: &str) -> Result<String, String> {
        let port = self
            .bridge_port
            .ok_or_else(|| "Not in bridge mode".to_string())?;
        Ok(format!("http://127.0.0.1:{}{}", port, path))
    }

    fn bridge_agent() -> ureq::Agent {
        ureq::config::Config::builder()
            .http_status_as_error(false)
            .build()
            .into()
    }

    /// Reads a daemon response, turning 4xx/5xx into the daemon's `{"error": ...}` message.
    fn read_bridge_response(
        resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<String, String> {
        use std::io::Read;
        let mut resp = resp.map_err(|e| format!("Daemon communication failed: {}", e))?;
        let mut bytes = Vec::new();
        resp.body_mut()
            .as_reader()
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if resp.status().is_client_error() || resp.status().is_server_error() {
            if let Some(err) = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|val| val.get("error")?.as_str().map(ToString::to_string))
            {
                return Err(err);
            }
            return Err(
                String::from_utf8(bytes).unwrap_or_else(|_| format!("HTTP {}", resp.status()))
            );
        }
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }

    fn bridge_get(&self, path: &str) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        Self::read_bridge_response(Self::bridge_agent().get(&url).call())
    }

    fn bridge_post_json(&self, path: &str, body: &serde_json::Value) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        let bytes = serde_json::to_vec(body).map_err(|e| e.to_string())?;
        Self::read_bridge_response(
            Self::bridge_agent()
                .post(&url)
                .content_type("application/json")
                .send(bytes.as_slice()),
        )
    }

    fn bridge_put_json(&self, path: &str, body: &serde_json::Value) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        let bytes = serde_json::to_vec(body).map_err(|e| e.to_string())?;
        Self::read_bridge_response(
            Self::bridge_agent()
                .put(&url)
                .content_type("application/json")
                .send(bytes.as_slice()),
        )
    }

    fn bridge_post_empty(&self, path: &str) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        Self::read_bridge_response(Self::bridge_agent().post(&url).send(&[]))
    }

    fn bridge_delete(&self, path: &str) -> Result<String, String> {
        let url = self.bridge_url(path)?;
        Self::read_bridge_response(Self::bridge_agent().delete(&url).call())
    }

    /// Resolves an optional `group_id` / `group_name` pair to a group id in either mode.
    fn resolve_group(
        &self,
        group_id: Option<i64>,
        group_name: Option<&str>,
    ) -> Result<Option<i64>, String> {
        if group_id.is_some() {
            return Ok(group_id);
        }
        let Some(name) = group_name.map(str::trim).filter(|n| !n.is_empty()) else {
            return Ok(None);
        };
        let found = if self.bridge_port.is_some() {
            let json: serde_json::Value =
                serde_json::from_str(&self.bridge_get("/api/contact-groups")?)
                    .map_err(|e| e.to_string())?;
            json["groups"].as_array().and_then(|groups| {
                groups
                    .iter()
                    .find(|g| {
                        g["name"]
                            .as_str()
                            .is_some_and(|n| n.eq_ignore_ascii_case(name))
                    })
                    .and_then(|g| g["id"].as_i64())
            })
        } else {
            self.sidecar
                .as_ref()
                .unwrap()
                .archive()
                .find_contact_group_by_name(name)
                .map_err(|e| e.to_string())?
                .map(|g| g.id)
        };
        found
            .map(Some)
            .ok_or_else(|| format!("Contact group '{}' not found", name))
    }

    fn require_group(
        &self,
        group_id: Option<i64>,
        group_name: Option<&str>,
    ) -> Result<i64, String> {
        self.resolve_group(group_id, group_name)?
            .ok_or_else(|| "Provide either group_id or group_name".to_string())
    }
}

/// Parses a `{"group": ContactGroup}` daemon response.
fn group_from_response(json: &str) -> Result<ContactGroup, String> {
    let val: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    serde_json::from_value(val["group"].clone()).map_err(|e| e.to_string())
}

/// Describes rejected rows, using sheet line numbers when the rows came from a file.
fn describe_invalid(invalid: &[InvalidPhoneEntry], lines: Option<&[usize]>) -> String {
    if invalid.is_empty() {
        return String::new();
    }
    const SHOWN: usize = 20;
    let mut text = format!(" {} invalid row(s) skipped:", invalid.len());
    for entry in invalid.iter().take(SHOWN) {
        let label = match lines.and_then(|l| l.get(entry.row)) {
            Some(line) => format!("line {}", line),
            None => format!("#{}", entry.row + 1),
        };
        text.push_str(&format!(
            "\n- {}: '{}' ({})",
            label, entry.phone, entry.reason
        ));
    }
    if invalid.len() > SHOWN {
        text.push_str(&format!("\n- … and {} more", invalid.len() - SHOWN));
    }
    text
}

fn parse_sheet(
    file_path: &str,
    phone_column: Option<&str>,
    name_column: Option<&str>,
) -> Result<ParsedSheet, String> {
    crate::import::parse_file(
        std::path::Path::new(file_path),
        ColumnOverrides {
            phone_column,
            name_column,
        },
    )
    .map_err(|e| format!("{:#}", e))
}

fn validated_country_code(raw: Option<&str>) -> Result<Option<String>, String> {
    match raw.map(str::trim).filter(|c| !c.is_empty()) {
        Some(code) => crate::pacing::parse_country_code(code)
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "Invalid default country code '{}' (expected 1-3 digits, e.g. 62)",
                    code
                )
            }),
        None => Ok(None),
    }
}

fn recipients_summary(
    campaign_id: i64,
    added: u64,
    seeded: u64,
    invalid: &[InvalidPhoneEntry],
    lines: Option<&[usize]>,
) -> String {
    format!(
        "Added {} recipient(s) to campaign #{} ({} new contact(s) saved to the contacts archive).{}",
        added,
        campaign_id,
        seeded,
        describe_invalid(invalid, lines)
    )
}

/// Parses `{"added", "seeded", "invalid"}` from the daemon's recipients endpoint.
fn recipients_response(json: &str) -> Result<(u64, u64, Vec<InvalidPhoneEntry>), String> {
    let val: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let invalid = serde_json::from_value(val["invalid"].clone()).unwrap_or_default();
    Ok((
        val["added"].as_u64().unwrap_or(0),
        val["seeded"].as_u64().unwrap_or(0),
        invalid,
    ))
}

#[derive(Debug, Deserialize, schemars::JsonSchema, Default)]
pub struct AccountOptionalParams {
    #[schemars(
        description = "Optional account ID (e.g. 'default', 'work', 'sales'). Defaults to active account."
    )]
    pub account_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct AccountRequiredParams {
    #[schemars(
        description = "Account ID identifier (e.g. 'work', 'sales', 'support', 'second_number')"
    )]
    pub account_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LinkAccountParams {
    #[schemars(
        description = "Account ID identifier (e.g. 'work', 'sales', 'support', 'second_number')"
    )]
    pub account_id: String,
    #[schemars(
        description = "Optional days of history (1-3650) to ask the phone for when the number is linked, e.g. 730 for two years. Defaults to the account's setting, 365 when never set. The phone may send less."
    )]
    pub link_history_days: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RenameAccountParams {
    #[schemars(description = "Existing account ID to rename (e.g. 'work')")]
    pub old_account_id: String,
    #[schemars(description = "New account ID identifier (e.g. 'sales')")]
    pub new_account_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendDirectParams {
    #[schemars(
        description = "Target phone number (e.g. +628123456789 or 628123456789) or JID; a group chat JID (…@g.us) from whatsapp_list_chats sends to that group"
    )]
    pub recipient: String,
    #[schemars(
        description = "Optional text content of the message, or caption when sending an attachment"
    )]
    pub message: Option<String>,
    #[schemars(
        description = "Optional local file path to media or document to send (e.g. 'C:/promo.jpg', 'catalog.pdf')"
    )]
    pub attachment_path: Option<String>,
    #[schemars(
        description = "Optional delivery mode: 'media' (inline playable photo/video, 16MB limit) or 'document' (raw uncompressed file up to 100MB)"
    )]
    pub send_as: Option<String>,
    #[schemars(description = "Optional account ID to send from. Defaults to active account.")]
    pub account_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendMediaParams {
    #[schemars(
        description = "Target phone number (e.g. +628123456789 or 628123456789) or JID; a group chat JID (…@g.us) from whatsapp_list_chats sends to that group"
    )]
    pub recipient: String,
    #[schemars(
        description = "Local file path to photo, video, or audio file to send (e.g. 'photo.jpg', 'video.mp4')"
    )]
    pub file_path: String,
    #[schemars(description = "Optional caption text")]
    pub caption: Option<String>,
    #[schemars(description = "Optional account ID to send from. Defaults to active account.")]
    pub account_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendDocumentParams {
    #[schemars(
        description = "Target phone number (e.g. +628123456789 or 628123456789) or JID; a group chat JID (…@g.us) from whatsapp_list_chats sends to that group"
    )]
    pub recipient: String,
    #[schemars(
        description = "Local file path to document or raw uncompressed file (e.g. 'invoice.pdf', 'raw_video.mp4')"
    )]
    pub file_path: String,
    #[schemars(description = "Optional caption text")]
    pub caption: Option<String>,
    #[schemars(description = "Optional custom file name to display in WhatsApp")]
    pub file_name: Option<String>,
    #[schemars(description = "Optional account ID to send from. Defaults to active account.")]
    pub account_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListContactsParams {
    #[schemars(description = "Optional search query to filter contacts by name or phone")]
    pub query: Option<String>,
    #[schemars(
        description = "Optional account ID to filter contacts for a specific account (e.g. 'Akin', 'Lingga')"
    )]
    pub account_id: Option<String>,
    #[schemars(description = "Maximum number of contacts to return (default: 50)")]
    pub limit: Option<usize>,
    #[schemars(
        description = "Number of matching contacts to skip, for paging through large lists (default: 0). The response's `total` is the number of matches."
    )]
    #[serde(default)]
    pub offset: Option<usize>,
    #[schemars(description = "Optional contact group ID: only list members of this group")]
    #[serde(default)]
    pub group_id: Option<i64>,
    #[schemars(
        description = "Optional contact group name (case-insensitive): only list members of this group. Ignored when group_id is given."
    )]
    #[serde(default)]
    pub group_name: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateContactParams {
    #[schemars(
        description = "WhatsApp JID (e.g. '123456789@s.whatsapp.net') or phone number (e.g. '+1234567890') of the contact to update."
    )]
    pub jid_or_phone: String,
    #[schemars(description = "Custom display name to assign to this contact.")]
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct RecipientInput {
    #[schemars(description = "Phone number with country code (e.g. +14155552671)")]
    pub phone: String,
    #[schemars(description = "Optional contact or recipient display name")]
    pub name: Option<String>,
    #[schemars(
        description = "Optional key-value JSON object with custom variables (e.g. {\"promo\": \"SAVE20\"})"
    )]
    pub custom_fields: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ScheduleBroadcastParams {
    #[schemars(description = "Descriptive campaign name")]
    pub name: String,
    #[schemars(
        description = "Message template supporting {name}, {first_name}, {phone}, {sender_name} (profile name of the sending account), {sender_first_name}, {device_name} (the sending account's device name in Wasche), and custom variables such as {invoice_no}"
    )]
    pub template: String,
    #[schemars(description = "List of recipient targets")]
    pub recipients: Vec<RecipientInput>,
    #[schemars(
        description = "Optional local file path to media or document to attach to every broadcast message (e.g. 'promo.jpg', 'catalog.pdf')"
    )]
    pub attachment_path: Option<String>,
    #[schemars(
        description = "Optional delivery mode: 'media' (inline playable photo/video, 16MB limit) or 'document' (raw uncompressed file up to 100MB)"
    )]
    pub send_as: Option<String>,
    #[schemars(
        description = "Optional single account ID or comma-separated accounts (e.g. 'sales, support' or 'all')."
    )]
    pub account_id: Option<String>,
    #[schemars(
        description = "Optional list of account IDs to load-balance across (e.g. ['sales', 'support'])"
    )]
    pub account_ids: Option<Vec<String>>,
    #[schemars(
        description = "Optional UNIX timestamp in seconds to start sending in the future (omit for immediate start)"
    )]
    pub scheduled_at: Option<i64>,
    #[schemars(description = "Minimum random delay in seconds between messages (default: 25)")]
    pub min_delay_secs: Option<u32>,
    #[schemars(description = "Maximum random delay in seconds between messages (default: 90)")]
    pub max_delay_secs: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetBroadcastStatusParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ControlBroadcastParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "Action to apply: 'pause', 'resume', 'abort', 'delete', 'rerun' (every recipient), 'retry_failed', 'resend_aborted', or 'send_new' (only recipients added after the campaign already had targets; completed, failed or aborted campaigns)"
    )]
    pub action: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DeleteBroadcastParams {
    #[schemars(description = "ID of the broadcast campaign to permanently delete")]
    pub campaign_id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateCampaignTemplateParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "New message template content supporting {name}, {first_name}, {phone}, {sender_name} (profile name of the sending account), {sender_first_name}, {device_name} (the sending account's device name in Wasche), and custom variables such as {invoice_no}"
    )]
    pub template: String,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListBroadcastsParams {
    #[schemars(
        description = "Optional status filter: 'scheduled', 'running', 'paused', 'completed', or 'aborted'"
    )]
    pub status: Option<String>,
    #[schemars(description = "Optional account ID filter")]
    pub account_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PairWithPhoneParams {
    #[schemars(
        description = "Phone number with country code (e.g. +628123456789 or 628123456789) to link with WhatsApp"
    )]
    pub phone_number: String,
    #[schemars(description = "Optional account ID to pair (defaults to active account)")]
    pub account_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct AddCampaignRecipientsParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "Optional list of recipient targets to add. Required unless group_id or group_name is given."
    )]
    #[serde(default)]
    pub recipients: Option<Vec<RecipientInput>>,
    #[schemars(description = "Optional contact group ID whose members are all queued")]
    #[serde(default)]
    pub group_id: Option<i64>,
    #[schemars(
        description = "Optional contact group name (case-insensitive) whose members are all queued"
    )]
    #[serde(default)]
    pub group_name: Option<String>,
    #[schemars(
        description = "Optional default country dialing code (e.g. '62', '1', '44') applied to local numbers that start with a trunk 0 (e.g. '0812...')"
    )]
    #[serde(default)]
    pub default_country_code: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct DeleteCampaignRecipientsParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(description = "List of recipient IDs to remove from the campaign")]
    pub recipient_ids: Vec<i64>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ResendRecipientParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(description = "ID of the recipient to resend")]
    pub recipient_id: i64,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct RenameCampaignParams {
    #[schemars(description = "ID of the broadcast campaign to rename")]
    pub campaign_id: i64,
    #[schemars(description = "New descriptive campaign name")]
    pub new_name: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct DuplicateCampaignParams {
    #[schemars(description = "ID of the broadcast campaign to copy")]
    pub campaign_id: i64,
    #[schemars(
        description = "true copies every target recipient (with its template variables, reset to queued); false starts the copy with no recipients"
    )]
    pub include_recipients: bool,
    #[schemars(description = "Name of the copy. Defaults to '<original name> (copy)'")]
    pub new_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct AttachCampaignMediaParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "Local file path to photo, video, or document (e.g. 'promo.jpg', 'catalog.pdf')"
    )]
    pub file_path: String,
    #[schemars(
        description = "Optional delivery mode: 'media' (inline playable) or 'document' (raw uncompressed file)"
    )]
    pub send_as: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct RemoveCampaignAttachmentsParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(description = "Optional file name to remove (omit to remove all attached files)")]
    pub file_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct GetContactAvatarParams {
    #[schemars(description = "WhatsApp JID or phone number of the contact")]
    pub jid: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ListCampaignRunsParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct CampaignIdParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct GetRunLogsParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "Optional specific execution run ID (from 'whatsapp_list_campaign_runs'). Defaults to latest run."
    )]
    pub run_id: Option<i64>,
    #[schemars(
        description = "Optional search query to filter logs by contact name or phone number"
    )]
    pub query: Option<String>,
    #[schemars(description = "Optional status filter (e.g. 'sent', 'failed', 'retrying')")]
    pub status: Option<String>,
    #[schemars(description = "Maximum number of log entries to return (default: 100)")]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct GetCampaignLogsParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "Optional search query to filter logs by contact name or phone number"
    )]
    pub query: Option<String>,
    #[schemars(description = "Optional status filter (e.g. 'sent', 'failed', 'retrying')")]
    pub status: Option<String>,
    #[schemars(description = "Maximum number of log entries to return (default: 100)")]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct UpdateCampaignDelayRangeParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(description = "Minimum random delay in seconds between messages (e.g. 15)")]
    pub min_delay_secs: u32,
    #[schemars(description = "Maximum random delay in seconds between messages (e.g. 45)")]
    pub max_delay_secs: u32,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ListCampaignRecipientsParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "Optional search query to filter recipients by contact name, phone number, or JID"
    )]
    pub query: Option<String>,
    #[schemars(
        description = "Optional status filter (e.g. 'queued', 'typing', 'sent', 'failed', 'aborted'), or 'new' for recipients added after the campaign already had targets and not sent to yet"
    )]
    pub status: Option<String>,
    #[schemars(description = "Maximum number of recipients to return (default: 50)")]
    pub limit: Option<usize>,
    #[schemars(description = "Offset for pagination (default: 0)")]
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SetCampaignAttachmentModeParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(description = "Exact file name of the attachment")]
    pub file_name: String,
    #[schemars(
        description = "Delivery mode: 'media' (inline compressed, max 16MB) or 'document' (raw uncompressed file up to 100MB)"
    )]
    pub send_as: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct CampaignSenderParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "Account ID identifier to add or remove (e.g. 'Grlossy', 'sales', 'support')"
    )]
    pub account_id: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct CreateContactGroupParams {
    #[schemars(description = "Unique group name (e.g. 'VIP Clients', 'October Leads')")]
    pub name: String,
    #[schemars(description = "Optional description of the group")]
    #[serde(default)]
    pub description: Option<String>,
    #[schemars(
        description = "Optional badge color as a hex value like '#53bdeb'; omitted picks one automatically"
    )]
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct UpdateContactGroupParams {
    #[schemars(description = "ID of the group to update (or use group_name)")]
    #[serde(default)]
    pub group_id: Option<i64>,
    #[schemars(description = "Current name of the group to update (case-insensitive)")]
    #[serde(default)]
    pub group_name: Option<String>,
    #[schemars(description = "Optional new unique name for the group")]
    #[serde(default)]
    pub new_name: Option<String>,
    #[schemars(description = "Optional new description; an empty string clears it")]
    #[serde(default)]
    pub description: Option<String>,
    #[schemars(
        description = "Optional new badge color as a hex value like '#53bdeb'; an empty string goes back to the automatic color"
    )]
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ContactGroupRefParams {
    #[schemars(description = "ID of the contact group (or use group_name)")]
    #[serde(default)]
    pub group_id: Option<i64>,
    #[schemars(description = "Name of the contact group (case-insensitive)")]
    #[serde(default)]
    pub group_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ContactGroupMembersParams {
    #[schemars(description = "ID of the contact group (or use group_name)")]
    #[serde(default)]
    pub group_id: Option<i64>,
    #[schemars(description = "Name of the contact group (case-insensitive)")]
    #[serde(default)]
    pub group_name: Option<String>,
    #[schemars(
        description = "Contacts to add or remove, each a WhatsApp JID / contact ID (e.g. '628123456789@s.whatsapp.net') or an international phone number (e.g. '+628123456789'). Unknown phone numbers are created as contacts when adding."
    )]
    pub contacts: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct DeleteContactsParams {
    #[schemars(
        description = "Contacts to delete from the contacts archive, each a WhatsApp JID / contact ID (e.g. '628123456789@s.whatsapp.net') or an international phone number (e.g. '+628123456789')."
    )]
    pub contacts: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ImportContactInput {
    #[schemars(
        description = "Phone number, international (e.g. +14155552671) or local with default_country_code"
    )]
    pub phone: String,
    #[schemars(description = "Optional contact name; saved as the contact's custom name")]
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ImportContactsParams {
    #[schemars(
        description = "Local path to a .csv, .xlsx, or .xls file whose first row holds column headers (or use 'contacts')"
    )]
    #[serde(default)]
    pub file_path: Option<String>,
    #[schemars(description = "Inline list of contacts to import (or use 'file_path')")]
    #[serde(default)]
    pub contacts: Option<Vec<ImportContactInput>>,
    #[schemars(
        description = "Optional header of the phone column in the file; auto-detected (phone, phone_number, mobile, whatsapp, msisdn, tel, ...) when omitted"
    )]
    #[serde(default)]
    pub phone_column: Option<String>,
    #[schemars(
        description = "Optional header of the name column in the file; auto-detected (name, full_name, display_name, first_name, ...) when omitted"
    )]
    #[serde(default)]
    pub name_column: Option<String>,
    #[schemars(
        description = "Optional default country dialing code (e.g. '62', '1', '44') for local numbers starting with a trunk 0 (e.g. '0812...')"
    )]
    #[serde(default)]
    pub default_country_code: Option<String>,
    #[schemars(description = "Optional managed account ID to link the imported contacts to")]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(description = "Optional existing contact group ID to add the imported contacts to")]
    #[serde(default)]
    pub group_id: Option<i64>,
    #[schemars(
        description = "Optional existing contact group name to add the imported contacts to"
    )]
    #[serde(default)]
    pub group_name: Option<String>,
    #[schemars(
        description = "Optional name of a NEW contact group to create and add the imported contacts to (cannot be combined with group_id/group_name)"
    )]
    #[serde(default)]
    pub new_group_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ImportCampaignRecipientsParams {
    #[schemars(description = "ID of the broadcast campaign")]
    pub campaign_id: i64,
    #[schemars(
        description = "Local path to a .csv, .xlsx, or .xls file whose first row holds column headers. Columns other than phone and name become template variables (e.g. 'Invoice No' -> {invoice_no})."
    )]
    pub file_path: String,
    #[schemars(description = "Optional header of the phone column; auto-detected when omitted")]
    #[serde(default)]
    pub phone_column: Option<String>,
    #[schemars(description = "Optional header of the name column; auto-detected when omitted")]
    #[serde(default)]
    pub name_column: Option<String>,
    #[schemars(
        description = "Optional default country dialing code (e.g. '62', '1', '44') for local numbers starting with a trunk 0"
    )]
    #[serde(default)]
    pub default_country_code: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema, Default)]
pub struct ListChatsParams {
    #[schemars(
        description = "Optional account ID; omit (or 'all') to list the chats of every account"
    )]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(
        description = "Optional chat kind: 'group' for group chats, 'personal' for 1:1 chats; omit for both"
    )]
    #[serde(default)]
    pub kind: Option<String>,
    #[schemars(
        description = "Optional search text matched against group subjects, contact names, phone numbers and JIDs"
    )]
    #[serde(default)]
    pub query: Option<String>,
    #[schemars(
        description = "Refresh the group chat list from WhatsApp first (connected accounts only; others are served from the local cache)"
    )]
    #[serde(default)]
    pub refresh: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetGroupChatParams {
    #[schemars(description = "Optional account ID. Defaults to the active account.")]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(description = "Group chat JID (…@g.us) from whatsapp_list_chats")]
    pub group_jid: String,
    #[schemars(
        description = "Fetch the metadata from WhatsApp even when the cached copy is younger than 10 minutes"
    )]
    #[serde(default)]
    pub refresh: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetChatMessagesParams {
    #[schemars(description = "Optional account ID. Defaults to the active account.")]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(
        description = "Chat JID from whatsapp_list_chats (group …@g.us or personal …@s.whatsapp.net), or a phone number for a personal chat"
    )]
    pub chat: String,
    #[schemars(
        description = "Optional unix-millisecond timestamp; only messages older than it are returned (page with the oldest timestamp_ms of the previous page)"
    )]
    #[serde(default)]
    pub before_ms: Option<i64>,
    #[schemars(description = "Optional page size, 1-200 (default 50)")]
    #[serde(default)]
    pub limit: Option<usize>,
    #[schemars(
        description = "Optional message_id (from a page or a whatsapp_search_messages hit); returns the messages around it, about half older and half newer. Cannot be combined with before_ms or around_ms"
    )]
    #[serde(default)]
    pub around_message_id: Option<String>,
    #[schemars(
        description = "Optional unix-millisecond time; returns the messages around the last one sent at or before it (else the first one after it). Cannot be combined with before_ms or around_message_id"
    )]
    #[serde(default)]
    pub around_ms: Option<i64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchMessagesParams {
    #[schemars(
        description = "Words to find, at least 2 characters. Every word must match the start of a word in the message or file name, accents ignored: 'meet tom' finds 'Meeting tomorrow'"
    )]
    pub q: String,
    #[schemars(
        description = "Optional account ID; omit (or 'all') to search every account. With `chat`, defaults to the active account."
    )]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(
        description = "Optional chat kind: 'group' for group chats, 'personal' for 1:1 chats; omit for both"
    )]
    #[serde(default)]
    pub kind: Option<String>,
    #[schemars(
        description = "Optional chat JID from whatsapp_list_chats, or a phone number for a personal chat, to search that chat only"
    )]
    #[serde(default)]
    pub chat: Option<String>,
    #[schemars(
        description = "Optional hit order: 'relevance' (default) for best match first, 'recent' for newest message first"
    )]
    #[serde(default)]
    pub sort: Option<String>,
    #[schemars(description = "Optional page size, 1-100 (default 30)")]
    #[serde(default)]
    pub limit: Option<usize>,
    #[schemars(description = "Optional number of hits to skip, for paging (default 0)")]
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SyncChatHistoryParams {
    #[schemars(description = "Optional account ID. Defaults to the active account.")]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(
        description = "Chat JID from whatsapp_list_chats (group …@g.us or personal …@s.whatsapp.net), or a phone number for a personal chat"
    )]
    pub chat: String,
    #[schemars(description = "Optional number of older messages to request, 1-200 (default 50)")]
    #[serde(default)]
    pub count: Option<i64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RequestFullHistorySyncParams {
    #[schemars(description = "Optional account ID. Defaults to the active account.")]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(
        description = "Optional length of the period to sync in days (1-3650), counted from `from`. Leave it out with `from` to sync from that date until today; give it alone for the last N days, e.g. 30, 90 or 365."
    )]
    #[serde(default)]
    pub days: Option<u32>,
    #[schemars(
        description = "Optional unix timestamp in seconds of a past date: the history of every chat since that day is requested (until today, unless `days` ends the period sooner). Defaults to what the phone shares."
    )]
    #[serde(default)]
    pub from: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MarkChatReadParams {
    #[schemars(description = "Optional account ID. Defaults to the active account.")]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(
        description = "Chat JID from whatsapp_list_chats (group …@g.us or personal …@s.whatsapp.net), or a phone number for a personal chat"
    )]
    pub jid: String,
    #[schemars(
        description = "true (default) marks the chat read and sends read receipts; false marks it unread"
    )]
    #[serde(default)]
    pub read: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DeleteMessageParams {
    #[schemars(description = "Optional account ID. Defaults to the active account.")]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(
        description = "Chat JID from whatsapp_list_chats (group …@g.us or personal …@s.whatsapp.net), or a phone number for a personal chat"
    )]
    pub jid: String,
    #[schemars(description = "The message's `message_id` from whatsapp_get_chat_messages")]
    pub message_id: String,
    #[schemars(
        description = "'everyone' deletes it for everyone in the chat; 'me' deletes it for this number only, on all its devices"
    )]
    pub scope: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EditMessageParams {
    #[schemars(description = "Optional account ID. Defaults to the active account.")]
    #[serde(default)]
    pub account_id: Option<String>,
    #[schemars(
        description = "Chat JID from whatsapp_list_chats (group …@g.us or personal …@s.whatsapp.net), or a phone number for a personal chat"
    )]
    pub jid: String,
    #[schemars(description = "The message's `message_id` from whatsapp_get_chat_messages")]
    pub message_id: String,
    #[schemars(
        description = "The new text, or the new caption of a photo, video or document. Must not be empty."
    )]
    pub text: String,
}

/// What `whatsapp_add_account` answers; `kept_phone` is the number of a login that was kept in
/// the account's folder and is used again.
fn account_added(account_id: &str, kept_phone: Option<&str>) -> String {
    match kept_phone {
        Some(phone) => format!(
            "Account '{account_id}' registered successfully. It uses the login that was kept in the folder accounts/{account_id}, linked to +{phone}, and connects without a QR or pairing code. To link another number, call 'whatsapp_reset_account_pairing' first."
        ),
        None => format!(
            "Account '{account_id}' registered successfully. You can now call 'whatsapp_get_qr_code' or 'whatsapp_pair_with_phone' for account '{account_id}'."
        ),
    }
}

#[tool_router(server_handler)]
impl WascheMcpServer {
    #[tool(
        description = "List all managed WhatsApp accounts/numbers, their connection state, phone number, which account is active, the days of history asked for at linking (`link_history_days`), and the history the phone is sending or sent last (`history_sync`: `state` receiving, done or quiet, `progress` percent when the phone reports it, `parts` received, `messages` new messages stored)."
    )]
    pub async fn whatsapp_list_accounts(&self) -> Result<String, String> {
        if self.bridge_port.is_some() {
            return self.bridge_get("/api/accounts");
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let accounts = account_manager.list_accounts().await;
        serde_json::to_string_pretty(&accounts).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Create and register a new WhatsApp account/number connection (e.g. 'work', 'sales'). Begins pairing process immediately. `link_history_days` sets how far back the phone is asked to send history when the number is linked (365 days by default)."
    )]
    pub async fn whatsapp_add_account(
        &self,
        Parameters(params): Parameters<LinkAccountParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let body = serde_json::json!({
                "account_id": params.account_id,
                "link_history_days": params.link_history_days,
            });
            let answer = self.bridge_post_json("/api/accounts/add", &body)?;
            let answer: serde_json::Value =
                serde_json::from_str(&answer).map_err(|e| e.to_string())?;
            return Ok(account_added(
                &params.account_id,
                answer["phone_number"].as_str(),
            ));
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let engine = account_manager
            .add_account(&params.account_id, params.link_history_days)
            .await
            .map_err(|e| e.to_string())?;

        Ok(account_added(
            &params.account_id,
            engine.read_stored_identity().0.as_deref(),
        ))
    }

    #[tool(description = "Switch the default active WhatsApp account for subsequent operations.")]
    pub async fn whatsapp_set_active_account(
        &self,
        Parameters(params): Parameters<AccountRequiredParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let _ =
                self.bridge_post_empty(&format!("/api/accounts/{}/set-active", params.account_id))?;
            return Ok(format!(
                "Active WhatsApp account switched to '{}'.",
                params.account_id
            ));
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        account_manager
            .set_active_account(&params.account_id)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Active WhatsApp account switched to '{}'.",
            params.account_id
        ))
    }

    #[tool(description = "Remove or reset a WhatsApp account/number connection.")]
    pub async fn whatsapp_remove_account(
        &self,
        Parameters(params): Parameters<AccountRequiredParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let _ =
                self.bridge_post_empty(&format!("/api/accounts/{}/remove", params.account_id))?;
            return Ok(format!(
                "Account '{}' removed successfully.",
                params.account_id
            ));
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        account_manager
            .remove_account(&params.account_id)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Account '{}' removed successfully.",
            params.account_id
        ))
    }

    #[tool(description = "Rename an existing WhatsApp account identifier.")]
    pub async fn whatsapp_rename_account(
        &self,
        Parameters(params): Parameters<RenameAccountParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let _ = self.bridge_post_empty(&format!(
                "/api/accounts/{}/rename?new_id={}",
                params.old_account_id, params.new_account_id
            ))?;
            return Ok(format!(
                "Account '{}' renamed to '{}' successfully.",
                params.old_account_id, params.new_account_id
            ));
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        account_manager
            .rename_account(&params.old_account_id, &params.new_account_id)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Account '{}' renamed to '{}' successfully.",
            params.old_account_id, params.new_account_id
        ))
    }

    #[tool(
        description = "Check the WhatsApp connection status, device pairing state, and linked phone number for an account."
    )]
    pub async fn whatsapp_get_status(
        &self,
        Parameters(params): Parameters<AccountOptionalParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let json = self.bridge_get("/api/accounts")?;
            let accounts: Vec<crate::account::AccountSummary> =
                serde_json::from_str(&json).map_err(|e| e.to_string())?;
            let target = params.account_id.as_deref();
            let acc = if let Some(id) = target {
                accounts.iter().find(|a| a.account_id == id).cloned()
            } else {
                accounts
                    .iter()
                    .find(|a| a.is_active)
                    .or_else(|| accounts.first())
                    .cloned()
            }
            .ok_or_else(|| "Account not found".to_string())?;
            return serde_json::to_string_pretty(&acc.status).map_err(|e| e.to_string());
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let engine = account_manager
            .get_account(params.account_id.as_deref())
            .await
            .map_err(|e| e.to_string())?;

        let status = engine.get_status().await;
        serde_json::to_string_pretty(&status).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Retrieve the WhatsApp pairing QR code (raw code, deep link, ASCII art, and local HTML preview file) for an account."
    )]
    pub async fn whatsapp_get_qr_code(
        &self,
        Parameters(params): Parameters<AccountOptionalParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let id = params.account_id.as_deref().unwrap_or("default");
            return self.bridge_get(&format!("/api/accounts/{}/qr", id));
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let engine = account_manager
            .get_account(params.account_id.as_deref())
            .await
            .map_err(|e| e.to_string())?;

        let qr_opt = engine.get_qr_info().await;
        match qr_opt {
            Some(qr) => {
                let html_note = qr
                    .html_path
                    .map(|p| format!("HTML QR Viewer: file://{}\n\n", p))
                    .unwrap_or_default();
                let response = format!(
                    "{}WhatsApp Pairing QR Code:\n\n{}\n\nDeep Link:\n{}\n\nRaw Code:\n{}",
                    html_note, qr.ascii_qr, qr.deep_link, qr.raw_code
                );
                Ok(response)
            }
            None => {
                let status = engine.get_status().await;
                if matches!(status, ConnectionStatus::Connected { .. }) {
                    Ok("WhatsApp is already connected and authenticated on this account. No QR code needed.".to_string())
                } else if let Some(error) = engine.failure().await {
                    Ok(format!("No QR code: the account is not started. {error}"))
                } else if let (Some(phone), _) = engine.read_stored_identity() {
                    Ok(format!(
                        "No QR code: this account is linked to +{phone} but offline, and connects again by itself. If the number was unlinked on the phone, call 'whatsapp_reset_account_pairing' to link it again."
                    ))
                } else {
                    Ok(format!(
                        "No active QR code available yet. Current status: {:?}",
                        status
                    ))
                }
            }
        }
    }

    #[tool(
        description = "Request an 8-character pairing code to link WhatsApp by phone number instead of scanning a QR code."
    )]
    pub async fn whatsapp_pair_with_phone(
        &self,
        Parameters(params): Parameters<PairWithPhoneParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let id = params.account_id.as_deref().unwrap_or("default");
            let body = serde_json::json!({ "phone": params.phone_number });
            return self.bridge_post_json(&format!("/api/accounts/{}/pair-phone", id), &body);
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let engine = account_manager
            .get_account(params.account_id.as_deref())
            .await
            .map_err(|e| e.to_string())?;

        let normalized = match normalize_phone_number(&params.phone_number) {
            Some((e164, _)) => e164,
            None => params.phone_number,
        };
        let digits: String = normalized.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() < 7 || digits.len() > 15 {
            return Err("Invalid phone number digits for WhatsApp pairing".to_string());
        }
        let code = engine
            .pair_with_phone(&digits)
            .await
            .map_err(|e| format!("Failed to pair with phone number: {}", e))?;

        Ok(format!(
            "Pairing code requested successfully!\n\nYour 8-character pairing code is: {}\n\nInstructions on your phone:\n1. Open WhatsApp\n2. Go to Settings > Linked Devices > Link a Device\n3. Tap 'Link with phone number instead'\n4. Enter the code: {}",
            code, code
        ))
    }

    #[tool(
        description = "Send an immediate direct message, media (photo/video), or document attachment to a phone number or WhatsApp JID from a specific account. The recipient may be a group chat JID from whatsapp_list_chats; sending is refused when the number has left the group, is not a participant, or is a plain member of an announcement-only group."
    )]
    pub async fn whatsapp_send_direct(
        &self,
        Parameters(params): Parameters<SendDirectParams>,
    ) -> Result<String, String> {
        let account_manager = match self.account_manager.as_ref() {
            Some(m) => m,
            None => {
                let mut body_map = serde_json::Map::new();
                body_map.insert(
                    "recipient".to_string(),
                    serde_json::Value::String(params.recipient.clone()),
                );
                if let Some(ref m) = params.message {
                    body_map.insert("message".to_string(), serde_json::Value::String(m.clone()));
                }
                if let Some(ref a) = params.account_id {
                    body_map.insert(
                        "account_id".to_string(),
                        serde_json::Value::String(a.clone()),
                    );
                }
                if let Some(ref path_str) = params.attachment_path {
                    let p = std::path::Path::new(path_str);
                    let data = read_source_file(p, "Attachment file")?;
                    let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file");
                    let att = bridge_attachment(
                        file_name,
                        detect_mime_type(p),
                        &data,
                        params.send_as.as_deref().unwrap_or("media"),
                    );
                    body_map.insert("attachment".to_string(), att);
                }
                return self
                    .bridge_post_json("/api/messages/send", &serde_json::Value::Object(body_map));
            }
        };
        let engine = account_manager
            .get_account(params.account_id.as_deref())
            .await
            .map_err(|e| e.to_string())?;

        let target_jid = if params.recipient.contains('@') {
            params.recipient
        } else if let Some((_, jid)) = normalize_phone_number(&params.recipient) {
            jid
        } else {
            return Err(format!(
                "Invalid phone number or JID: '{}'",
                params.recipient
            ));
        };

        if let Some(ref path_str) = params.attachment_path {
            let p = std::path::Path::new(path_str);
            let data = read_source_file(p, "Attachment file")?;
            let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            let mime_type = detect_mime_type(p);

            let as_document = match params.send_as.as_deref() {
                Some("document") => true,
                Some("media") => false,
                _ => !mime_type.starts_with("image/") && !mime_type.starts_with("video/"),
            };

            let caption = params.message.as_deref();
            let msg_id = engine
                .send_media(
                    &target_jid,
                    data,
                    file_name,
                    mime_type,
                    caption,
                    None,
                    as_document,
                )
                .await
                .map_err(|e| format!("Failed to send WhatsApp media: {}", e))?;

            Ok(format!(
                "Successfully sent {} '{}' to {} (Message ID: {})",
                if as_document {
                    "document attachment"
                } else {
                    "inline media"
                },
                file_name,
                target_jid,
                msg_id
            ))
        } else {
            let text = params.message.as_deref().unwrap_or("");
            let msg_id = engine
                .send_text(&target_jid, text)
                .await
                .map_err(|e| format!("Failed to send WhatsApp message: {}", e))?;

            Ok(format!(
                "Message successfully sent to {} (Message ID: {})",
                target_jid, msg_id
            ))
        }
    }

    #[tool(
        description = "Send an immediate photo, video, or audio file directly to a recipient (phone number, JID, or a group chat JID from whatsapp_list_chats) with an optional caption. Delivered as inline media (compressed by WhatsApp, max 16MB). Group chat sends follow the same participation and announcement-only rules as whatsapp_send_direct."
    )]
    pub async fn whatsapp_send_media(
        &self,
        Parameters(params): Parameters<SendMediaParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let p = std::path::Path::new(&params.file_path);
            let data = read_source_file(p, "Media file")?;
            let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("media");
            let mut body_map = serde_json::Map::new();
            body_map.insert(
                "recipient".to_string(),
                serde_json::Value::String(params.recipient.clone()),
            );
            if let Some(ref c) = params.caption {
                body_map.insert("message".to_string(), serde_json::Value::String(c.clone()));
            }
            if let Some(ref a) = params.account_id {
                body_map.insert(
                    "account_id".to_string(),
                    serde_json::Value::String(a.clone()),
                );
            }
            let att = bridge_attachment(file_name, detect_mime_type(p), &data, "media");
            body_map.insert("attachment".to_string(), att);
            return self
                .bridge_post_json("/api/messages/send", &serde_json::Value::Object(body_map));
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let engine = account_manager
            .get_account(params.account_id.as_deref())
            .await
            .map_err(|e| e.to_string())?;

        let target_jid = if params.recipient.contains('@') {
            params.recipient
        } else if let Some((_, jid)) = normalize_phone_number(&params.recipient) {
            jid
        } else {
            return Err(format!(
                "Invalid phone number or JID: '{}'",
                params.recipient
            ));
        };

        let p = std::path::Path::new(&params.file_path);
        let data = read_source_file(p, "Media file")?;
        let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("media");
        let mime_type = detect_mime_type(p);

        let msg_id = engine
            .send_media(
                &target_jid,
                data,
                file_name,
                mime_type,
                params.caption.as_deref(),
                None,
                false,
            )
            .await
            .map_err(|e| format!("Failed to send WhatsApp media: {}", e))?;

        Ok(format!(
            "Media '{}' successfully sent to {} (Message ID: {})",
            file_name, target_jid, msg_id
        ))
    }

    #[tool(
        description = "Send an immediate document or raw uncompressed file attachment (PDF, spreadsheet, or raw 4K video/photo up to 100MB) directly to a recipient (phone number, JID, or a group chat JID from whatsapp_list_chats) with an optional caption. Group chat sends follow the same participation and announcement-only rules as whatsapp_send_direct."
    )]
    pub async fn whatsapp_send_document(
        &self,
        Parameters(params): Parameters<SendDocumentParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let p = std::path::Path::new(&params.file_path);
            let data = read_source_file(p, "Document file")?;
            let default_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("document");
            let file_name = params.file_name.as_deref().unwrap_or(default_name);
            let mut body_map = serde_json::Map::new();
            body_map.insert(
                "recipient".to_string(),
                serde_json::Value::String(params.recipient.clone()),
            );
            if let Some(ref c) = params.caption {
                body_map.insert("message".to_string(), serde_json::Value::String(c.clone()));
            }
            if let Some(ref a) = params.account_id {
                body_map.insert(
                    "account_id".to_string(),
                    serde_json::Value::String(a.clone()),
                );
            }
            let att = bridge_attachment(file_name, detect_mime_type(p), &data, "document");
            body_map.insert("attachment".to_string(), att);
            return self
                .bridge_post_json("/api/messages/send", &serde_json::Value::Object(body_map));
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let engine = account_manager
            .get_account(params.account_id.as_deref())
            .await
            .map_err(|e| e.to_string())?;

        let target_jid = if params.recipient.contains('@') {
            params.recipient
        } else if let Some((_, jid)) = normalize_phone_number(&params.recipient) {
            jid
        } else {
            return Err(format!(
                "Invalid phone number or JID: '{}'",
                params.recipient
            ));
        };

        let p = std::path::Path::new(&params.file_path);
        let data = read_source_file(p, "Document file")?;
        let default_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("document");
        let file_name = params.file_name.as_deref().unwrap_or(default_name);
        let mime_type = detect_mime_type(p);

        let msg_id = engine
            .send_media(
                &target_jid,
                data,
                file_name,
                mime_type,
                params.caption.as_deref(),
                None,
                true,
            )
            .await
            .map_err(|e| format!("Failed to send WhatsApp document: {}", e))?;

        Ok(format!(
            "Document '{}' successfully sent to {} (Message ID: {})",
            file_name, target_jid, msg_id
        ))
    }

    #[tool(
        description = "Search or list contacts stored in the WhatsApp archive, optionally filtered by account and/or contact group (group_id or group_name). Returns `contacts` (each with the groups it belongs to) and `total` matches; page with limit and offset."
    )]
    pub async fn whatsapp_list_contacts(
        &self,
        Parameters(params): Parameters<ListContactsParams>,
    ) -> Result<String, String> {
        let limit = params.limit.unwrap_or(50);
        let offset = params.offset.unwrap_or(0);
        let group_id = self.resolve_group(params.group_id, params.group_name.as_deref())?;
        if self.bridge_port.is_some() {
            let mut path = format!(
                "/api/contacts?limit={}&offset={}&query={}&account_id={}",
                limit,
                offset,
                crate::web::percent_encode_str(params.query.as_deref().unwrap_or("")),
                crate::web::percent_encode_str(params.account_id.as_deref().unwrap_or(""))
            );
            if let Some(id) = group_id {
                path.push_str(&format!("&group_id={}", id));
            }
            return self.bridge_get(&path);
        }
        let archive = self.sidecar.as_ref().unwrap().archive();
        let account_id = params.account_id.as_deref().filter(|a| !a.is_empty());
        let query = params.query.as_deref().filter(|q| !q.is_empty());
        let contacts = archive
            .list_contacts(account_id, query, group_id, limit, offset)
            .map_err(|e| format!("Database error querying contacts: {}", e))?;
        let total = archive
            .get_contacts_count(account_id, query, group_id)
            .map_err(|e| format!("Database error counting contacts: {}", e))?;

        // Same shape as `GET /api/contacts`, so direct and bridge mode answer alike.
        serde_json::to_string_pretty(&serde_json::json!({
            "contacts": contacts,
            "total": total,
            "account_id": account_id.unwrap_or("all"),
        }))
        .map_err(|e| e.to_string())
    }

    #[tool(
        description = "List the WhatsApp accounts that have contacts in the archive, with how many contacts each one has."
    )]
    pub async fn whatsapp_list_contact_accounts(&self) -> Result<String, String> {
        if self.bridge_port.is_some() {
            return self.bridge_get("/api/contacts/accounts");
        }
        let counts = self
            .sidecar
            .as_ref()
            .unwrap()
            .archive()
            .contact_counts_by_account()
            .map_err(|e| format!("Database error counting contacts: {}", e))?;
        let accounts: Vec<_> = counts
            .into_iter()
            .map(|(account_id, contact_count)| {
                serde_json::json!({ "account_id": account_id, "contact_count": contact_count })
            })
            .collect();
        serde_json::to_string_pretty(&serde_json::json!({ "accounts": accounts }))
            .map_err(|e| e.to_string())
    }

    #[tool(
        description = "Set or update the custom display name of a WhatsApp contact in the archive."
    )]
    pub async fn whatsapp_update_contact(
        &self,
        Parameters(params): Parameters<UpdateContactParams>,
    ) -> Result<String, String> {
        if params.jid_or_phone.trim().is_empty() {
            return Err("Contact JID or phone number cannot be empty".to_string());
        }
        if self.bridge_port.is_some() {
            let body = serde_json::json!({ "name": params.name });
            let path = format!(
                "/api/contacts/{}",
                crate::web::percent_encode_str(&params.jid_or_phone)
            );
            return self.bridge_put_json(&path, &body);
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        sidecar
            .archive()
            .update_contact_name(&params.jid_or_phone, &params.name)
            .map_err(|e| format!("Database error updating contact: {}", e))?;
        Ok(format!(
            "Successfully updated contact '{}' name to '{}'.",
            params.jid_or_phone.trim(),
            params.name.trim()
        ))
    }

    #[tool(
        description = "Trigger a Peer AppState contact synchronization (CriticalUnblockLow pattern) to fetch address book names from WhatsApp."
    )]
    pub async fn whatsapp_sync_contacts(
        &self,
        Parameters(params): Parameters<AccountOptionalParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let body = serde_json::json!({ "account_id": params.account_id });
            let _ = self.bridge_post_json("/api/contacts/sync", &body)?;
            return Ok("Peer contact synchronization initiated. AppState (CriticalUnblockLow) contacts are being replayed and populated in the archive.".to_string());
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let engine = account_manager
            .get_account(params.account_id.as_deref())
            .await
            .map_err(|e| e.to_string())?;

        engine
            .sync_contacts()
            .await
            .map_err(|e| format!("Failed to initiate contact sync: {}", e))?;

        Ok("Peer contact synchronization initiated. AppState (CriticalUnblockLow) contacts are being replayed and populated in the archive.".to_string())
    }

    #[tool(
        description = "Schedule or immediately launch a broadcast message campaign with anti-ban pacing on a specific account."
    )]
    pub async fn whatsapp_schedule_broadcast(
        &self,
        Parameters(params): Parameters<ScheduleBroadcastParams>,
    ) -> Result<String, String> {
        let sidecar = match self.sidecar.as_ref() {
            Some(s) => s,
            None => {
                let body = serde_json::json!({
                    "name": params.name,
                    "template": params.template,
                    "recipients": params.recipients,
                    "account_id": params.account_id,
                    "account_ids": params.account_ids,
                    "attachment_path": params.attachment_path,
                    "send_as": params.send_as,
                    "scheduled_at": params.scheduled_at,
                    "min_delay_secs": params.min_delay_secs,
                    "max_delay_secs": params.max_delay_secs
                });
                return self.bridge_post_json("/api/campaigns", &body);
            }
        };
        if params.recipients.is_empty() {
            return Err("Recipient list cannot be empty".to_string());
        }

        let mut normalized_recipients = Vec::with_capacity(params.recipients.len());
        for (i, r) in params.recipients.into_iter().enumerate() {
            let (phone_e164, jid) = match normalize_phone_number(&r.phone) {
                Some(res) => res,
                None => {
                    return Err(format!(
                        "Recipient #{}: Invalid phone number '{}' (expected E.164 digits)",
                        i + 1,
                        r.phone
                    ));
                }
            };

            let custom_json = r.custom_fields.map(|v| v.to_string());

            normalized_recipients.push(NewRecipient {
                jid,
                phone_number: phone_e164,
                display_name: r.name,
                custom_fields_json: custom_json,
            });
        }

        let attachment_json = if let Some(ref path_str) = params.attachment_path {
            let p = std::path::Path::new(path_str);
            if p.exists() {
                let file_name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("attachment")
                    .to_string();
                let file_size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                if file_size == 0 {
                    return Err(format!("Attachment file is empty: '{}'", path_str));
                }
                let mime_type = detect_mime_type(p).to_string();
                let send_as = params.send_as.clone().or_else(|| {
                    if mime_type.starts_with("image/") || mime_type.starts_with("video/") {
                        Some("media".to_string())
                    } else {
                        Some("document".to_string())
                    }
                });
                let att = crate::archive::CampaignAttachment {
                    file_name,
                    file_path: p.to_string_lossy().to_string(),
                    mime_type,
                    file_size,
                    thumbnail_path: None,
                    send_as,
                };
                Some(serde_json::to_string(&vec![att]).unwrap_or_default())
            } else {
                return Err(format!("Attachment file not found at path: '{}'", path_str));
            }
        } else {
            None
        };

        let effective_account_id = if let Some(ref ids) = params.account_ids {
            if !ids.is_empty() {
                Some(ids.join(", "))
            } else {
                params.account_id
            }
        } else {
            params.account_id
        };

        let campaign_id = sidecar
            .create_and_schedule_campaign(
                effective_account_id.as_deref(),
                &params.name,
                &params.template,
                attachment_json.as_deref(),
                normalized_recipients,
                params.scheduled_at,
                params.min_delay_secs,
                params.max_delay_secs,
            )
            .await
            .map_err(|e| format!("Failed to schedule broadcast campaign: {}", e))?;

        let status_desc = if let Some(ts) = params.scheduled_at {
            format!("Scheduled to begin at UNIX timestamp {}", ts)
        } else {
            "Initial status set to 'draft'. Campaign will not run until manually launched."
                .to_string()
        };

        Ok(format!(
            "Broadcast campaign #{} ('{}') created successfully. {}",
            campaign_id, params.name, status_desc
        ))
    }

    #[tool(
        description = "Get detailed progress, statistics, and recent delivery logs for a broadcast campaign."
    )]
    pub async fn whatsapp_get_broadcast_status(
        &self,
        Parameters(params): Parameters<GetBroadcastStatusParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            return self.bridge_get(&format!("/api/campaigns/{}", params.campaign_id));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        let details = sidecar
            .get_campaign_status(params.campaign_id)
            .await
            .map_err(|e| e.to_string())?;

        serde_json::to_string_pretty(&details).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Control a broadcast campaign (actions: 'pause', 'resume', 'abort', 'delete', 'rerun', 'retry_failed', 'resend_aborted', or 'send_new' to send a finished campaign only to its new recipients)."
    )]
    pub async fn whatsapp_control_broadcast(
        &self,
        Parameters(params): Parameters<ControlBroadcastParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let _ = self.bridge_post_empty(&format!(
                "/api/control/{}/{}",
                params.campaign_id, params.action
            ))?;
            return Ok(format!(
                "Campaign #{} action '{}' applied successfully.",
                params.campaign_id, params.action
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        sidecar
            .control_campaign(params.campaign_id, &params.action)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Campaign #{} action '{}' applied successfully.",
            params.campaign_id, params.action
        ))
    }

    #[tool(
        description = "Permanently delete a broadcast campaign and its associated recipient queue from the archive."
    )]
    pub async fn whatsapp_delete_broadcast(
        &self,
        Parameters(params): Parameters<DeleteBroadcastParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let _ =
                self.bridge_post_empty(&format!("/api/control/{}/delete", params.campaign_id))?;
            return Ok(format!(
                "Broadcast campaign #{} and its associated recipient queue were permanently deleted.",
                params.campaign_id
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        sidecar
            .control_campaign(params.campaign_id, "delete")
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Broadcast campaign #{} and its associated recipient queue were permanently deleted.",
            params.campaign_id
        ))
    }
    #[tool(description = "List all broadcast campaigns, optionally filtered by status or account.")]
    pub async fn whatsapp_list_broadcasts(
        &self,
        Parameters(params): Parameters<ListBroadcastsParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let path = if let Some(ref st) = params.status {
                format!("/api/campaigns?status={}", st)
            } else {
                "/api/campaigns".to_string()
            };
            return self.bridge_get(&path);
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        let list = sidecar
            .archive()
            .list_campaigns(params.account_id.as_deref(), params.status.as_deref())
            .map_err(|e| format!("Failed to list campaigns: {}", e))?;

        serde_json::to_string_pretty(&list).map_err(|e| e.to_string())
    }

    #[tool(description = "Update the message template of an existing broadcast campaign.")]
    pub async fn whatsapp_update_campaign_template(
        &self,
        Parameters(params): Parameters<UpdateCampaignTemplateParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let path = format!(
                "/api/campaigns/{}/template?template={}",
                params.campaign_id,
                crate::web::percent_encode_str(&params.template)
            );
            let _ = self.bridge_post_empty(&path)?;
            return Ok(format!(
                "Campaign #{} message template updated successfully.",
                params.campaign_id
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        sidecar
            .update_campaign_template(params.campaign_id, &params.template)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Campaign #{} message template updated successfully.",
            params.campaign_id
        ))
    }

    #[tool(
        description = "Open the live web dashboard in the default browser to monitor campaign progress, delivery logs, and WhatsApp accounts."
    )]
    pub async fn whatsapp_open_dashboard(&self) -> Result<String, String> {
        let port = self.bridge_port.unwrap_or(self.web_port);
        let url = format!("http://127.0.0.1:{}", port);
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("powershell")
            .args(["-Command", &format!("Start-Process '{}'", url)])
            .spawn();

        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(&url).spawn();

        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();

        Ok(format!("Web dashboard opened in browser: {}", url))
    }

    #[tool(
        description = "Reset local pairing session and keys for an account, preparing it for re-pairing via QR or phone code. `link_history_days` sets how far back the phone is asked to send history when the number is linked again (365 days by default)."
    )]
    pub async fn whatsapp_reset_account_pairing(
        &self,
        Parameters(params): Parameters<LinkAccountParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            self.bridge_post_json(
                &format!("/api/accounts/{}/reset-pairing", params.account_id),
                &serde_json::json!({ "link_history_days": params.link_history_days }),
            )?;
            return Ok(format!(
                "Reset pairing for account '{}'. Call 'whatsapp_get_qr_code' or 'whatsapp_pair_with_phone' to link.",
                params.account_id
            ));
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        account_manager
            .reset_account_pairing(&params.account_id, params.link_history_days)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Reset pairing for account '{}'. Call 'whatsapp_get_qr_code' or 'whatsapp_pair_with_phone' to link.",
            params.account_id
        ))
    }

    #[tool(description = "Rename an existing broadcast campaign.")]
    pub async fn whatsapp_rename_campaign(
        &self,
        Parameters(params): Parameters<RenameCampaignParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let path = format!(
                "/api/campaigns/{}/rename?name={}",
                params.campaign_id,
                crate::web::percent_encode_str(&params.new_name)
            );
            self.bridge_post_empty(&path)?;
            return Ok(format!(
                "Campaign #{} renamed to '{}'.",
                params.campaign_id, params.new_name
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        sidecar
            .rename_campaign(params.campaign_id, &params.new_name)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Campaign #{} renamed to '{}'.",
            params.campaign_id, params.new_name
        ))
    }

    #[tool(
        description = "Duplicate a broadcast campaign into a new draft: template, sender accounts, delay range and attachments (copied to their own files). include_recipients = true also copies every target recipient with its template variables, reset to queued; false starts the copy with no recipients. Nothing is sent until the copy is started."
    )]
    pub async fn whatsapp_duplicate_campaign(
        &self,
        Parameters(params): Parameters<DuplicateCampaignParams>,
    ) -> Result<String, String> {
        let campaign: BroadcastCampaign = if self.bridge_port.is_some() {
            let body = serde_json::json!({
                "include_recipients": params.include_recipients,
                "name": params.new_name,
            });
            let json = self.bridge_post_json(
                &format!("/api/campaigns/{}/duplicate", params.campaign_id),
                &body,
            )?;
            let mut val: serde_json::Value =
                serde_json::from_str(&json).map_err(|e| e.to_string())?;
            serde_json::from_value(val["campaign"].take()).map_err(|e| e.to_string())?
        } else {
            self.sidecar
                .as_ref()
                .unwrap()
                .duplicate_campaign(
                    params.campaign_id,
                    params.new_name.as_deref(),
                    params.include_recipients,
                )
                .await
                .map_err(|e| e.to_string())?
        };
        Ok(format!(
            "Campaign #{} duplicated as draft #{} ('{}') with {} recipient(s). Start it with whatsapp_control_broadcast action 'resume'.",
            params.campaign_id, campaign.id, campaign.name, campaign.total_count
        ))
    }

    #[tool(
        description = "Add target recipients to an existing broadcast campaign: an explicit recipient list and/or every member of a contact group (group_id or group_name). Valid recipients are also saved to the contacts archive; invalid phone numbers are reported and skipped."
    )]
    pub async fn whatsapp_add_campaign_recipients(
        &self,
        Parameters(params): Parameters<AddCampaignRecipientsParams>,
    ) -> Result<String, String> {
        let recipients = params.recipients.unwrap_or_default();
        let has_group = params.group_id.is_some()
            || params
                .group_name
                .as_deref()
                .is_some_and(|n| !n.trim().is_empty());
        if recipients.is_empty() && !has_group {
            return Err(
                "Provide a non-empty recipients list or a group_id / group_name".to_string(),
            );
        }
        let country_code = validated_country_code(params.default_country_code.as_deref())?;
        let group_id = self.resolve_group(params.group_id, params.group_name.as_deref())?;

        if self.bridge_port.is_some() {
            let body = serde_json::json!({
                "recipients": recipients.into_iter().map(|r| {
                    serde_json::json!({
                        "phone_number": r.phone,
                        "display_name": r.name,
                        "custom_fields": r.custom_fields
                    })
                }).collect::<Vec<_>>(),
                "group_id": group_id,
                "default_country_code": country_code,
            });
            let json = self.bridge_post_json(
                &format!("/api/campaigns/{}/recipients", params.campaign_id),
                &body,
            )?;
            let (added, seeded, invalid) = recipients_response(&json)?;
            return Ok(recipients_summary(
                params.campaign_id,
                added,
                seeded,
                &invalid,
                None,
            ));
        }

        let sidecar = self.sidecar.as_ref().unwrap();
        let mut queued = Vec::with_capacity(recipients.len());
        let mut invalid = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (row, r) in recipients.into_iter().enumerate() {
            match crate::import::prepare_recipient(
                &r.phone,
                "",
                r.name,
                r.custom_fields.map(custom_fields_to_json),
                country_code.as_deref(),
            ) {
                Ok(recipient) => {
                    if seen.insert(recipient.jid.clone()) {
                        queued.push(recipient);
                    }
                }
                Err(reason) => invalid.push(InvalidPhoneEntry {
                    row,
                    phone: r.phone,
                    reason,
                }),
            }
        }
        if let Some(gid) = group_id {
            let members = sidecar
                .archive()
                .group_members_as_recipients(gid)
                .map_err(|e| e.to_string())?;
            queued.extend(members.into_iter().filter(|r| seen.insert(r.jid.clone())));
        }
        let outcome = sidecar
            .add_campaign_recipients(params.campaign_id, &queued)
            .await
            .map_err(|e| e.to_string())?;
        Ok(recipients_summary(
            params.campaign_id,
            outcome.added as u64,
            outcome.seeded as u64,
            &invalid,
            None,
        ))
    }

    #[tool(
        description = "Remove target recipient contacts from an existing broadcast campaign queue."
    )]
    pub async fn whatsapp_delete_campaign_recipients(
        &self,
        Parameters(params): Parameters<DeleteCampaignRecipientsParams>,
    ) -> Result<String, String> {
        if params.recipient_ids.is_empty() {
            return Err("Recipient IDs list cannot be empty".to_string());
        }
        if self.bridge_port.is_some() {
            let body = serde_json::json!({ "recipient_ids": params.recipient_ids });
            let _ = self.bridge_post_json(
                &format!("/api/campaigns/{}/recipients/delete", params.campaign_id),
                &body,
            )?;
            return Ok(format!(
                "Removed recipient(s) from campaign #{}.",
                params.campaign_id
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        let count = sidecar
            .delete_campaign_recipients(params.campaign_id, &params.recipient_ids)
            .await
            .map_err(|e| e.to_string())?;
        Ok(format!(
            "Removed {} recipient(s) from campaign #{}.",
            count, params.campaign_id
        ))
    }

    #[tool(
        description = "Resend or requeue an individual recipient that previously failed or was aborted."
    )]
    pub async fn whatsapp_resend_recipient(
        &self,
        Parameters(params): Parameters<ResendRecipientParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let _ = self.bridge_post_empty(&format!(
                "/api/campaigns/{}/recipients/{}/resend",
                params.campaign_id, params.recipient_id
            ))?;
            return Ok(format!(
                "Recipient #{} requeued for delivery in campaign #{}.",
                params.recipient_id, params.campaign_id
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        sidecar
            .resend_recipient(params.campaign_id, params.recipient_id)
            .await
            .map_err(|e| e.to_string())?;
        Ok(format!(
            "Recipient #{} requeued for delivery in campaign #{}.",
            params.recipient_id, params.campaign_id
        ))
    }

    #[tool(description = "Attach a photo, video, or document to an existing broadcast campaign.")]
    pub async fn whatsapp_attach_campaign_media(
        &self,
        Parameters(params): Parameters<AttachCampaignMediaParams>,
    ) -> Result<String, String> {
        let p = std::path::Path::new(&params.file_path);
        let data = read_source_file(p, "File")?;
        let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        let mime_type = detect_mime_type(p);

        if self.bridge_port.is_some() {
            let default_mode = if mime_type.starts_with("image/") || mime_type.starts_with("video/")
            {
                "media"
            } else {
                "document"
            };
            let body = bridge_attachment(
                file_name,
                mime_type,
                &data,
                params.send_as.as_deref().unwrap_or(default_mode),
            );
            let _ = self.bridge_post_json(
                &format!("/api/campaigns/{}/attachments", params.campaign_id),
                &body,
            )?;
            return Ok(format!(
                "Attached '{}' to campaign #{}.",
                file_name, params.campaign_id
            ));
        }

        let sidecar = self.sidecar.as_ref().unwrap();
        let file_size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let att = crate::archive::CampaignAttachment {
            file_name: file_name.to_string(),
            file_path: p.to_string_lossy().to_string(),
            mime_type: mime_type.to_string(),
            file_size,
            thumbnail_path: None,
            send_as: params.send_as.clone().or_else(|| {
                if mime_type.starts_with("image/") || mime_type.starts_with("video/") {
                    Some("media".to_string())
                } else {
                    Some("document".to_string())
                }
            }),
        };
        let att_json = serde_json::to_string(&vec![att]).unwrap_or_default();
        sidecar
            .update_campaign_attachment(params.campaign_id, Some(&att_json))
            .await
            .map_err(|e| e.to_string())?;
        Ok(format!(
            "Attached '{}' to campaign #{}.",
            file_name, params.campaign_id
        ))
    }

    #[tool(description = "Remove attachments from an existing broadcast campaign.")]
    pub async fn whatsapp_remove_campaign_attachments(
        &self,
        Parameters(params): Parameters<RemoveCampaignAttachmentsParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            use std::io::Read;
            let path = if let Some(ref name) = params.file_name {
                format!(
                    "/api/campaigns/{}/attachments?name={}",
                    params.campaign_id,
                    crate::web::percent_encode_str(name)
                )
            } else {
                format!("/api/campaigns/{}/attachments", params.campaign_id)
            };
            let port = self.bridge_port.unwrap();
            let mut resp = ureq::delete(&format!("http://127.0.0.1:{}{}", port, path))
                .call()
                .map_err(|e| format!("Daemon communication failed: {}", e))?;
            let mut out = Vec::new();
            resp.body_mut()
                .as_reader()
                .read_to_end(&mut out)
                .map_err(|e| e.to_string())?;
            return Ok(format!(
                "Removed attachments from campaign #{}.",
                params.campaign_id
            ));
        }

        let sidecar = self.sidecar.as_ref().unwrap();
        if let Some(ref name) = params.file_name {
            if let Ok(Some(c)) = sidecar.archive().get_campaign(params.campaign_id) {
                let mut atts =
                    crate::archive::parse_campaign_attachments(c.attachment_path.as_deref());
                atts.retain(|a| &a.file_name != name);
                let att_json = if atts.is_empty() {
                    None
                } else {
                    Some(serde_json::to_string(&atts).unwrap_or_default())
                };
                sidecar
                    .update_campaign_attachment(params.campaign_id, att_json.as_deref())
                    .await
                    .map_err(|e| e.to_string())?;
            }
        } else {
            sidecar
                .update_campaign_attachment(params.campaign_id, None)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(format!(
            "Removed attachments from campaign #{}.",
            params.campaign_id
        ))
    }

    #[tool(description = "Get the profile avatar/picture URL of a WhatsApp contact.")]
    pub async fn whatsapp_get_contact_avatar(
        &self,
        Parameters(params): Parameters<GetContactAvatarParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let path = format!(
                "/api/contacts/{}/avatar",
                crate::web::percent_encode_str(&params.jid)
            );
            let resp = self.bridge_get(&path)?;
            return Ok(resp);
        }
        let account_manager = self.account_manager.as_ref().unwrap();
        let avatar_opt = account_manager
            .get_contact_avatar_url(&params.jid)
            .await
            .map_err(|e| e.to_string())?;
        match avatar_opt {
            Some(url) => Ok(format!("Avatar URL for '{}': {}", params.jid, url)),
            None => Ok(format!("No avatar image found for '{}'.", params.jid)),
        }
    }

    #[tool(
        description = "List all execution runs for a broadcast campaign (Run #1, Run #2, etc.) with their sent/failed counts, status, and duration."
    )]
    pub async fn whatsapp_list_campaign_runs(
        &self,
        Parameters(params): Parameters<ListCampaignRunsParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            return self.bridge_get(&format!("/api/campaigns/{}/runs", params.campaign_id));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        let runs = sidecar
            .archive()
            .list_runs_for_campaign(params.campaign_id)
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&runs).map_err(|e| e.to_string())
    }

    #[tool(
        description = "List the template variables a campaign can use: the built-in {name}, {first_name}, {phone}, {jid}, {sender_name} and {sender_first_name} (profile name of the account sending each message), {device_name} (that account's device name in Wasche), plus every imported column its recipients carry (e.g. {invoice_no}). Use them in whatsapp_update_campaign_template."
    )]
    pub async fn whatsapp_list_campaign_variables(
        &self,
        Parameters(params): Parameters<CampaignIdParams>,
    ) -> Result<String, String> {
        let fields: Vec<String> = if self.bridge_port.is_some() {
            let json = self.bridge_get(&format!(
                "/api/campaigns/{}/custom-fields",
                params.campaign_id
            ))?;
            let val: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            serde_json::from_value(val["fields"].clone()).map_err(|e| e.to_string())?
        } else {
            let archive = self.sidecar.as_ref().unwrap().archive();
            if archive
                .get_campaign(params.campaign_id)
                .map_err(|e| e.to_string())?
                .is_none()
            {
                return Err(format!("Campaign #{} not found", params.campaign_id));
            }
            archive
                .campaign_custom_field_keys(params.campaign_id)
                .map_err(|e| e.to_string())?
        };
        serde_json::to_string_pretty(&serde_json::json!({
            "builtin": crate::pacing::BUILTIN_TEMPLATE_VARIABLES,
            "fields": fields,
        }))
        .map_err(|e| e.to_string())
    }

    #[tool(
        description = "Get detailed delivery logs for a specific campaign run, with optional search by name/number and status filter (sent/failed/retrying)."
    )]
    pub async fn whatsapp_get_run_logs(
        &self,
        Parameters(params): Parameters<GetRunLogsParams>,
    ) -> Result<String, String> {
        let limit = params.limit.unwrap_or(100);
        if self.bridge_port.is_some() {
            let run_id = match params.run_id {
                Some(id) => id,
                None => {
                    let runs_json =
                        self.bridge_get(&format!("/api/campaigns/{}/runs", params.campaign_id))?;
                    let runs: Vec<crate::archive::CampaignRun> =
                        serde_json::from_str(&runs_json).map_err(|e| e.to_string())?;
                    runs.first().map(|r| r.id).ok_or_else(|| {
                        "No execution runs recorded for this campaign yet".to_string()
                    })?
                }
            };
            let mut query_parts = Vec::new();
            if let Some(ref q) = params.query {
                query_parts.push(format!("query={}", crate::web::percent_encode_str(q)));
            }
            if let Some(ref st) = params.status {
                query_parts.push(format!("status={}", crate::web::percent_encode_str(st)));
            }
            query_parts.push(format!("limit={}", limit));
            return self.bridge_get(&format!(
                "/api/runs/{}/logs?{}",
                run_id,
                query_parts.join("&")
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        let run_id = match params.run_id {
            Some(id) => id,
            None => {
                let runs = sidecar
                    .archive()
                    .list_runs_for_campaign(params.campaign_id)
                    .map_err(|e| e.to_string())?;
                runs.first()
                    .map(|r| r.id)
                    .ok_or_else(|| "No execution runs recorded for this campaign yet".to_string())?
            }
        };
        let logs = sidecar
            .archive()
            .list_logs_for_run(
                run_id,
                params.query.as_deref(),
                params.status.as_deref(),
                limit,
            )
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&logs).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Get recent delivery logs across all runs for a broadcast campaign, with optional search by name/number and status filter."
    )]
    pub async fn whatsapp_get_campaign_logs(
        &self,
        Parameters(params): Parameters<GetCampaignLogsParams>,
    ) -> Result<String, String> {
        let limit = params.limit.unwrap_or(100);
        let sidecar = match self.sidecar.as_ref() {
            Some(s) => s,
            None => {
                let details_json =
                    self.bridge_get(&format!("/api/campaigns/{}", params.campaign_id))?;
                let details: serde_json::Value =
                    serde_json::from_str(&details_json).map_err(|e| e.to_string())?;
                let logs = details
                    .get("recent_logs")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let filtered = logs
                    .into_iter()
                    .filter(|l| {
                        if let Some(ref st) = params.status {
                            if !l
                                .get("status")
                                .and_then(|v| v.as_str())
                                .map(|s| s.eq_ignore_ascii_case(st))
                                .unwrap_or(false)
                            {
                                return false;
                            }
                        }
                        if let Some(ref q) = params.query {
                            let q_low = q.to_lowercase();
                            let name = l
                                .get("display_name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_lowercase();
                            let phone =
                                l.get("phone_number").and_then(|v| v.as_str()).unwrap_or("");
                            let jid = l.get("jid").and_then(|v| v.as_str()).unwrap_or("");
                            if !name.contains(&q_low)
                                && !phone.contains(&q_low)
                                && !jid.contains(&q_low)
                            {
                                return false;
                            }
                        }
                        true
                    })
                    .take(limit)
                    .collect::<Vec<_>>();
                return serde_json::to_string_pretty(&filtered).map_err(|e| e.to_string());
            }
        };
        let logs = sidecar
            .archive()
            .list_logs_for_campaign(
                params.campaign_id,
                params.query.as_deref(),
                params.status.as_deref(),
                limit,
            )
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&logs).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Update the anti-ban delay jitter range (minimum and maximum random delay between messages in seconds) of an existing broadcast campaign."
    )]
    pub async fn whatsapp_update_campaign_delay_range(
        &self,
        Parameters(params): Parameters<UpdateCampaignDelayRangeParams>,
    ) -> Result<String, String> {
        if params.min_delay_secs > params.max_delay_secs {
            return Err("min_delay_secs cannot exceed max_delay_secs".to_string());
        }
        if self.bridge_port.is_some() {
            let body = serde_json::json!({
                "min_delay_secs": params.min_delay_secs,
                "max_delay_secs": params.max_delay_secs,
            });
            let _ = self.bridge_post_json(
                &format!("/api/campaigns/{}/delay-range", params.campaign_id),
                &body,
            )?;
            return Ok(format!(
                "Campaign #{} delay jitter range updated to {}s – {}s.",
                params.campaign_id, params.min_delay_secs, params.max_delay_secs
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        sidecar
            .update_campaign_delay_range(
                params.campaign_id,
                params.min_delay_secs,
                params.max_delay_secs,
            )
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Campaign #{} delay jitter range updated to {}s – {}s.",
            params.campaign_id, params.min_delay_secs, params.max_delay_secs
        ))
    }

    #[tool(
        description = "List target recipient contacts of a specific broadcast campaign, with optional search by name/number and status filter."
    )]
    pub async fn whatsapp_list_campaign_recipients(
        &self,
        Parameters(params): Parameters<ListCampaignRecipientsParams>,
    ) -> Result<String, String> {
        let limit = params.limit.unwrap_or(50);
        let offset = params.offset.unwrap_or(0);
        if self.bridge_port.is_some() {
            let mut query_parts = Vec::new();
            if let Some(ref q) = params.query {
                query_parts.push(format!("query={}", crate::web::percent_encode_str(q)));
            }
            if let Some(ref st) = params.status {
                query_parts.push(format!("status={}", crate::web::percent_encode_str(st)));
            }
            query_parts.push(format!("limit={}", limit));
            query_parts.push(format!("offset={}", offset));
            return self.bridge_get(&format!(
                "/api/campaigns/{}/recipients?{}",
                params.campaign_id,
                query_parts.join("&")
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        let recipients = sidecar
            .list_campaign_recipients(
                params.campaign_id,
                params.query.as_deref(),
                params.status.as_deref(),
                limit,
                offset,
            )
            .await
            .map_err(|e| e.to_string())?;

        serde_json::to_string_pretty(&recipients).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Update the delivery mode of a campaign attachment ('media' for inline playable, 'document' for raw uncompressed file up to 100MB)."
    )]
    pub async fn whatsapp_set_campaign_attachment_mode(
        &self,
        Parameters(params): Parameters<SetCampaignAttachmentModeParams>,
    ) -> Result<String, String> {
        let mode = match params.send_as.to_lowercase().as_str() {
            "document" | "doc" | "raw" => "document",
            _ => "media",
        };
        if self.bridge_port.is_some() {
            let body = serde_json::json!({
                "file_name": params.file_name,
                "send_as": mode
            });
            let _ = self.bridge_post_json(
                &format!("/api/campaigns/{}/attachments/mode", params.campaign_id),
                &body,
            )?;
            return Ok(format!(
                "Updated attachment '{}' in campaign #{} to send as {}.",
                params.file_name, params.campaign_id, mode
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        if let Ok(Some(c)) = sidecar.archive().get_campaign(params.campaign_id) {
            let mut atts = crate::archive::parse_campaign_attachments(c.attachment_path.as_deref());
            if let Some(pos) = atts.iter().position(|a| a.file_name == params.file_name) {
                atts[pos].send_as = Some(mode.to_string());
                let json_str = serde_json::to_string(&atts).unwrap_or_default();
                sidecar
                    .update_campaign_attachment(params.campaign_id, Some(&json_str))
                    .await
                    .map_err(|e| e.to_string())?;
                return Ok(format!(
                    "Updated attachment '{}' in campaign #{} to send as {}.",
                    params.file_name, params.campaign_id, mode
                ));
            }
        }
        Err(format!(
            "Attachment '{}' not found in campaign #{}",
            params.file_name, params.campaign_id
        ))
    }

    #[tool(
        description = "Add a sender WhatsApp account to an existing broadcast campaign for multi-account pooling and load balancing."
    )]
    pub async fn whatsapp_add_campaign_sender(
        &self,
        Parameters(params): Parameters<CampaignSenderParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let body = serde_json::json!({ "account_id": params.account_id });
            let _ = self.bridge_post_json(
                &format!("/api/campaigns/{}/senders/add", params.campaign_id),
                &body,
            )?;
            return Ok(format!(
                "Added sender account '{}' to campaign #{}.",
                params.account_id, params.campaign_id
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        let pool = sidecar
            .add_campaign_sender(params.campaign_id, &params.account_id)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Added sender account '{}' to campaign #{}. Active sender pool: {}.",
            params.account_id, params.campaign_id, pool
        ))
    }

    #[tool(description = "Remove a sender WhatsApp account from an existing broadcast campaign.")]
    pub async fn whatsapp_remove_campaign_sender(
        &self,
        Parameters(params): Parameters<CampaignSenderParams>,
    ) -> Result<String, String> {
        if self.bridge_port.is_some() {
            let body = serde_json::json!({ "account_id": params.account_id });
            let _ = self.bridge_post_json(
                &format!("/api/campaigns/{}/senders/remove", params.campaign_id),
                &body,
            )?;
            return Ok(format!(
                "Removed sender account '{}' from campaign #{}.",
                params.account_id, params.campaign_id
            ));
        }
        let sidecar = self.sidecar.as_ref().unwrap();
        let pool = sidecar
            .remove_campaign_sender(params.campaign_id, &params.account_id)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Removed sender account '{}' from campaign #{}. Active sender pool: {}.",
            params.account_id, params.campaign_id, pool
        ))
    }

    #[tool(description = "List all contact groups with their member counts.")]
    pub async fn whatsapp_list_contact_groups(&self) -> Result<String, String> {
        if self.bridge_port.is_some() {
            return self.bridge_get("/api/contact-groups");
        }
        let groups = self
            .sidecar
            .as_ref()
            .unwrap()
            .archive()
            .list_contact_groups()
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&serde_json::json!({ "groups": groups }))
            .map_err(|e| e.to_string())
    }

    #[tool(
        description = "Create a new named contact group (e.g. 'VIP Clients') for segmenting contacts and targeting campaigns. Names are unique (case-insensitive)."
    )]
    pub async fn whatsapp_create_contact_group(
        &self,
        Parameters(params): Parameters<CreateContactGroupParams>,
    ) -> Result<String, String> {
        let group = if self.bridge_port.is_some() {
            let body = serde_json::json!({
                "name": params.name,
                "description": params.description,
                "color": params.color,
            });
            group_from_response(&self.bridge_post_json("/api/contact-groups", &body)?)?
        } else {
            self.sidecar
                .as_ref()
                .unwrap()
                .archive()
                .create_contact_group(
                    &params.name,
                    params.description.as_deref(),
                    params.color.as_deref(),
                    now_secs(),
                )
                .map_err(|e| e.to_string())?
        };
        Ok(format!(
            "Created contact group #{} '{}'.",
            group.id, group.name
        ))
    }

    #[tool(
        description = "Rename a contact group, change its description, and/or set its badge color."
    )]
    pub async fn whatsapp_update_contact_group(
        &self,
        Parameters(params): Parameters<UpdateContactGroupParams>,
    ) -> Result<String, String> {
        if params.new_name.is_none() && params.description.is_none() && params.color.is_none() {
            return Err("Provide new_name, description and/or color to update".to_string());
        }
        let group_id = self.require_group(params.group_id, params.group_name.as_deref())?;
        let group = if self.bridge_port.is_some() {
            let mut body = serde_json::Map::new();
            if let Some(name) = &params.new_name {
                body.insert("name".to_string(), name.clone().into());
            }
            if let Some(description) = &params.description {
                body.insert("description".to_string(), description.clone().into());
            }
            if let Some(color) = &params.color {
                body.insert("color".to_string(), color.clone().into());
            }
            group_from_response(&self.bridge_put_json(
                &format!("/api/contact-groups/{}", group_id),
                &serde_json::Value::Object(body),
            )?)?
        } else {
            self.sidecar
                .as_ref()
                .unwrap()
                .archive()
                .update_contact_group(
                    group_id,
                    params.new_name.as_deref(),
                    params.description.as_deref(),
                    params.color.as_deref(),
                    now_secs(),
                )
                .map_err(|e| e.to_string())?
        };
        Ok(format!(
            "Updated contact group #{} ('{}', {} member(s)).",
            group.id, group.name, group.member_count
        ))
    }

    #[tool(
        description = "Delete a contact group. Only the group and its memberships are removed; the contacts themselves are kept."
    )]
    pub async fn whatsapp_delete_contact_group(
        &self,
        Parameters(params): Parameters<ContactGroupRefParams>,
    ) -> Result<String, String> {
        let group_id = self.require_group(params.group_id, params.group_name.as_deref())?;
        if self.bridge_port.is_some() {
            self.bridge_delete(&format!("/api/contact-groups/{}", group_id))?;
        } else {
            self.sidecar
                .as_ref()
                .unwrap()
                .archive()
                .delete_contact_group(group_id)
                .map_err(|e| e.to_string())?;
        }
        Ok(format!(
            "Deleted contact group #{}. Its contacts were kept.",
            group_id
        ))
    }

    #[tool(
        description = "Assign contacts to a contact group (by group_id or group_name). Contacts may be given as JIDs / contact IDs or phone numbers; unknown phone numbers are added to the contacts archive."
    )]
    pub async fn whatsapp_add_contacts_to_group(
        &self,
        Parameters(params): Parameters<ContactGroupMembersParams>,
    ) -> Result<String, String> {
        self.change_group_members(params, true)
    }

    #[tool(
        description = "Remove contacts (by JID / contact ID or phone number) from a contact group (by group_id or group_name)."
    )]
    pub async fn whatsapp_remove_contacts_from_group(
        &self,
        Parameters(params): Parameters<ContactGroupMembersParams>,
    ) -> Result<String, String> {
        self.change_group_members(params, false)
    }

    #[tool(
        description = "Delete contacts (by JID / contact ID or phone number) from the contacts archive, with their account links and group memberships. Campaign recipients already queued are kept. Contacts from a linked phone's address book come back on the next sync or message."
    )]
    pub async fn whatsapp_delete_contacts(
        &self,
        Parameters(params): Parameters<DeleteContactsParams>,
    ) -> Result<String, String> {
        let contacts: Vec<String> = params
            .contacts
            .into_iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
        if contacts.is_empty() {
            return Err("Contacts list cannot be empty".to_string());
        }
        let (deleted, unresolved) = if self.bridge_port.is_some() {
            let json = self.bridge_post_json(
                "/api/contacts/delete",
                &serde_json::json!({ "contact_ids": contacts }),
            )?;
            let val: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            (
                val["deleted"].as_u64().unwrap_or(0) as usize,
                serde_json::from_value::<Vec<String>>(val["unresolved"].clone())
                    .unwrap_or_default(),
            )
        } else {
            let deletion = self
                .sidecar
                .as_ref()
                .unwrap()
                .archive()
                .delete_contacts(&contacts)
                .map_err(|e| e.to_string())?;
            (deletion.deleted, deletion.unresolved)
        };
        let mut message = format!("Deleted {} contact(s).", deleted);
        if !unresolved.is_empty() {
            message.push_str(&format!(
                " Not matched to any contact: {}.",
                unresolved.join(", ")
            ));
        }
        Ok(message)
    }

    #[tool(
        description = "Import contacts from a local .csv / .xlsx / .xls file (phone and name columns auto-detected or given) or from an inline list. Numbers in any international format are normalized; local numbers starting with 0 need default_country_code. Optionally link them to an account and add them to an existing group (group_id / group_name) or a new group (new_group_name)."
    )]
    pub async fn whatsapp_import_contacts(
        &self,
        Parameters(params): Parameters<ImportContactsParams>,
    ) -> Result<String, String> {
        let (entries, lines, source) = match (&params.file_path, params.contacts) {
            (Some(path), None) => {
                let sheet = parse_sheet(
                    path,
                    params.phone_column.as_deref(),
                    params.name_column.as_deref(),
                )?;
                let source = format!(
                    " from '{}' (phone column '{}', name column '{}')",
                    path,
                    sheet.phone_column,
                    sheet.name_column.as_deref().unwrap_or("none")
                );
                let lines: Vec<usize> = sheet.rows.iter().map(|r| r.line).collect();
                (sheet.contact_entries(), Some(lines), source)
            }
            (None, Some(contacts)) => (
                contacts
                    .into_iter()
                    .map(|c| ContactImportEntry {
                        phone_number: c.phone,
                        name: c.name,
                    })
                    .collect::<Vec<_>>(),
                None,
                String::new(),
            ),
            (Some(_), Some(_)) => {
                return Err("Provide either file_path or contacts, not both".to_string());
            }
            (None, None) => return Err("Provide file_path or a contacts list".to_string()),
        };
        let new_group_name = params.new_group_name.filter(|n| !n.trim().is_empty());
        let group_id = self.resolve_group(params.group_id, params.group_name.as_deref())?;
        if group_id.is_some() && new_group_name.is_some() {
            return Err(
                "new_group_name cannot be combined with group_id or group_name".to_string(),
            );
        }

        let result = if self.bridge_port.is_some() {
            let body = serde_json::json!({
                "contacts": entries,
                "default_country_code": params.default_country_code,
                "account_id": params.account_id,
                "group_id": group_id,
                "new_group_name": new_group_name,
            });
            let json = self.bridge_post_json("/api/contacts/import", &body)?;
            serde_json::from_str::<crate::archive::ContactImportResult>(&json)
                .map_err(|e| e.to_string())?
        } else {
            let options = crate::archive::ContactImportOptions {
                default_country_code: params.default_country_code,
                account_id: params.account_id,
                group_id,
                new_group_name,
            };
            self.sidecar
                .as_ref()
                .unwrap()
                .archive()
                .import_contacts(&entries, &options, now_secs())
                .map_err(|e| e.to_string())?
        };

        let group_note = result
            .group
            .as_ref()
            .map(|g| {
                format!(
                    " Added to contact group #{} '{}' (now {} member(s)).",
                    g.id, g.name, g.member_count
                )
            })
            .unwrap_or_default();
        Ok(format!(
            "Imported {} contact(s){}.{}{}",
            result.imported,
            source,
            group_note,
            describe_invalid(&result.invalid, lines.as_deref())
        ))
    }

    #[tool(
        description = "Import campaign recipients from a local .csv / .xlsx / .xls file. Phone and name columns are auto-detected (or given); every other column is stored as a per-recipient template variable using its snake_case header (e.g. 'Invoice No' -> {invoice_no}). Recipients are also saved to the contacts archive."
    )]
    pub async fn whatsapp_import_campaign_recipients(
        &self,
        Parameters(params): Parameters<ImportCampaignRecipientsParams>,
    ) -> Result<String, String> {
        let country_code = validated_country_code(params.default_country_code.as_deref())?;
        let sheet = parse_sheet(
            &params.file_path,
            params.phone_column.as_deref(),
            params.name_column.as_deref(),
        )?;
        let lines: Vec<usize> = sheet.rows.iter().map(|r| r.line).collect();
        let custom_json = |fields: &serde_json::Map<String, serde_json::Value>| {
            (!fields.is_empty()).then(|| serde_json::Value::Object(fields.clone()).to_string())
        };

        let (added, seeded, invalid) = if self.bridge_port.is_some() {
            let body = serde_json::json!({
                "recipients": sheet.rows.iter().map(|row| serde_json::json!({
                    "phone_number": row.phone,
                    "display_name": row.name,
                    "custom_fields_json": custom_json(&row.custom_fields),
                })).collect::<Vec<_>>(),
                "default_country_code": country_code,
            });
            recipients_response(&self.bridge_post_json(
                &format!("/api/campaigns/{}/recipients", params.campaign_id),
                &body,
            )?)?
        } else {
            let mut queued = Vec::with_capacity(sheet.rows.len());
            let mut invalid = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for (row_index, row) in sheet.rows.iter().enumerate() {
                match crate::import::prepare_recipient(
                    &row.phone,
                    "",
                    row.name.clone(),
                    custom_json(&row.custom_fields),
                    country_code.as_deref(),
                ) {
                    Ok(recipient) => {
                        if seen.insert(recipient.jid.clone()) {
                            queued.push(recipient);
                        }
                    }
                    Err(reason) => invalid.push(InvalidPhoneEntry {
                        row: row_index,
                        phone: row.phone.clone(),
                        reason,
                    }),
                }
            }
            let outcome = self
                .sidecar
                .as_ref()
                .unwrap()
                .add_campaign_recipients(params.campaign_id, &queued)
                .await
                .map_err(|e| e.to_string())?;
            (outcome.added as u64, outcome.seeded as u64, invalid)
        };

        let mut summary =
            recipients_summary(params.campaign_id, added, seeded, &invalid, Some(&lines));
        let tags: Vec<String> = sheet
            .headers
            .iter()
            .filter(|h| **h != sheet.phone_column && Some(*h) != sheet.name_column.as_ref())
            .map(|h| format!("{{{h}}}"))
            .collect();
        summary.push_str(&format!(
            "\nColumns: phone '{}', name '{}'.",
            sheet.phone_column,
            sheet.name_column.as_deref().unwrap_or("none")
        ));
        if !tags.is_empty() {
            summary.push_str(&format!(" Template variables: {}.", tags.join(", ")));
        }
        Ok(summary)
    }

    #[tool(
        description = "List the WhatsApp chats of each account: group chats (subject, member count, community parent/sub-group, own role; groups the number left have `left_at` set) and personal 1:1 chats (contact name, phone number), each with `kind`, last message time, stored message count, `unread_count` (incoming messages not read yet) and `marked_unread`. Personal chats are newest first. Use the returned `jid` with the other chat tools or as `recipient` of whatsapp_send_direct."
    )]
    pub async fn whatsapp_list_chats(
        &self,
        Parameters(params): Parameters<ListChatsParams>,
    ) -> Result<String, String> {
        let refresh = params.refresh.unwrap_or(false);
        let kind = parse_chat_kind(params.kind.as_deref())?;
        if self.bridge_port.is_some() {
            let mut path = format!(
                "/api/chats?account_id={}&query={}",
                crate::web::percent_encode_str(params.account_id.as_deref().unwrap_or("")),
                crate::web::percent_encode_str(params.query.as_deref().unwrap_or(""))
            );
            if let Some(kind) = kind {
                path.push_str(&format!("&kind={}", chat_kind_name(kind)));
            }
            if refresh {
                path.push_str("&refresh=1");
            }
            return self.bridge_get(&path);
        }
        let list = self
            .account_manager
            .as_ref()
            .unwrap()
            .list_chats(
                params.account_id.as_deref(),
                kind,
                params.query.as_deref(),
                refresh,
            )
            .await
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&list).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Get a WhatsApp group chat's metadata (subject, description, creator, creation time, announcement/locked/disappearing settings, parent community) and its members with roles and contact names. Fetched from WhatsApp when the cache is missing or older than 10 minutes and the account is connected; otherwise served from the local cache."
    )]
    pub async fn whatsapp_get_group_chat(
        &self,
        Parameters(params): Parameters<GetGroupChatParams>,
    ) -> Result<String, String> {
        let account_id = self.chat_account(params.account_id.as_deref()).await?;
        let group_jid = params.group_jid.trim();
        if !group_jid.ends_with("@g.us") {
            return Err(format!("'{group_jid}' is not a group chat JID (…@g.us)"));
        }
        let refresh = params.refresh.unwrap_or(false);
        if self.bridge_port.is_some() {
            return self.bridge_get(&format!(
                "{}{}",
                chat_path(&account_id, group_jid),
                if refresh { "?refresh=1" } else { "" }
            ));
        }
        let detail = self
            .account_manager
            .as_ref()
            .unwrap()
            .group_chat_detail(&account_id, group_jid, refresh)
            .await
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&crate::archive::ChatDetail::Group(Box::new(detail)))
            .map_err(|e| e.to_string())
    }

    #[tool(
        description = "Read the locally stored history of a WhatsApp chat (group or personal), newest first. Page backwards with before_ms set to the oldest timestamp_ms of the previous page while `has_more_before` (same as `has_more`) is true; `has_more_after` tells whether newer messages exist. With around_message_id (e.g. a message_id from whatsapp_search_messages) or around_ms, returns the messages around that point, about half older and half newer, and `anchor_id` (the row `id` of the anchor message). Own messages carry `status` (`pending`, `sent`, `delivered`, `read`, `played` or `error`; null when unknown) and, in group chats, `receipts` with how many members got, read and played them out of `total`. Photos and videos sent in HD or original quality have `hd` true. Reading messages does not mark them read. Use whatsapp_sync_chat_history to fetch older messages from the phone. `history_sync` reports the last phone request: `answered_at_ms` (null while the phone has not answered), `received` (new messages) and `status` (`more_available`: request again for older ones, `complete`, or `no_access`: the phone keeps the older messages to itself)."
    )]
    pub async fn whatsapp_get_chat_messages(
        &self,
        Parameters(params): Parameters<GetChatMessagesParams>,
    ) -> Result<String, String> {
        let around_id = params
            .around_message_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let around = match (around_id, params.around_ms) {
            (Some(_), Some(_)) => {
                return Err("Use either around_message_id or around_ms, not both".to_string());
            }
            (Some(id), None) => Some(MessageAround::MessageId(id)),
            (None, Some(ms)) => Some(MessageAround::Time(ms)),
            (None, None) => None,
        };
        if around.is_some() && params.before_ms.is_some() {
            return Err(
                "around_message_id and around_ms cannot be combined with before_ms".to_string(),
            );
        }
        let account_id = self.chat_account(params.account_id.as_deref()).await?;
        let limit = params.limit.unwrap_or(50).clamp(1, 200);
        let chat = self.chat_jid(&account_id, &params.chat).await?;
        if self.bridge_port.is_some() {
            let mut path = format!("{}/messages?limit={limit}", chat_path(&account_id, &chat));
            match around {
                Some(MessageAround::MessageId(id)) => {
                    path.push_str(&format!("&around={}", crate::web::percent_encode_str(id)))
                }
                Some(MessageAround::Time(ms)) => path.push_str(&format!("&around_ms={ms}")),
                None => {
                    if let Some(before) = params.before_ms {
                        path.push_str(&format!("&before={before}"));
                    }
                }
            }
            return self.bridge_get(&path);
        }
        let archive = self.sidecar.as_ref().unwrap().archive();
        let page = match around {
            Some(around) => archive.list_chat_messages_around(&account_id, &chat, around, limit),
            None => archive.list_chat_messages(&account_id, &chat, params.before_ms, None, limit),
        }
        .map_err(|e| match e.downcast_ref::<crate::archive::ArchiveError>() {
            Some(_) => e.to_string(),
            None => format!("Database error reading chat messages: {e}"),
        })?;
        serde_json::to_string_pretty(&page).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Search the stored messages of the WhatsApp chats (group and personal) by text, best match first, or newest first with sort = 'recent'. Every word must match the start of a word in the message text or file name, accents ignored. Returns `hits`, each with `account_id`, `chat_jid`, `chat_kind`, `chat_title` (group subject or contact name), `message_id`, `row_id`, `timestamp_ms`, `from_me`, `sender_name` and `snippet`: the text around the match, matched words in **bold**, `…` where text was cut. `has_more` is true when more hits follow (page with `offset`). To read a hit in context, call whatsapp_get_chat_messages with `chat` = chat_jid and `around_message_id` = message_id."
    )]
    pub async fn whatsapp_search_messages(
        &self,
        Parameters(params): Parameters<SearchMessagesParams>,
    ) -> Result<String, String> {
        let kind = parse_chat_kind(params.kind.as_deref())?;
        let sort = match params
            .sort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            None => MessageSearchSort::default(),
            Some(raw) => MessageSearchSort::parse(raw)
                .ok_or_else(|| "sort must be 'relevance' or 'recent'".to_string())?,
        };
        let limit = params.limit.unwrap_or(30).clamp(1, 100);
        let offset = params.offset.unwrap_or(0);
        let (account_id, chat) = match params.chat.as_deref().map(str::trim) {
            Some(chat) if !chat.is_empty() => {
                let account_id = self.chat_account(params.account_id.as_deref()).await?;
                let chat = self.chat_jid(&account_id, chat).await?;
                (Some(account_id), Some(chat))
            }
            _ => (
                params
                    .account_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|a| !a.is_empty() && *a != "all")
                    .map(str::to_string),
                None,
            ),
        };
        let mut page: serde_json::Value = if self.bridge_port.is_some() {
            let mut path = format!(
                "/api/chats/search?q={}&limit={limit}&offset={offset}",
                crate::web::percent_encode_str(&params.q)
            );
            if let Some(account_id) = &account_id {
                path.push_str(&format!(
                    "&account_id={}",
                    crate::web::percent_encode_str(account_id)
                ));
            }
            if let Some(kind) = kind {
                path.push_str(&format!("&kind={}", chat_kind_name(kind)));
            }
            if let Some(chat) = &chat {
                path.push_str(&format!("&jid={}", crate::web::percent_encode_str(chat)));
            }
            if sort == MessageSearchSort::Recent {
                path.push_str("&sort=recent");
            }
            serde_json::from_str(&self.bridge_get(&path)?).map_err(|e| e.to_string())?
        } else {
            let page = self
                .sidecar
                .as_ref()
                .unwrap()
                .archive()
                .search_chat_messages(
                    &params.q,
                    account_id.as_deref(),
                    kind,
                    chat.as_deref(),
                    sort,
                    limit,
                    offset,
                )
                .map_err(|e| e.to_string())?;
            serde_json::to_value(page).map_err(|e| e.to_string())?
        };
        // Bold reads better in tool output than the dashboard's control-character markers.
        if let Some(hits) = page.get_mut("hits").and_then(|h| h.as_array_mut()) {
            for hit in hits {
                let bold = hit["snippet"]
                    .as_str()
                    .map(|s| s.replace([SNIPPET_MATCH_START, SNIPPET_MATCH_END], "**"));
                if let Some(bold) = bold {
                    hit["snippet"] = bold.into();
                }
            }
        }
        serde_json::to_string_pretty(&page).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Ask the account's primary phone for up to `count` messages (default 50) older than the oldest stored message of a WhatsApp chat (group or personal). Returns once the request is sent; the phone usually answers within seconds, so read whatsapp_get_chat_messages shortly after and check its `history_sync`. Call again to page further back while `status` is `more_available`. Needs the phone online, the account connected, and at least one stored message of that chat (history becomes syncable after the first new message arrives)."
    )]
    pub async fn whatsapp_sync_chat_history(
        &self,
        Parameters(params): Parameters<SyncChatHistoryParams>,
    ) -> Result<String, String> {
        let account_id = self.chat_account(params.account_id.as_deref()).await?;
        let count = params.count.unwrap_or(50);
        if !(1..=200).contains(&count) {
            return Err("count must be between 1 and 200".to_string());
        }
        let chat = self.chat_jid(&account_id, &params.chat).await?;
        if self.bridge_port.is_some() {
            return self.bridge_post_json(
                &format!("{}/history/sync", chat_path(&account_id, &chat)),
                &serde_json::json!({ "count": count }),
            );
        }
        let anchor = self
            .account_manager
            .as_ref()
            .unwrap()
            .request_chat_history(&account_id, &chat, count as i32)
            .await
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&serde_json::json!({
            "requested": true,
            "anchor_message_id": anchor.message_id,
            "anchor_timestamp_ms": anchor.timestamp_ms,
        }))
        .map_err(|e| e.to_string())
    }

    #[tool(
        description = "Ask the account's primary phone for a full history sync: the history of every chat (group and personal) since a past date `from` (unix seconds) until today, or for `days` days from it. Use it to fill chats that have no stored messages, or a past period, which whatsapp_sync_chat_history cannot reach. Waits up to 15 seconds for the phone's answer and returns the request: `state` (pending, answered, no_answer), `response` (success, declined, not_business, …), `messages_received` and a plain `message`. Only phones on the WhatsApp Business app share full history this way; a regular phone answers `not_business` whatever the period, and re-linking the number is then the way to load its history. One request per account waits for an answer at a time."
    )]
    pub async fn whatsapp_request_full_history_sync(
        &self,
        Parameters(params): Parameters<RequestFullHistorySyncParams>,
    ) -> Result<String, String> {
        let account_id = self.chat_account(params.account_id.as_deref()).await?;
        let path = format!(
            "/api/accounts/{}/history/full-sync",
            crate::web::percent_encode_str(&account_id)
        );
        let mut request = if self.bridge_port.is_some() {
            let json = self.bridge_post_json(
                &path,
                &serde_json::json!({ "from": params.from, "days": params.days }),
            )?;
            serde_json::from_str::<serde_json::Value>(&json).map_err(|e| e.to_string())?["request"]
                .take()
        } else {
            let request = self
                .account_manager
                .as_ref()
                .unwrap()
                .request_full_history_sync(&account_id, params.from, params.days)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(request).map_err(|e| e.to_string())?
        };
        // Phones answer within about a second; report the answer rather than "pending".
        for _ in 0..30 {
            if request["state"] != "pending" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let latest = if self.bridge_port.is_some() {
                serde_json::from_str::<serde_json::Value>(&self.bridge_get(&path)?)
                    .map_err(|e| e.to_string())?["request"]
                    .take()
            } else {
                let latest = self
                    .account_manager
                    .as_ref()
                    .unwrap()
                    .latest_full_history_sync(&account_id)
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(latest).map_err(|e| e.to_string())?
            };
            if latest["request_id"] == request["request_id"] {
                request = latest;
            }
        }
        serde_json::to_string_pretty(&request).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Mark a WhatsApp chat (group or personal) read or unread on every device of the account. Marking read sends read receipts (blue ticks) for its unread incoming messages, so their senders see them read; nothing else in wasche sends read receipts. Marking unread sends none. Needs the account connected. Returns the chat's `unread_count` and `marked_unread`, plus `receipts_sent` when marked read."
    )]
    pub async fn whatsapp_mark_chat_read(
        &self,
        Parameters(params): Parameters<MarkChatReadParams>,
    ) -> Result<String, String> {
        let account_id = self.chat_account(params.account_id.as_deref()).await?;
        let chat = self.chat_jid(&account_id, &params.jid).await?;
        let read = params.read.unwrap_or(true);
        if self.bridge_port.is_some() {
            return self.bridge_post_empty(&format!(
                "{}/{}",
                chat_path(&account_id, &chat),
                if read { "read" } else { "unread" }
            ));
        }
        let outcome = self
            .account_manager
            .as_ref()
            .unwrap()
            .mark_chat_read(&account_id, &chat, read)
            .await
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&outcome).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Delete a message of a WhatsApp chat (group or personal). scope 'everyone' works like WhatsApp's Delete for everyone: your own messages up to 2 days and 12 hours after sending and, in a group where this number is an admin, other members' messages too. The message's text, media and link preview are erased from the local archive as well, and it shows as deleted (`deleted` is `sender`, or `admin` when an admin deleted someone else's message). scope 'me' works like Delete for me: the message is deleted for this number only, on all its devices, and removed from the archive; everyone else still sees it. Needs the account connected. Returns `message` (the deleted message) for 'everyone', or `removed` (its row `id`) for 'me'. Deleting cannot be undone."
    )]
    pub async fn whatsapp_delete_message(
        &self,
        Parameters(params): Parameters<DeleteMessageParams>,
    ) -> Result<String, String> {
        let scope = DeleteScope::parse(&params.scope)
            .ok_or_else(|| "scope must be 'everyone' or 'me'".to_string())?;
        let message_id = params.message_id.trim();
        if message_id.is_empty() {
            return Err("message_id cannot be empty".to_string());
        }
        let account_id = self.chat_account(params.account_id.as_deref()).await?;
        let chat = self.chat_jid(&account_id, &params.jid).await?;
        if self.bridge_port.is_some() {
            return self.bridge_post_json(
                &format!(
                    "{}/messages/{}/delete",
                    chat_path(&account_id, &chat),
                    crate::web::percent_encode_str(message_id)
                ),
                &serde_json::json!({ "scope": params.scope.trim() }),
            );
        }
        let deletion = self
            .account_manager
            .as_ref()
            .unwrap()
            .delete_chat_message(&account_id, &chat, message_id, scope)
            .await
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&deletion).map_err(|e| e.to_string())
    }

    #[tool(
        description = "Edit one of your own messages in a WhatsApp chat (group or personal), like WhatsApp's Edit: the text of a text message, or the caption of a photo, video or document, up to 15 minutes after sending. Messages deleted for everyone cannot be edited. The other people in the chat see the new text marked as edited. Needs the account connected. Returns `message`, the edited message with its new `body` and `edited_ms`."
    )]
    pub async fn whatsapp_edit_message(
        &self,
        Parameters(params): Parameters<EditMessageParams>,
    ) -> Result<String, String> {
        let message_id = params.message_id.trim();
        if message_id.is_empty() {
            return Err("message_id cannot be empty".to_string());
        }
        let text = params.text.trim();
        if text.is_empty() {
            return Err("text cannot be empty".to_string());
        }
        let account_id = self.chat_account(params.account_id.as_deref()).await?;
        let chat = self.chat_jid(&account_id, &params.jid).await?;
        if self.bridge_port.is_some() {
            return self.bridge_post_json(
                &format!(
                    "{}/messages/{}/edit",
                    chat_path(&account_id, &chat),
                    crate::web::percent_encode_str(message_id)
                ),
                &serde_json::json!({ "text": text }),
            );
        }
        let message = self
            .account_manager
            .as_ref()
            .unwrap()
            .edit_chat_message(&account_id, &chat, message_id, text)
            .await
            .map_err(|e| e.to_string())?;
        serde_json::to_string_pretty(&serde_json::json!({ "message": message }))
            .map_err(|e| e.to_string())
    }
}

/// An optional chat kind argument: `group`, `personal`, or blank for both.
fn parse_chat_kind(kind: Option<&str>) -> Result<Option<ChatKind>, String> {
    match kind.map(str::trim).filter(|k| !k.is_empty()) {
        None => Ok(None),
        Some(raw) => ChatKind::parse(raw)
            .map(Some)
            .ok_or_else(|| "kind must be 'group' or 'personal'".to_string()),
    }
}

/// The `kind` query value of a chat kind.
fn chat_kind_name(kind: ChatKind) -> &'static str {
    match kind {
        ChatKind::Group => "group",
        ChatKind::Personal => "personal",
    }
}

/// `/api/chats/{account_id}/{jid}` with both segments percent-encoded.
fn chat_path(account_id: &str, jid: &str) -> String {
    format!(
        "/api/chats/{}/{}",
        crate::web::percent_encode_str(account_id),
        crate::web::percent_encode_str(jid.trim())
    )
}

impl WascheMcpServer {
    /// The given account, else the active one (asked from the daemon in bridge mode).
    async fn chat_account(&self, account_id: Option<&str>) -> Result<String, String> {
        if let Some(id) = account_id.map(str::trim).filter(|a| !a.is_empty()) {
            return Ok(id.to_string());
        }
        if self.bridge_port.is_some() {
            let json = self.bridge_get("/api/accounts")?;
            let accounts: Vec<crate::account::AccountSummary> =
                serde_json::from_str(&json).map_err(|e| e.to_string())?;
            return accounts
                .iter()
                .find(|a| a.is_active)
                .or_else(|| accounts.first())
                .map(|a| a.account_id.clone())
                .ok_or_else(|| "No WhatsApp account is configured".to_string());
        }
        Ok(self
            .account_manager
            .as_ref()
            .unwrap()
            .get_active_account_id()
            .await)
    }

    /// The chat `raw` names (a chat JID or a phone number), with a LID resolved to the phone
    /// number when the account knows it (by the daemon in bridge mode).
    async fn chat_jid(&self, account_id: &str, raw: &str) -> Result<String, String> {
        let not_a_chat = || format!("'{}' is not a chat JID or phone number", raw.trim());
        if self.bridge_port.is_some() {
            return crate::whatsapp::chat_jid_from_input(raw).ok_or_else(not_a_chat);
        }
        self.account_manager
            .as_ref()
            .unwrap()
            .resolve_chat_jid(account_id, raw)
            .await
            .ok_or_else(not_a_chat)
    }

    fn change_group_members(
        &self,
        params: ContactGroupMembersParams,
        adding: bool,
    ) -> Result<String, String> {
        let contacts: Vec<String> = params
            .contacts
            .into_iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
        if contacts.is_empty() {
            return Err("Contacts list cannot be empty".to_string());
        }
        let group_id = self.require_group(params.group_id, params.group_name.as_deref())?;
        let (changed, unresolved) = if self.bridge_port.is_some() {
            let path = if adding {
                format!("/api/contact-groups/{}/members", group_id)
            } else {
                format!("/api/contact-groups/{}/members/delete", group_id)
            };
            let json =
                self.bridge_post_json(&path, &serde_json::json!({ "contact_ids": contacts }))?;
            let val: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            (
                val[if adding { "added" } else { "removed" }]
                    .as_u64()
                    .unwrap_or(0) as usize,
                serde_json::from_value::<Vec<String>>(val["unresolved"].clone())
                    .unwrap_or_default(),
            )
        } else {
            let archive = self.sidecar.as_ref().unwrap().archive();
            let change = if adding {
                archive.add_contacts_to_group(group_id, &contacts, now_secs())
            } else {
                archive.remove_contacts_from_group(group_id, &contacts, now_secs())
            }
            .map_err(|e| e.to_string())?;
            (change.changed, change.unresolved)
        };
        let mut message = if adding {
            format!("Added {} contact(s) to group #{}.", changed, group_id)
        } else {
            format!("Removed {} contact(s) from group #{}.", changed, group_id)
        };
        if !unresolved.is_empty() {
            message.push_str(&format!(
                " Not matched to any contact: {}.",
                unresolved.join(", ")
            ));
        }
        Ok(message)
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// Stores a `custom_fields` value as JSON text; a JSON string is taken as already-encoded JSON.
fn custom_fields_to_json(value: serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s,
        other => other.to_string(),
    }
}

/// Reads a file to send or attach. An empty file is an error: it would arrive as a 0 KB
/// attachment. `label` starts the error message.
fn read_source_file(path: &std::path::Path, label: &str) -> Result<Vec<u8>, String> {
    if !path.exists() {
        return Err(format!("{} not found at path: '{}'", label, path.display()));
    }
    let data = std::fs::read(path).map_err(|e| format!("Failed to read file: {}", e))?;
    if data.is_empty() {
        return Err(format!("{} is empty: '{}'", label, path.display()));
    }
    Ok(data)
}

/// A file in the shape the daemon's send and attachment routes read.
fn bridge_attachment(
    file_name: &str,
    mime_type: &str,
    data: &[u8],
    send_as: &str,
) -> serde_json::Value {
    use base64::Engine;
    serde_json::json!({
        "file_name": file_name,
        "mime_type": mime_type,
        "file_data": base64::engine::general_purpose::STANDARD.encode(data),
        "send_as": send_as,
    })
}

fn detect_mime_type(path: &std::path::Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "txt" => "text/plain",
        "csv" => "text/csv",
        _ => "application/octet-stream",
    }
}
