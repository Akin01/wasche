//! Thin `rmcp` MCP router delegating all 19 tools to [`crate::tools`].
//!
//! Wasche previously kept all 58 tool schemas, handlers, and formatting in this single 3,602-line
//! file. Each tool now lives in its own focused folder under `src/tools/<tool_name>/`.

use std::sync::Arc;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};

use crate::account::AccountManager;
use crate::sidecar::SidecarHandle;
use crate::tools::{
    ToolContext,
    delete_message::{self, DeleteMessageArgs},
    get_chat::{self, GetChatArgs},
    get_message::{self, GetMessageArgs},
    list_campaign::{self, ListCampaignArgs},
    list_chat::{self, ListChatArgs},
    list_contact::{self, ListContactArgs},
    manage_account::{self, ManageAccountArgs},
    manage_campaign::{self, ManageCampaignArgs},
    manage_campaign_audience::{self, ManageCampaignAudienceArgs},
    manage_contact::{self, ManageContactArgs},
    manage_group_member::{self, ManageGroupMemberArgs},
    manage_profile::{self, ManageProfileArgs},
    open_dashboard::{self, OpenDashboardArgs},
    search_message::{self, SearchMessageArgs},
    send_message::{self, SendMessageArgs},
    status::{self, StatusArgs},
    sync_history::{self, SyncHistoryArgs},
    update_chat_setting::{self, UpdateChatSettingArgs},
    update_message::{self, UpdateMessageArgs},
};

/// MCP server exposing Wasche's 19 streamlined tools in direct or daemon-bridge mode.
#[derive(Clone)]
pub struct WascheMcpServer {
    ctx: ToolContext,
}

impl WascheMcpServer {
    pub fn new(account_manager: Arc<AccountManager>, sidecar: Arc<SidecarHandle>) -> Self {
        Self {
            ctx: ToolContext::new_direct(account_manager, sidecar),
        }
    }

    pub fn with_web_port(mut self, port: u16) -> Self {
        self.ctx = self.ctx.with_web_port(port);
        self
    }

    pub fn new_bridge(port: u16) -> Self {
        Self {
            ctx: ToolContext::new_bridge(port),
        }
    }

    /// Borrows the underlying execution context (useful for integration tests).
    pub fn context(&self) -> &ToolContext {
        &self.ctx
    }

    /// Returns all registered MCP tool definitions and generated JSON input schemas.
    pub fn list_registered_tools() -> Vec<rmcp::model::Tool> {
        Self::tool_router().list_all()
    }
}

#[tool_router(server_handler)]
impl WascheMcpServer {
    // ── Account, Profile & Dashboard (4 tools) ──────────────────────────────

    #[tool(
        description = "List registered WhatsApp accounts with their connection state, history sync progress, and contact counts."
    )]
    pub async fn status(&self, Parameters(args): Parameters<StatusArgs>) -> CallToolResult {
        status::execute(&self.ctx, args).await.into_call_tool_result()
    }

    #[tool(
        description = "Add, activate, rename, remove, or link a WhatsApp account (QR code, phone pairing code, or pairing reset). Choose one action per call."
    )]
    pub async fn manage_account(
        &self,
        Parameters(args): Parameters<ManageAccountArgs>,
    ) -> CallToolResult {
        manage_account::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Inspect or update the linked account's own WhatsApp profile (display name, About text, or photo). Choose one action per call."
    )]
    pub async fn manage_profile(
        &self,
        Parameters(args): Parameters<ManageProfileArgs>,
    ) -> CallToolResult {
        manage_profile::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(description = "Open the Wasche live web dashboard in the default browser.")]
    pub async fn open_dashboard(
        &self,
        Parameters(args): Parameters<OpenDashboardArgs>,
    ) -> CallToolResult {
        open_dashboard::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    // ── Chats & Contacts (4 tools) ──────────────────────────────────────────

    #[tool(
        description = "Find direct and group chats in the local archive. Use the returned chat ID for follow-up calls."
    )]
    pub async fn list_chat(&self, Parameters(args): Parameters<ListChatArgs>) -> CallToolResult {
        list_chat::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Inspect a direct or group chat. For groups, set include_members to true to include members and roles."
    )]
    pub async fn get_chat(&self, Parameters(args): Parameters<GetChatArgs>) -> CallToolResult {
        get_chat::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Search and list contacts in the WhatsApp archive, or list custom contact segments (not @g.us group chats) with view: \"groups\"."
    )]
    pub async fn list_contact(
        &self,
        Parameters(args): Parameters<ListContactArgs>,
    ) -> CallToolResult {
        list_contact::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Sync address-book names, fetch a contact avatar, manage contacts (update, delete, import), or manage custom contact groups/segments (create_group, update_group, delete_group, add_to_group, remove_from_group). Choose one action per call."
    )]
    pub async fn manage_contact(
        &self,
        Parameters(args): Parameters<ManageContactArgs>,
    ) -> CallToolResult {
        manage_contact::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    // ── History & Search (3 tools) ──────────────────────────────────────────

    #[tool(
        description = "Read a page of locally stored messages in one chat, or read the surrounding context for a message ID or timestamp."
    )]
    pub async fn get_message(&self, Parameters(args): Parameters<GetMessageArgs>) -> CallToolResult {
        get_message::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Search locally stored message text and file names across the account or within one chat."
    )]
    pub async fn search_message(
        &self,
        Parameters(args): Parameters<SearchMessageArgs>,
    ) -> CallToolResult {
        search_message::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Request older message history from the primary phone for one chat or for the whole account."
    )]
    pub async fn sync_history(
        &self,
        Parameters(args): Parameters<SyncHistoryArgs>,
    ) -> CallToolResult {
        sync_history::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    // ── Messaging, Chat Updates & Group Membership (5 tools) ────────────────

    #[tool(
        description = "Send text, an attachment, or both together (text becomes the caption) to one exact chat or phone number. Optionally quote a message with reply_to_message_id."
    )]
    pub async fn send_message(
        &self,
        Parameters(args): Parameters<SendMessageArgs>,
    ) -> CallToolResult {
        send_message::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Apply one read, archive/unarchive, pin/unpin, mute/unmute, or disappearing-message setting to a chat."
    )]
    pub async fn update_chat_setting(
        &self,
        Parameters(args): Parameters<UpdateChatSettingArgs>,
    ) -> CallToolResult {
        update_chat_setting::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Edit a sent message (within 15 minutes) or change its reaction, star, or pin state. Choose one action per call."
    )]
    pub async fn update_message(
        &self,
        Parameters(args): Parameters<UpdateMessageArgs>,
    ) -> CallToolResult {
        update_message::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(description = "Delete one message for me or revoke it for everyone.")]
    pub async fn delete_message(
        &self,
        Parameters(args): Parameters<DeleteMessageArgs>,
    ) -> CallToolResult {
        delete_message::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Add, remove, promote, or demote members of a real WhatsApp @g.us group chat, or leave the group as the linked account."
    )]
    pub async fn manage_group_member(
        &self,
        Parameters(args): Parameters<ManageGroupMemberArgs>,
    ) -> CallToolResult {
        manage_group_member::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    // ── Broadcast Campaigns (3 tools) ───────────────────────────────────────

    #[tool(
        description = "Inspect broadcast campaigns, progress status, recipients, template variables, execution runs, or delivery logs."
    )]
    pub async fn list_campaign(
        &self,
        Parameters(args): Parameters<ListCampaignArgs>,
    ) -> CallToolResult {
        list_campaign::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Create/schedule, control, rename, duplicate, delete, or update the template or delay range of a broadcast campaign. Choose one action per call."
    )]
    pub async fn manage_campaign(
        &self,
        Parameters(args): Parameters<ManageCampaignArgs>,
    ) -> CallToolResult {
        manage_campaign::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }

    #[tool(
        description = "Manage a campaign's recipients, attachments, or pooled sender accounts. Choose one action per call."
    )]
    pub async fn manage_campaign_audience(
        &self,
        Parameters(args): Parameters<ManageCampaignAudienceArgs>,
    ) -> CallToolResult {
        manage_campaign_audience::execute(&self.ctx, args)
            .await
            .into_call_tool_result()
    }
}
