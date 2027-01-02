# MCP Tools Reference

Wasche exposes **58 [Model Context Protocol](https://modelcontextprotocol.io) tools** across 9 categories. The `wasche` MCP process is a bridge: it forwards every call to the background daemon's REST API (starting the daemon when none runs), so all agents and sessions share one daemon, its SQLite archive and its WhatsApp engines.

The tools are defined in [`src/mcp.rs`](../src/mcp.rs), and their parameter descriptions come from the schemas there.

Parameter notation:

- `name?` marks an optional parameter.
- `a?` \| `b?` means either one, e.g. a group by `group_id` or by `group_name`.
- Phone numbers are accepted in any international format (`+62 812-3456-7890`, `628123456789`) or as a WhatsApp JID.

## Categories

1. [Account & Connection Lifecycle](#1-account--connection-lifecycle-9-tools) (9)
2. [Direct Messaging & Media](#2-direct-messaging--media-3-tools) (3)
3. [Contacts & Address Book](#3-contacts--address-book-5-tools) (5)
4. [Broadcast Campaigns & Anti-Ban Pacing](#4-broadcast-campaigns--anti-ban-pacing-9-tools) (9)
5. [Campaign Queue, Attachments & Multi-Sender Pooling](#5-campaign-queue-attachments--multi-sender-pooling-10-tools) (10)
6. [Execution Runs & Delivery Logs](#6-execution-runs--delivery-logs-3-tools) (3)
7. [Dashboard & Monitoring](#7-dashboard--monitoring-1-tool) (1)
8. [Contact Groups & Spreadsheet Import](#8-contact-groups--spreadsheet-import-9-tools) (9)
9. [WhatsApp Chats](#9-whatsapp-chats-9-tools) (9)

## 1. Account & Connection Lifecycle (9 Tools)

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_list_accounts` | _none_ | Lists all registered accounts, connection states (`Connected`, `Connecting`, `Disconnected`, or `Failed` with the reason an account is not started), phone numbers, and active indicator. Each account also shows `link_history_days` and `history_sync`: the history its phone is sending or sent last (after linking or a full history sync request), with `state` (`receiving`, `done`, `quiet`), `progress` (percent, when the phone reports it), `parts` received and new `messages` stored. |
| `whatsapp_add_account` | `account_id`, optional `link_history_days` | Registers a new account identifier and begins pairing. An ID that differs only in upper and lower case from an existing one is refused. If the folder `accounts/<account_id>` holds a login that was kept, the account uses it and the answer names its phone number; a copy of a login that another account uses is refused. `link_history_days` (1–3650, default 365) is how far back the phone is asked to send history when the number is linked; the phone may send less. |
| `whatsapp_set_active_account` | `account_id` | Switches the default active account for subsequent operations. |
| `whatsapp_remove_account` | `account_id` | Shuts down account engine, drops connection, and removes local workspace. Fails, and keeps the account, when its login can't be deleted because a program uses the folder. |
| `whatsapp_rename_account` | `old_account_id`, `new_account_id` | Renames an account identifier across databases, directories, and campaigns. The account disconnects for a moment and reconnects without linking again. While the phone is sending chat history, it waits up to 10 seconds for the part that is being loaded, then fails and asks to try again later. Refused while the account is sending a campaign, and when the new ID differs only in upper and lower case from another account's; if the account's folder can't be moved, nothing changes. |
| `whatsapp_get_status` | `account_id?` | Checks WhatsApp connection status, paired phone number, and push name. |
| `whatsapp_get_qr_code` | `account_id?` | Generates WhatsApp pairing QR code (raw string, terminal ASCII, deep link, local HTML file). Without a code to scan, it says why and what to do next (`hint` in the daemon's answer). An account whose connection ends before a number is linked needs `whatsapp_reset_account_pairing` for a new code. |
| `whatsapp_pair_with_phone` | `phone_number`, `account_id?` | Requests an 8-character pairing code to link phone without scanning QR. Through the daemon, the answer is JSON with the code in `pairing_code`. The code works for 3 minutes, and a new one replaces it. |
| `whatsapp_reset_account_pairing` | `account_id`, optional `link_history_days` | Clears local pairing session and keys for an account, preparing it for re-pairing. `link_history_days` sets the history asked for when the number is linked again. |

## 2. Direct Messaging & Media (3 Tools)

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_send_direct` | `recipient`, `message?`, `attachment_path?`, `send_as?`, `account_id?` | Sends an immediate message, inline media, or document attachment to a phone number, WhatsApp JID, or chat JID from `whatsapp_list_chats` (a group chat JID `…@g.us` sends to that group). |
| `whatsapp_send_media` | `recipient`, `file_path`, `caption?`, `account_id?` | Sends an inline photo, video, or audio file (compressed by WhatsApp, max 16MB) with optional caption. `recipient` accepts a group chat JID. |
| `whatsapp_send_document` | `recipient`, `file_path`, `caption?`, `file_name?`, `account_id?` | Sends an uncompressed document or raw file (PDF, spreadsheet, raw 4K video/photo up to 100MB) with optional caption. `recipient` accepts a group chat JID. |

Sending to a group chat is refused when the account is offline, has left the group, is not a participant, or is a plain member of an announcement-only group. Every sent message, including campaign deliveries, is stored in the recipient's local chat history (the group, or the person's personal chat) right away.

## 3. Contacts & Address Book (5 Tools)

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_list_contacts` | `query?`, `limit?`, `offset?`, `account_id?`, `group_id?`, `group_name?` | Searches and lists contacts in the WhatsApp archive by name or phone number, optionally filtered by account and contact group. Returns `contacts` (each with the groups it belongs to) and the `total` number of matches for paging. |
| `whatsapp_sync_contacts` | `account_id?` | Triggers a Peer AppState contact synchronization (`CriticalUnblockLow`) to fetch address book names from WhatsApp. |
| `whatsapp_get_contact_avatar` | `jid` | Fetches the high-resolution profile avatar picture URL for a contact (JID or phone number). |
| `whatsapp_update_contact` | `jid_or_phone`, `name` | Sets or updates custom display name for a contact in the archive (auto-deriving first name and propagating to template variables). |
| `whatsapp_list_contact_accounts` | _none_ | Lists the accounts that have contacts in the archive, with each account's contact count. |

## 4. Broadcast Campaigns & Anti-Ban Pacing (9 Tools)

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_schedule_broadcast` | `name`, `template`, `recipients`, `attachment_path?`, `send_as?`, `account_id?`, `account_ids?`, `scheduled_at?`, `min_delay_secs?`, `max_delay_secs?` | Schedules or immediately launches a broadcast campaign with human-like anti-ban pacing and multi-sender pooling. |
| `whatsapp_list_broadcasts` | `status?`, `account_id?` | Lists broadcast campaigns filtered by status (`draft`, `running`, `paused`, `completed`, `aborted`) or sender account. |
| `whatsapp_get_broadcast_status` | `campaign_id` | Queries live progress, delivery metrics, recent recipients, and recent logs for a campaign. |
| `whatsapp_control_broadcast` | `campaign_id`, `action` | Controls a campaign: `pause`, `resume`, `abort`, `delete`, `rerun` (every recipient), `retry_failed`, `resend_aborted`, or `send_new` (only the recipients flagged new; completed, failed or aborted campaigns). |
| `whatsapp_delete_broadcast` | `campaign_id` | Permanently deletes a broadcast campaign and its associated recipient queue from SQLite. |
| `whatsapp_rename_campaign` | `campaign_id`, `new_name` | Renames an existing broadcast campaign. |
| `whatsapp_duplicate_campaign` | `campaign_id`, `include_recipients`, `new_name?` | Copies a campaign into a new draft: template, sender accounts, delay range and attachments (as its own files). `include_recipients: true` copies every recipient with its template variables, reset to `queued`; `false` starts the copy with none. |
| `whatsapp_update_campaign_template` | `campaign_id`, `template` | Updates the message template body of an existing campaign (supports `{name}`, `{phone}`, `{sender_name}`, `{device_name}`, `{key}`). |
| `whatsapp_update_campaign_delay_range` | `campaign_id`, `min_delay_secs`, `max_delay_secs` | Updates the anti-ban delay jitter range (minimum and maximum random delay between messages in seconds). |

## 5. Campaign Queue, Attachments & Multi-Sender Pooling (10 Tools)

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_list_campaign_recipients` | `campaign_id`, `query?`, `status?`, `limit?`, `offset?` | Lists target recipient contacts of a campaign with optional search by name/number and status filter (`queued`, `sent`, `failed`, `aborted`, or `new`). Recipients added to a campaign that already had recipients are flagged `is_new` until a run sends to them. |
| `whatsapp_list_campaign_variables` | `campaign_id` | Lists the template variables a campaign can use: built-in `{name}`, `{first_name}`, `{phone}`, `{jid}`, `{sender_name}` and `{sender_first_name}` (profile name of the account sending each message), `{device_name}` (that account's device name in Wasche) plus every imported column its recipients carry (e.g. `{invoice_no}`). |
| `whatsapp_add_campaign_recipients` | `campaign_id`, `recipients?`, `group_id?`, `group_name?`, `default_country_code?` | Adds target recipients (with optional custom variable fields) and/or every member of a contact group. Invalid numbers are reported and skipped; valid recipients are saved to the contacts archive. |
| `whatsapp_delete_campaign_recipients` | `campaign_id`, `recipient_ids` | Removes target recipient contacts from an existing broadcast campaign queue. |
| `whatsapp_resend_recipient` | `campaign_id`, `recipient_id` | Requeues an individual recipient that previously failed or was aborted. |
| `whatsapp_attach_campaign_media` | `campaign_id`, `file_path`, `send_as?` | Attaches a photo, video, or document to an existing campaign. |
| `whatsapp_remove_campaign_attachments` | `campaign_id`, `file_name?` | Removes specific or all attachments from an existing campaign. |
| `whatsapp_set_campaign_attachment_mode` | `campaign_id`, `file_name`, `send_as` | Toggles delivery mode (`media` for inline playable vs `document` for raw uncompressed file up to 100MB). |
| `whatsapp_add_campaign_sender` | `campaign_id`, `account_id` | Adds a sender WhatsApp account to an existing campaign for multi-account pooling and load balancing. |
| `whatsapp_remove_campaign_sender` | `campaign_id`, `account_id` | Removes a sender WhatsApp account from an existing campaign (enforces at least 1 remaining sender). |

## 6. Execution Runs & Delivery Logs (3 Tools)

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_list_campaign_runs` | `campaign_id` | Lists all execution runs for a campaign (Run #1, Run #2, etc.) with sent/failed counts, status, and duration. |
| `whatsapp_get_campaign_logs` | `campaign_id`, `query?`, `status?`, `limit?` | Retrieves recent delivery logs across all execution runs of a campaign with search and status filtering. |
| `whatsapp_get_run_logs` | `campaign_id`, `run_id?`, `query?`, `status?`, `limit?` | Retrieves detailed delivery logs for a specific run (or latest run) with search and status filter (`sent`, `failed`, `retrying`). |

## 7. Dashboard & Monitoring (1 Tool)

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_open_dashboard` | _none_ | Opens the live web dashboard in the default browser (`http://127.0.0.1:3030`). |

## 8. Contact Groups & Spreadsheet Import (9 Tools)

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_list_contact_groups` | _none_ | Lists all contact groups with their member counts. |
| `whatsapp_create_contact_group` | `name`, `description?`, `color?` | Creates a named contact group (names are unique, case-insensitive), optionally with a badge color such as `#53bdeb`. |
| `whatsapp_update_contact_group` | `group_id?` \| `group_name?`, `new_name?`, `description?`, `color?` | Renames a contact group, changes its description, and/or sets its badge color (`""` goes back to the automatic color). |
| `whatsapp_delete_contact_group` | `group_id?` \| `group_name?` | Deletes a group and its memberships; the contacts are kept. |
| `whatsapp_add_contacts_to_group` | `group_id?` \| `group_name?`, `contacts` | Assigns contacts (JIDs, contact IDs, or phone numbers) to a group. |
| `whatsapp_remove_contacts_from_group` | `group_id?` \| `group_name?`, `contacts` | Removes contacts from a group. |
| `whatsapp_delete_contacts` | `contacts` | Deletes contacts (JIDs, contact IDs, or phone numbers) from the contacts archive with their account links and group memberships. Queued campaign recipients are kept. |
| `whatsapp_import_contacts` | `file_path?` \| `contacts?`, `phone_column?`, `name_column?`, `default_country_code?`, `account_id?`, `group_id?` \| `group_name?` \| `new_group_name?` | Imports contacts from a `.csv` / `.xlsx` / `.xls` file or an inline list, optionally linking them to an account and adding them to an existing or new group. |
| `whatsapp_import_campaign_recipients` | `campaign_id`, `file_path`, `phone_column?`, `name_column?`, `default_country_code?` | Imports campaign recipients from a spreadsheet. Extra columns become template variables using their snake_case header (`Invoice No` → `{invoice_no}`). |

## 9. WhatsApp Chats (9 Tools)

The chats of each linked number: group chats (`…@g.us`) and personal 1:1 chats with people (`…@s.whatsapp.net`). Group chats are not the Contact Groups of section 8, which are your own contact segments. A person who writes from a LID (`…@lid`) is shown under their phone number once WhatsApp shares it, as one chat. The chat lists, group metadata, members, and message history are cached in the local archive; history covers messages received or sent while Wasche is linked, plus older messages synced from the phone on demand. Status updates, broadcast lists, channels and the number's own chat are not stored.

Read state follows the phone: a chat read or marked unread there, or replied to from any device, updates `unread_count` and `marked_unread` here. Incoming messages newer than a chat's read point (`read_upto_ms`) are unread; reactions and history notices do not count. Reading chats with these tools never marks them read and never sends read receipts (blue ticks): only `whatsapp_mark_chat_read` does. Own messages carry their ticks as `status`, kept current from WhatsApp's receipts.

Deleted and edited messages follow WhatsApp too. A message deleted for everyone, by its sender or by a group admin, keeps its place, time, sender and `kind` but has `deleted` set (`sender` or `admin`) and no content: its text, caption, file name, thumbnail, preview and cached media are erased, and search no longer finds it. Replies keep the snippet they quote, as on the phone. An edited message carries its newest text or caption and `edited_ms`, when that edit was made. A message deleted for this number (here or on its phone) is removed from the archive.

| Tool Name | Parameters | Description |
| :--- | :--- | :--- |
| `whatsapp_list_chats` | `account_id?`, `kind?`, `query?`, `refresh?` | Lists the chats of one account (or every account when omitted), each with `kind` (`group` or `personal`), `jid`, last message time, stored message count, `unread_count`, `marked_unread` and `read_upto_ms`. Group chats add subject, member count, community parent / sub-group, own role and `left_at`; personal chats add contact name and phone number and come newest first. `kind` picks `group` or `personal` (both when omitted). `query` matches subjects, names, phone numbers and JIDs. `refresh` lists the groups from WhatsApp first (connected accounts only). |
| `whatsapp_get_group_chat` | `account_id?`, `group_jid`, `refresh?` | Returns a group chat's metadata (description with owner and date, creator, creation time, announcement / locked / disappearing-message settings, parent community) and members with roles and contact names, plus whether this number can send to it. Fetched from WhatsApp when the cache is missing or older than 10 minutes; served from the cache while the account is offline. |
| `whatsapp_get_chat_messages` | `account_id?`, `chat`, `before_ms?` \| `around_message_id?` \| `around_ms?`, `limit?` | Reads the stored history of a group or personal chat (`chat` is a chat JID or a phone number), newest first (`limit` 1–200, default 50). Page backwards with `before_ms` set to the oldest `timestamp_ms` of the previous page while `has_more_before` (also returned as `has_more`) is true; `has_more_after` tells whether newer messages are stored. `around_message_id` (a `message_id`, e.g. from `whatsapp_search_messages`) or `around_ms` (unix ms) returns the messages around that point instead, about half older and half newer, plus `anchor_id`, the row `id` of the anchor message. Messages sharing a timestamp always come on the same page. Own messages carry `status` (`pending`, `sent`, `delivered`, `read`, `played` or `error`; null when unknown) and, in group chats, `receipts`: how many members got (`delivered`), read and played them out of `total` (the members other than this number, null when unknown). A group message counts as delivered or read once every member got or read it. Photos and videos sent in HD or original quality have `hd` true: WhatsApp delivers them as the standard file followed by the better one (or a copy in another video codec), stored and listed as one message. Every message carries `deleted` (null, `sender` or `admin`) and `edited_ms` (null when unedited). `history_sync` reports the last phone request: when the phone answered (`answered_at_ms`, null while waiting), how many new messages it sent (`received`) and what it says is left (`status`: `more_available`, `complete` or `no_access`). |
| `whatsapp_search_messages` | `q`, `account_id?`, `kind?`, `chat?`, `sort?`, `limit?`, `offset?` | Searches the stored messages of the listed chats by text, best match first and newest first among equal matches, or newest first with `sort` = `recent` (`relevance` is the default). Every word of `q` (at least 2 characters) must match the start of a word in the message text or file name, accents ignored; quotes and search operators are taken as plain text. `account_id`, `kind` (`group` or `personal`) and `chat` (a chat JID or a phone number) narrow the search; `limit` is 1–100 (default 30) and `offset` skips hits for paging while `has_more` is true. Each hit names its chat (`account_id`, `chat_jid`, `chat_kind`, `chat_title`), the message (`message_id`, `row_id`, `timestamp_ms`, `from_me`, `sender_name`) and a `snippet` of the text around the match, with matched words in `**bold**` and `…` where text was cut. Open a hit in context with `whatsapp_get_chat_messages` and `around_message_id`. |
| `whatsapp_sync_chat_history` | `account_id?`, `chat`, `count?` | Asks the primary phone for up to `count` (1–200, default 50) messages older than the oldest stored one of a group or personal chat (`chat` is a chat JID or a phone number). The phone usually answers within seconds; check `history_sync` in `whatsapp_get_chat_messages`, and call again to page further back while `status` is `more_available`. Needs the phone online, a connected account and at least one stored message of the chat: history becomes syncable after the first new message arrives. |
| `whatsapp_request_full_history_sync` | `account_id?`, `days?`, `from?` | Asks the primary phone for the history of every chat since a past date `from` (unix seconds) until today, or for `days` days (1–3650) from it; `days` alone asks for the last N days, and the phone's defaults apply when both are absent. Reaches chats with no stored message, and older periods, which `whatsapp_sync_chat_history` cannot. Waits up to 15 seconds for the phone's answer and returns the request: `state` (`pending`, `answered`, `no_answer`), `response` (`success`, `declined`, `not_business`, `time_expired`, `generic_error`, …), `messages_received` and a plain `message`. Only the WhatsApp Business app shares full history this way; a regular phone answers `not_business`, and re-linking the number loads its history instead. One request per account waits for an answer at a time. REST: `POST` / `GET /api/accounts/{id}/history/full-sync`. |
| `whatsapp_mark_chat_read` | `account_id?`, `jid`, `read?` | Marks a group or personal chat (`jid` is a chat JID or a phone number) read (`read` true, the default) or unread (`read` false) on every device of the account. Marking read sends read receipts for the chat's unread incoming messages, so their senders see blue ticks; in a personal chat WhatsApp keeps them to the number's own devices when its read receipts privacy setting is off, while group chats always get them. Marking unread sends no receipts. Needs a connected account. Returns `unread_count`, `marked_unread` and, when marked read, `receipts_sent`. |
| `whatsapp_delete_message` | `account_id?`, `jid`, `message_id`, `scope` | Deletes a message of a group or personal chat (`jid` is a chat JID or a phone number). `scope` `everyone` is WhatsApp's Delete for everyone: own messages up to 2 days and 12 hours after sending and, in a group where this number is an admin (`is_admin` in `whatsapp_get_group_chat`), other members' messages in the same window. The message is erased locally too and returned as `message`, with `deleted` `sender` or `admin`. `scope` `me` is Delete for me: the message is deleted for this number on all its devices and removed from the archive; returns `removed`, its row `id`. A message WhatsApp does not let this number delete is refused with code `not_allowed`, one past the window with `too_old`. Needs a connected account. Cannot be undone. |
| `whatsapp_edit_message` | `account_id?`, `jid`, `message_id`, `text` | Replaces the text of an own text message, or the caption of an own photo, video or document, with `text` (not empty), up to 15 minutes after sending, as WhatsApp's Edit does. Messages deleted for everyone cannot be edited. Refused with code `not_allowed` or `too_old` otherwise. Needs a connected account. Returns `message`, the edited message with its new `body` and `edited_ms`. |
