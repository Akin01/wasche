# Changelog

All notable changes to the **Wasche** project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---
## [Unreleased]

### Going back to an older version
Versions up to 0.5.0 delete every folder in `accounts/` (in the data folder) whose name is not exactly the ID of an account, with the login in it. Before you start one of them again, `accounts/` must hold only folders named exactly like the accounts on the Devices page, upper and lower case included:
1. If an account says that its login is in another folder, settle that first, as its message describes.
2. If a folder differs from its account only in upper and lower case, rename the account to another ID and back. The folder follows.
3. Stop wasche and move every other folder out of `accounts/`, for example kept logins and copies.

### Fixed
- **Renaming an account** keeps its login. On Windows, renaming a connected account lost its login at the next start, and the number had to be linked again. The account now reconnects under its new ID right away and after a restart, and campaigns with several senders follow the new ID too. If its folder can't be moved, the rename fails with the reason and the account goes on under its old ID. An account that is sending a campaign can be renamed after the campaign is paused or finished. While the phone is sending chat history, the rename waits up to 10 seconds for the part that is being loaded, and otherwise says to try again later, instead of cutting it off or leaving it under the old ID.
- **Accounts renamed by an older version**: if wasche has not been restarted since the rename, the first start of this version finds the login and gives it back to the account.
- **An account whose login is in another folder**, because a rename was interrupted or could not be undone, no longer starts with a QR code and an empty session. It shows why it is not connected and names the folder, and it connects again once the folder is free. When it is unclear which account a login belongs to, the accounts it may belong to say so, with the full path of each folder and the phone number in it. **Get a new QR code** links the number again instead; no kept login is deleted.
- **Adding an account with the name of a kept folder** uses its login again. The API, MCP and the dashboard now say so, with the phone number. A copy of a login that another account uses is refused, because one login can't run twice.
- **Account IDs that differ only in upper and lower case**: adding `DEFAULT` beside `default` deleted the login of `default` on Windows and macOS. Such an ID is now refused on every system, when adding and when renaming; changing only the case of an account's own ID works. If you already have two such accounts sharing one login, only the first one connects, and the other says why; remove either one and the other keeps the login.
- **QR code window**: left open for 30 seconds on a linked account that was offline, it deleted the account's login to show a new code. For a linked account it now says that the number is offline and offers **Get a new QR code**, for example after you removed the device on the phone. A code that was already used is not shown again, and a number that is linked in the last seconds of a code keeps its login.
- **Unlinking by mistake**: **Get a new QR code** and **Reset pairing** ask first when the account is linked, because they delete its login and the number has to be scanned again.
- **Reconnecting after an outage**: when WhatsApp's servers accepted connections and then dropped them, one offline account could try to log in more than 20 times a second. An account now makes one attempt at a time and waits longer after each one: 1, 1, 2, 3, 5, 8 seconds and so on, up to about 15 minutes. After a loss of a few seconds it is back within seconds, as before. After a long outage it can take up to about 15 minutes to come back (before: up to 1 minute); restarting wasche connects it at once. Campaigns wait for the account: its contacts stay queued, without using up a retry, and other connected senders go on.
- **Account status**: an account that lost its connection no longer shows **Connected** while it reconnects, and one whose session WhatsApp ended shows **Disconnected**.
- **QR codes of an account without a number**: when the connection ends before a number is linked, the account stops and its old code is no longer shown. An open QR window gets a new code within 30 seconds; `whatsapp_get_qr_code` says to call `whatsapp_reset_account_pairing`, and `GET /api/accounts/{id}/qr` has the same text in `hint`.
- **Linking by phone number** in the dashboard shows the pairing code. Before, it said "Could not request a pairing code" even when WhatsApp had given one. The window tells where to enter the code, says when it no longer works, and closes when the account is connected. Requesting a code works also when the account's last connection to WhatsApp has ended, and replaces an earlier code, for example after a mistyped number. An account that is linked asks before it is unlinked. In the API, `POST /api/accounts/{id}/pair-phone` and `whatsapp_pair_with_phone` through the daemon now answer with the code in `pairing_code` (before: `code`), as adding an account does, and `GET /api/accounts/{id}/qr` has the code in `pairing_code` while it can be entered.
- **Removing an account** fails with the reason, and keeps the account, when its login can't be deleted because a program uses the folder. Before, it reported success and left the login on disk.
- **Attachments sent by MCP tools** ([#25](https://github.com/Akin01/wasche/issues/25)): files sent with `whatsapp_send_direct`, `whatsapp_send_media` and `whatsapp_send_document`, or added to a campaign with `whatsapp_attach_campaign_media`, no longer arrive empty (0 KB) through the daemon. The daemon also reads the files that MCP servers up to 0.5.0 send, so updating the daemon is enough. A file that is missing its content, empty or not valid base64 is now refused with a `400` that names it, before anything is sent, saved or created, on direct sends, campaign attachments and new campaigns; the MCP tools refuse an empty source file. Campaign files attached through MCP before this fix are still empty: attach them again.
- **Group sends** ([#28](https://github.com/Akin01/wasche/issues/28)): sending to a group with other members no longer fails with `400 bad-request`, a refusal WhatsApp's servers began in December. A send still fails, with `required sender-key distribution failed` and the reason, when a member's phone cannot be given the encryption key: WhatsApp refuses or limits the key requests, they time out, or the connection drops. Campaigns try a group again when the connection drops or a key request times out before the message is sent. The WhatsApp engine is now the whatsapp-rust 0.9 release instead of a pinned commit.

## [0.5.0] - 2026-12-06

### Summary
Chats release: a **Chats** page with the group and personal chats of every linked number, their history, search, read state, deletions and edits ([#10](https://github.com/Akin01/wasche/issues/10), [#14](https://github.com/Akin01/wasche/issues/14)), full history sync from the phone ([#15](https://github.com/Akin01/wasche/issues/15)), campaign duplication and **Send to new** ([#18](https://github.com/Akin01/wasche/issues/18)), and sender-name template variables ([#21](https://github.com/Akin01/wasche/issues/21)). MCP grows from 48 to 58 tools.

### Added
- **Chats** ([#10](https://github.com/Akin01/wasche/issues/10), [#14](https://github.com/Akin01/wasche/issues/14)): a dashboard page with the WhatsApp chats of each linked number, split into **Groups** and **Personal** tabs. Each tab keeps its list filter and scroll position, and the URL (`/chats?kind=…&account=…&jid=…`) restores the open chat.
  - Up to three chats open side by side. Ctrl/Cmd+click a chat, use its split button, or drag it onto the edge of an open chat to open it in a new pane. Drag a pane by its header (or press Alt+Shift+Left or Right) to change the order. Open panes come back after a reload.
  - Pin chats to a **Pinned** list at the top of the side panel to switch between them in one click.
  - Group chats show their metadata, members with admin roles, and history; communities nest their sub-groups.
  - Personal chats show the person's history; an **Info** drawer in the chat header shows their contact groups and a link to them on the Contacts page (for groups: members and metadata). A person who writes from a hidden ID (LID) and from their phone number is one chat.
  - Messages are stored locally from live traffic and from WhatsApp history sync, and older ones can be requested from the phone per chat. Messages sent from the dashboard, the MCP send tools and campaigns appear in the recipient's chat. Status updates, broadcast lists and channels are not stored.
  - Long histories stay fast: a chat loads more as you scroll either way and keeps at most 400 messages on screen, with **Jump to latest** when you are reading older ones. Click a quote to jump to the quoted message, or a date divider to jump to a day.
  - Search the text of every stored message from the chat list filter; matches show under **Messages** and open the chat at that message. **Search in chat** (Ctrl/Cmd+F in a pane) finds messages in that chat, newest first, and steps through them with Enter / Shift+Enter.
  - The chat list draws only the rows in view, so thousands of chats switch and scroll without delay. Narrow panes move Pin and Refresh into a **More** menu.
  - Read state: your messages show ticks (sent, delivered, read in blue, played), and in groups the ticks open **Message info** with who read or received each message. Chats show an unread count, synced with your phone, with an **Unread only** filter and an "N unread messages" divider. Opening a chat never sends read receipts: **Mark as read** in the chat header or divider does (senders see blue ticks), and **Mark as unread** flags the chat on all your devices. Chats from before this release start as read.
  - The composer sends text, photos, videos and documents. Files can be dropped onto the chat or pasted, photos edited and videos trimmed before sending. Photos, videos and stickers open in a viewer.
  - Photos and videos sent in HD or original quality show once, with an **HD** badge, as on the phone. The viewer and its download get the best file WhatsApp still has: the original or HD file, else the standard one. A motion photo shows as its photo. Chats stored before this release lose their duplicate HD messages when the daemon starts.
  - Deleted and edited messages behave as on the phone. A message its sender or a group admin deletes for everyone shows "This message was deleted" ("You deleted this message" for yours), and its text, caption, media, preview and cached files are erased; search no longer finds it. An edited message shows its newest text with **Edited**. **Delete for everyone** works on your messages up to 2 days and 12 hours after sending and, in groups where you are an admin, on anyone's; **Delete for me** removes a message on all your devices; **Edit** changes your text or caption up to 15 minutes after sending. Messages deleted for you on your phone disappear here too. Deleted messages that older history syncs stored as notices become deleted messages when the daemon starts.
  - REST API under `/api/chats` (pages around a message or time with `around` / `around_ms`, tick updates with `changed_since`, which also returns deleted and edited messages and the `removed` row ids, `POST …/read` and `…/unread`, `GET …/messages/{id}/receipts`, `GET …/messages/{id}/media?quality=sd` for the standard file of an HD photo or video, `POST …/messages/{id}/delete` with `scope` `everyone` or `me`, `POST …/messages/{id}/edit` with `text`, and `GET /api/chats/search` with `sort=relevance|recent`). Messages carry `deleted` (`sender` or `admin`) and `edited_ms`, and group chats `is_admin`. MCP tools `whatsapp_list_chats`, `whatsapp_get_group_chat`, `whatsapp_get_chat_messages`, `whatsapp_sync_chat_history`, `whatsapp_search_messages`, `whatsapp_mark_chat_read`, `whatsapp_delete_message` and `whatsapp_edit_message`.
  - A newly linked number now asks the phone for up to a year of history, as WhatsApp's Windows app does, and shows as a Windows device in the phone's linked devices. WhatsApp only sends this history right after linking, so numbers linked before this release keep their group history and new personal messages; re-link one to load its personal chats.
- **Duplicate a campaign** ([#18](https://github.com/Akin01/wasche/issues/18)): copy a campaign into a new draft, with or without its target contacts. The copy keeps the template, sender accounts, delay range and attachments (copied to its own files, so changing one campaign's attachments never touches the other's); copied contacts keep their template variables and start queued. Dashboard **Duplicate** in the campaign header and on every row of the campaign list, `POST /api/campaigns/:id/duplicate`, and MCP `whatsapp_duplicate_campaign`.
- **New target contacts and Send to new** ([#18](https://github.com/Akin01/wasche/issues/18)): contacts added to a campaign that already has targets are marked **New** in Target Contacts, with a **New** filter, until a run sends to them. A completed, failed or aborted campaign with new targets offers **Send to new (N)** beside **Re-run all**: a new run that messages only them and leaves everyone else's result alone. Control action `send_new` (REST and `whatsapp_control_broadcast`); `status=new` lists them.
- **Full history sync from the phone** ([#15](https://github.com/Akin01/wasche/issues/15)): ask a linked number's phone for the history of every chat over the last 30 days, 90 days, a year, or since any past date you pick, from its card on the Devices page, without re-linking. The phone's answer shows in plain words, and the number of messages stored from the history it shares counts up as they arrive. Only the WhatsApp Business app shares full history this way: a regular phone answers that it does not, and the card says so (re-linking the number still loads its history). One request per number waits for an answer at a time. An empty chat now points to this instead of only waiting for a first message. `POST` / `GET /api/accounts/{id}/history/full-sync` and MCP `whatsapp_request_full_history_sync`.
- **History to load when linking**: choose how far back the phone is asked to send history when a number is linked: a year (the default, as WhatsApp's Windows app asks), 2 years, 5 years, or any number of days up to 10 years. Pick it when adding an account or on the QR screen before scanning; changing it on the QR screen shows a new code that carries it. The phone decides what it sends and may stop sooner. `PUT /api/accounts/{id}/link-history`, a `link_history_days` field on account add and pairing reset (REST and MCP), and `link_history_days` in the account list.
- **History sync progress**: while a phone sends history (right after linking, or after a full history sync request), its card on the Devices page shows a progress bar with the percent the phone reports, the new messages stored so far, and when the last part arrived. It says when the history is complete, or when nothing new has come for 3 minutes (finished, or the phone is offline). `GET /api/accounts/{id}/history/progress`, and `history_sync` in the account list (REST and MCP).
- **Sender name in campaign templates** ([#21](https://github.com/Akin01/wasche/issues/21)): `{sender_name}` and `{sender_first_name}` fill in the WhatsApp profile name of the account that sends each message, and `{device_name}` its device name in Wasche, so a campaign with several senders signs every message with the right name. A sender with no profile name leaves the profile-name variables empty, and the dashboard warns about it and points to `{device_name}`. **Sender** chips in the Template tab and a `{sender_name}` button in New campaign insert them; the previews show the first sender's names. `whatsapp_list_campaign_variables` lists them as built-ins.

### Changed
- **WhatsApp engine**: whatsapp-rust now comes from the original project, oxidezap/whatsapp-rust, instead of a fork. It is pinned to the commit that adds the full history sync request (oxidezap/whatsapp-rust#2192) until a release includes it. Existing sessions reconnect without re-pairing.
- **Add contacts** reports how many were added and how many were already in the campaign or invalid, instead of the number submitted.
- **Template editor**: variables are marked in the message as you type, known ones tinted and unknown ones underlined. Hovering an unknown variable, or moving the caret into it and pressing Tab, opens a card to replace it with a variable (close matches first), rename it, or remove it, everywhere it appears. The warning box under the message is gone. The variable buttons are grouped under Contact, Sender and Imported, show their value for the first recipient or sender, and count how often each is used.
- **Campaign preview**: photos in the Template tab's message preview open a full-size viewer with the file name, size, dimensions, HD mark and download; Previous / Next (or the arrow keys) step through the album, and Escape returns focus to the photo.
- **Dashboard dependencies**: Solid 2.0.4 (from 2.0.0-rc.21), Kobalte 2.0.0 and `@solidjs/vite-plugin` 3.0.1 (replacing `vite-plugin-solid`). Colors are theme tokens and hand-written CSS sits in a cascade layer; screens look the same.

### Fixed
- **Campaign preview**: the paperclip in the preview's mock chat bar opened a file picker. The chat bar and header icons are now only a picture of WhatsApp's.

## [0.4.0] - 2026-12-02

### Summary
Daemon release: one long-lived `wasche daemon` owns WhatsApp, the scheduler and the dashboard, and every MCP client process is a bridge to it, so agents no longer take the dashboard or running campaigns down when they stop their server ([#12](https://github.com/Akin01/wasche/pull/12)). Also restores the typing animation in campaign delivery logs.

### Added
- **Standalone daemon**: `wasche daemon` runs the WhatsApp connections, campaign scheduler and dashboard on their own, and `wasche stop` shuts it down cleanly (`POST /api/daemon/shutdown`). A daemon started by an MCP client logs to `wasche.log` in the data directory.

### Changed
- **MCP processes are always bridges**: `wasche` (the MCP server) forwards every tool call to the daemon and starts it in the background when none answers. The daemon outlives the MCP client that started it, so MCP clients stopping idle servers or ending a session no longer takes down the dashboard, the WhatsApp connection or scheduled campaigns, and every agent on the machine shares one daemon.

### Removed
- **Fallback dashboard ports 3031–3035**: a busy port 3030 now means a daemon is already running; starting a second one on another port ran a second WhatsApp engine on the same session.

### Fixed
- **Typing status in delivery logs**: recipients the sender is typing to show a **Typing** chip with bouncing dots again, in Run Logs and Target Contacts. 0.3.0 showed a static "Sending" chip, and its pulse class never reached the icon. The dots hold still with `prefers-reduced-motion`.

## [0.3.0] - 2026-12-01

### Summary
Contacts release: contact name editing ([#3](https://github.com/Akin01/wasche/issues/3)), contact groups ([#1](https://github.com/Akin01/wasche/issues/1)), CSV / Excel import ([#2](https://github.com/Akin01/wasche/issues/2)) and contact deletion, plus sender-account mutual exclusion across running campaigns ([#4](https://github.com/Akin01/wasche/issues/4)). MCP grows to 48 tools, and the dashboard gets a contacts workspace, masked phone numbers, a reworked campaign page and plainer copy.

### Added
- **Contact Name Editing & Derivation**:
  - `Archive::update_contact_name`: Updates contact `full_name`, auto-derives `first_name`, updates `updated_at`, and propagates updated names immediately to queued campaign recipients.
  - REST API `PUT /api/contacts/:jid` (and PATCH/POST) to set custom contact display names.
  - MCP Tool `whatsapp_update_contact`: Allows AI agents to set or edit contact display names using JID or phone number.
  - Dashboard Contacts View: Interactive inline name editing and edit pencil action in the contact table with instant reactive update.
- **Contact Groups & Segmentation** ([#1](https://github.com/Akin01/wasche/issues/1)):
  - SQLite tables `contact_groups` and `contact_group_members` with cascade deletes; group names are unique ignoring case. Every contact now carries a `groups` list.
  - REST API `GET`/`POST /api/contact-groups`, `GET`/`PUT`/`DELETE /api/contact-groups/:id`, `POST`/`DELETE /api/contact-groups/:id/members`, and a `group_id` filter on `GET /api/contacts`.
  - MCP Tools `whatsapp_list_contact_groups`, `whatsapp_create_contact_group`, `whatsapp_update_contact_group`, `whatsapp_delete_contact_group`, `whatsapp_add_contacts_to_group`, `whatsapp_remove_contacts_from_group`. `whatsapp_list_contacts` accepts `group_id`/`group_name`; `whatsapp_add_campaign_recipients` can queue every member of a group.
  - Dashboard Contacts View: a keyboard-navigable group tree (All contacts › groups) with in-place create, rename and delete; multi-select rows to add them to an existing or new group, or remove them from one; a colored badge for every group a contact belongs to (the group being viewed listed first) that jumps to that group. The campaign recipient picker uses the same tree as a filter.
  - The group panel beside the contact table is resizable (drag the divider, or focus it and use the arrow keys; double-click resets) and collapses to a slim rail from its header button or by dragging it past its minimum width. Collapsing and expanding slide the panel's width while the panel and rail cross-fade (off with reduced motion), and focus moves to the toggle that appears. Width and collapsed state are remembered.
  - Group colors: pick a preset, a custom color or the automatic one from a popover on each group (palette button or the C key). Stored as `contact_groups.color` (`#rrggbb`, empty for automatic), accepted as `color` by `POST`/`PUT /api/contact-groups` and by `whatsapp_create_contact_group` / `whatsapp_update_contact_group`, and returned on groups and on each contact's group tags. Deleting a group is confirmed in a popover as well.
  - Device tree: below the groups, a "Devices" tree (All devices › each linked WhatsApp account, with a status dot and its contact count from the new `GET /api/contacts/accounts`) filters the table by account, combined with the selected group. The active device shows as a removable chip in the table header; the account dropdown only appears while the side panel is collapsed.
  - Dashboard modals: action footers stay visible while long forms scroll, import forms are split into Source, Columns and Options steps with a live "ready" summary, and controls have accessible names and focus rings. Import dropdowns (columns, linked account, group) use the dashboard's styled select; the group choice is one dropdown with color swatches, member counts and a "New group…" entry.
  - Import default country code: a searchable country list (name, ISO code, or calling code such as `+44`) replaces the free-text field. It remembers the last choice and otherwise suggests the country of the first linked account's number.
- **Delete Contacts**:
  - `POST /api/contacts/delete` (or `DELETE /api/contacts`) with `contact_ids` (JIDs, contact IDs or phone numbers) and MCP Tool `whatsapp_delete_contacts`. Deleting removes the contact, its account links and its group memberships; recipients already queued in campaigns are kept. Unmatched references are reported as `unresolved`.
  - Dashboard Contacts View: a delete action on each row and a **Delete** button for selected rows, both behind a confirmation. Contacts from a linked phone's address book can return on the next sync.
- **CSV / Excel Import** ([#2](https://github.com/Akin01/wasche/issues/2)):
  - International phone normalizer `normalize_phone_number_with_default` (country codes `+1`–`+999`, optional default country code for local `0…` numbers).
  - `POST /api/contacts/import` and MCP Tool `whatsapp_import_contacts` (`.csv`, `.xlsx`, `.xls`, or inline list) with optional account link and assignment to an existing or new group.
  - Campaign recipient import from spreadsheets (dashboard **Import CSV / Excel** and MCP Tool `whatsapp_import_campaign_recipients`). Extra columns are stored as template variables under their snake_case header (`Invoice No` → `{invoice_no}`). `GET /api/campaigns/:id/custom-fields` feeds clickable variable pills in the Template tab.
  - Campaign recipients (added manually, by group, or by import) are saved to `contacts` and `account_contacts` for the campaign's sender accounts, without overwriting existing names.
  - Dummy dataset in `tests/fixtures/` (`contacts.csv`, `contacts.xlsx`, `campaign-recipients.csv`, all with numbers from ranges reserved for fiction), covered by `tests/fixtures_test.rs`. `node scripts/seed-demo.js <base_url>` loads it into a running daemon as grouped contacts plus one draft campaign.
- **MCP coverage for the new dashboard data**:
  - `whatsapp_list_contact_accounts`: contact counts per linked account, the same data as `GET /api/contacts/accounts` behind the device tree.
  - `whatsapp_list_campaign_variables`: the template variables a campaign can use, the built-in `{name}`, `{first_name}`, `{phone}`, `{jid}` plus its recipients' imported columns (`GET /api/campaigns/:id/custom-fields`).

### Changed
- `whatsapp_add_campaign_recipients` and `POST /api/campaigns/:id/recipients` skip and report invalid phone numbers instead of rejecting the whole batch. The response reports `added`, `seeded`, and `invalid`.
- `whatsapp_list_contacts` takes `offset` for paging and returns `{ contacts, total, account_id }` in both direct and bridge mode; direct mode returned a bare array before, so the two modes answered differently.
- Docs: the MCP tool catalog moved from the READMEs and the architecture spec into one [MCP Tools Reference](docs/mcp-tools.md). Its parameter names now match the code (`whatsapp_rename_account` takes `old_account_id` / `new_account_id`, `whatsapp_rename_campaign` takes `new_name`, `whatsapp_get_contact_avatar` takes only `jid`, `whatsapp_list_campaign_runs` takes only `campaign_id`). The README keeps the overview, key capabilities, quick start and build from source; the architecture diagram and anti-abuse table live in the [architecture spec](docs/whatsapp-mcp-scheduler-architecture.md) (its diagram now shows the embedded web server the bridge talks to), and the demo data fixtures moved to [Development](docs/development.md).
- Phone numbers now need 8–15 digits (was 7–15) and are rejected if they contain letters.
- Dashboard: phone numbers and JIDs are masked with an animated ASCII dot field (`+··•●•··•●••`, in the style of ascii.rest) in contact tables, campaign recipients, account cards, the header and account pickers. Click a masked number (or press Enter on it) to reveal it, with a short left-to-right decode, and click again to hide it; revealing a number shows it everywhere until the page reloads. The animation stops with `prefers-reduced-motion`. Import previews still show the file as it is.
- Template variables are written with single braces everywhere: `{name}`, `{first_name}`, `{phone}` and imported columns such as `{invoice_no}`. The dashboard's tag buttons, imported-column pills, recipient table headers, MCP tool descriptions and the import summary all use this form. Templates with `{{name}}` still render the same, so existing campaigns keep working.
- Dashboard campaign recipients table: each imported column (template variable) gets its own column, labeled with its `{key}`; search also matches those values.
- Dashboard Photo Studio: one toolbar with Draw, Crop, Text and Filters as a segmented control that shows the active tool, icon-only Undo and Reset that are disabled until there is something to undo, and an HD toggle. Each tool's options sit in one bar below with visible selected states (round color swatches, brush sizes with a dot preview, aspect ratios, presets). Text gets its own color picker, the footer shows the image size in pixels, and Ctrl/Cmd+Z undoes.
- Photo Studio text is a set of editable layers: add several, then select one to drag it (or nudge it with the arrow keys), re-type it, change its color or delete it (its × button, the Delete button or the Delete key). Layers stay editable until the photo is saved, follow the photo through crop and rotate, and are drawn into the saved image only.
- Photo Studio crop: with 1:1, 4:5 or 16:9 chosen, dragging a corner resizes the crop box and keeps the ratio (the opposite corner stays put and the box stays inside the photo); Free still resizes each side independently. Choosing a ratio now snaps to it exactly.
- Dashboard Video Trimmer: player controls sit under the video instead of over it; the audio button says whether the cut keeps audio; the 15s, 30s and 60s presets always show (disabled, with the video's length on hover, when the video is not longer) and mark the active one; the trim handles stay inside the filmstrip, can be focused and nudged with the arrow keys (Shift for 1 s), and the selection shows start, end and length to a tenth of a second. The save button names the resulting length.
- Dashboard campaign attachments: compact rows with the file type and size, a Media / Document choice per photo or video, short Edit and Trim buttons, and Remove all behind a confirmation.
- Dashboard segmented controls and tab bars (campaign sections, Editor / Preview in the campaign and message modals, Photo Studio tools and options, trimmer presets, attachment Media / Document) share one component: the selection slides between options, arrow keys move between tabs, and the track and pill use matching corner radii.
- The campaign chat preview marks photos and videos that go out in HD (above WhatsApp's standard 1600 px photos or 480p video) with an HD badge showing the resolution on hover.
- HD follows the file: standard quality now means WhatsApp's own limits (photos up to 1600 px instead of 800 px; trimmed videos scaled to 480p, where before only the bitrate dropped). The Photo Studio and Video Trimmer read the HD state from the file when opened, so media saved without HD reopens without it, and the HD toggle is disabled for media that is already standard size. The Photo Studio footer says whether the photo is HD.
- Group custom colors use a color picker drawn by the dashboard instead of the browser's: a saturation and brightness field, a hue strip (both work with the arrow keys), the value as HEX, RGB or HSL, and Apply / Cancel.
- Campaign recipient picker: **Select all** selects every contact matching the search, account and group (for example all 4,088), not only the rows loaded so far; contacts already in the campaign are skipped, and the button turns into Deselect all. The list renders only the rows in view, so scrolling stays smooth however many pages are loaded, and rows are native checkboxes (Tab and Space work). Masked phone numbers only animate while on screen. The list keeps a fixed height, so the modal does not shrink when a group has few contacts.
- Import Recipients: under the drop area, "Which columns does the file need?" expands an example file (phone required, name optional, every other column a `{variable}`); it starts collapsed. A Sample CSV download sits beside it. The drop area has a Browse files button, the submit button in both import modals is a plain "Import" with an icon (the footer states how many rows are ready), and the country hint no longer says "Last used" for No default code.
- Delay between messages: the campaign card edits it in a popover (Fast 10–20 s, Balanced 20–45 s and Careful 45–90 s presets with icons, plus shortest / longest fields with inline validation) instead of swapping the card for inputs. Create Campaign uses the same fields, names its sections plainly (Campaign name, Senders, Message, Delay between messages), replaces the multi-sender callout with one line estimating messages per hour from the senders and the delay, and keeps Create campaign disabled with the reason shown until the form is complete.
- Dashboard copy is plainer and consistent:
  - Buttons, headings, modal titles, table headers and tooltips use sentence case ("New campaign", "Run history", "Trim video", "Edit photo").
  - Labels are no longer uppercase, and nothing claims to be "anti-ban" or "human-like": the card says "Delay between messages".
  - Toasts drop exclamation marks and "successfully", use real plurals, and report failures as "Could not …: reason".
  - The browser tab names the current page ("Campaigns · Wasche", or the campaign's name).
- The Campaigns page replaces its four large summary cards with one compact strip (campaigns, running, completed, messages sent; running turns green while any campaign runs, two by two on phones). Progress bars use a flat fill, counts and times use the body font with tabular figures, no text is smaller than 11 px, and steady states such as a connected account no longer pulse.
- Campaigns table: the delivery bar and the sent / total count are one "Delivered" column (count, percentage, and messages sent in all runs), so the table fits without scrolling sideways; empty bars for drafts are visible. The search box shows "N of M" while filtering and its clear button is a plain ×. Until campaigns first load, the strip and the table say they are loading instead of showing zeros and "No campaigns yet".
- New campaign keeps its footer (status, Cancel, Create campaign) in view while the form scrolls, and Delay between messages is a plain section like the others. The message composer's attach, emoji and formatting buttons share one style: muted until hovered, green while files are attached or their popover is open; formatting shows a bold icon instead of a question mark.

### Fixed
- A sender account could run in two campaigns at once, so one phone typed and sent for both and burst past the pacing ([#4](https://github.com/Akin01/wasche/issues/4)). Starting, resuming, re-running or retrying a campaign whose sender is busy in another running campaign is now refused with `409 Conflict` naming the blocking campaign (`whatsapp_control_broadcast` returns the same error), adding a busy sender to a running campaign is refused, due scheduled campaigns that overlap wait in `scheduled`, and the dashboard marks busy senders ("Busy in #2").
- MCP bridge mode lost per-recipient `custom_fields` when adding campaign recipients, because the REST endpoint only read `custom_fields_json`.
- Address-book syncs linked every contact to a phantom `default` account as well as the real one: each WhatsApp engine synced on connect and on Sync without knowing its account. Engines now sync under their own account id (kept across renames), and on startup links to accounts that are not managed are removed, so the device tree lists only real accounts. Contacts, groups and campaigns are untouched.
- Photo Studio Undo restored the snapshot before the previous change, so one Undo removed the last two strokes, and the brush started at a size none of the size buttons showed as selected.
- Turning HD off in the Photo Studio and saving kept the full-size photo: the reset after the toggle read the previous HD value. The chat preview's HD badge also missed images that loaded from cache before the badge started listening.
- Run Logs showed an invented duration (about 20 s per recipient) for some runs that took over an hour; it now shows the real duration, or "Not recorded" when the run has none.
- Animations and transitions now stop for users who prefer reduced motion, not only the masked phone numbers.
- Direct messages: a successful send closed the modal without any confirmation; it now shows "Message sent to <masked number> from <account>". Failures name the recipient and the reason, also when the error body is not JSON, and `POST /api/messages/send` now escapes error text in its JSON instead of producing invalid JSON for errors containing quotes.

---


## [0.2.0] - 2026-11-06

### Summary
Major feature, performance, and architecture release: expands MCP tooling to 34 native tools, introduces multi-sender account pooling and load balancing, migrates the embedded dashboard to a native SolidJS v2 + Vite 8 SPA with Tailwind CSS v4, decomposes monolithic views into modular components, and delivers full real-time delivery tracking across running queues.

---

### Added

#### Model Context Protocol (MCP) Expansion (34 Tools)
- Expanded native MCP catalog from 20 to **34 comprehensive tools**:
  - `whatsapp_rename_campaign`: Programmatically rename broadcast campaigns.
  - `whatsapp_update_campaign_delay_range`: Update anti-ban jitter delays (`min_delay_secs`, `max_delay_secs`) in real-time.
  - `whatsapp_add_campaign_sender`: Add a WhatsApp account to an active/staged campaign for sender pooling.
  - `whatsapp_remove_campaign_sender`: Safely remove a sender account from a campaign pool (maintaining at least 1 sender invariant).
  - `whatsapp_attach_campaign_media`: Programmatically attach inline media or raw documents to campaigns.
  - `whatsapp_remove_campaign_attachments`: Clear campaign attachment queues.
  - `whatsapp_set_campaign_attachment_mode`: Switch between `media` (inline compressed, max 16 MB) and `document` (raw uncompressed file up to 100 MB).
  - `whatsapp_delete_campaign_recipients`: Batch remove recipients from campaign queues.
  - `whatsapp_get_campaign_logs`: Search and filter delivery logs across all execution runs.
  - `whatsapp_get_run_logs`: Fetch paginated run logs with search by name/number and status filtering.
  - `whatsapp_reset_account_pairing`: Reset local session and Noise keys for an account, preparing for re-pairing.

#### Multi-Sender Account Pooling & Parallel Worker Dispatch
- **Load-Balanced Campaign Execution**: Campaigns support pooling multiple WhatsApp accounts (`account_id: "Grlossy, sales"` or `"all"`) dispatched concurrently.
- **Strict Per-SIM Typing Mutual Exclusion**: Prevents concurrent typing collisions on the same physical line; separate Tokio worker tasks service different accounts in parallel.
- **Dynamic Worker Cooldown & Circuit Breakers**: Independent per-account backoff and 3-strike circuit breaker quarantine logic.

#### Native SolidJS v2 + Vite 8 SPA Dashboard Architecture
- Replaced hybrid Astro multi-page setup with a lightning-fast client-side SPA built on **SolidJS v2** (`2.0.0-rc.21`) and **Vite 8**.
- **Component Decomposition**:
  - Modularized monolithic `Modals.tsx` (5,157 lines) into individual dedicated dialogs under `dashboard/src/components/modals/`.
  - Modularized `CampaignDetailView.tsx` (2,074 lines) into standalone tab views under `dashboard/src/components/campaign-detail/` (`CampaignMacroCards`, `CampaignContactsTab`, `CampaignTemplateTab`, `CampaignRunLogsTab`).
- **Native Solid 2 SVG Icons**: Custom `icons.tsx` providing zero-overhead, statically compiled SVG primitives for the 57 icons used across Wasche, eliminating `@solidjs/web` 1.x import incompatibilities.
- **High-Performance Linting & Formatting**: Added `oxlint` and `oxfmt` configuration, achieving 15ms lint and format passes.

#### Tailwind CSS v4 & High-FPS GPU Transitions
- Full modernization to Tailwind CSS v4 `@theme` tokens, removing deprecated `bg-gradient-to-*` in favor of `bg-linear-to-*`.
- Native `@theme` keyframes (`modal-scale`, `popover-scale`, `fade-enter`) with hardware-accelerated GPU layer promotion (`will-change: transform, opacity; transform: translateZ(0)`).
- Layered shadow tokens (`--shadow-modal`, `--shadow-dropdown`, `--shadow-popover`) with negative spreads for crisp rendering and reduced GPU raster overhead.

---

### Fixed

- **Real-Time Running Campaign Queue Visibility**: Fixed `CampaignRunLogsTab` condition where running campaigns only displayed previously sent messages. The table now displays all recipients in real-time, reflecting live transitions (`queued` $\to$ `typing` $\to$ `sent` / `failed`).
- **Send Now Button Hover State**: Fixed icon disappearance on hover by removing hardcoded `text-[#00a884]` and establishing global CSS rules ensuring action button SVG strokes switch to white (`#fff`) on hover.
- **Confirm Modal Sizing**: Increased `confirm` dialog max width to `max-w-md` (448px), eliminating cramped text wrapping and close button collisions.
- **Clear Selection Button Padding**: Added explicit padding (`px-2.5`, `h-6`) and rounded borders to the "Clear selection" pill in `AddContactsModal`.
- **Recipient Query Pagination**: Increased backend `list_recipients_for_campaign` limit in `get_campaign_status` from 20 to 1,000, ensuring complete recipient lists are available to dashboard clients.
- **Adaptive Dashboard Polling**: Accelerated polling to 1.2s when an active campaign is running, reverting to 4s when idle.
- **VS Code Language Server Cleanliness**: Added canonical `.vscode/settings.json` configuring `css.lint.unknownAtRules: "ignore"`, updated `launch.json` to Vite, and eliminated all warnings across CSS, JSON, HTML, Markdown, and TypeScript language servers.

---

### Performance

- **Modal Opening Latency**: Reduced `create_campaign` max frame time from 99.9ms down to 17.3ms (-83%), and `cut_video` from 66.6ms down to 17.3ms (-74%).
- **Backdrop Blur Elimination**: Removed `backdrop-blur-xs` on full-screen modal overlays, preventing full-viewport Gaussian blur passes on every animation frame.
- **State Hydration**: Batching and deferring mount-time canvas/video initialization by one frame to guarantee fluid 60+ FPS modal openings.

---

## [0.1.0] - 2026-11-03

### Summary
Initial production release of **Wasche**: a native Rust Model Context Protocol (MCP) server, persistent background scheduler sidecar, and concurrent multi-account manager for WhatsApp.

---

### Added

#### Model Context Protocol (MCP) Server
- Implemented official Model Context Protocol server using `rmcp` with declarative `#[tool_router]` and `#[tool]` handlers.
- Exposed 20 comprehensive tools for AI assistants (Claude, Cursor, Codex, Gemini):
  - **Account Management**: `whatsapp_list_accounts`, `whatsapp_add_account`, `whatsapp_remove_account`, `whatsapp_rename_account`, `whatsapp_set_active_account`, `whatsapp_get_status`.
  - **Device Pairing**: `whatsapp_get_qr_code` (raw code, terminal ASCII, deep link, local SVG preview), `whatsapp_pair_with_phone` (8-character link code).
  - **Direct Messaging**: `whatsapp_send_direct`, `whatsapp_send_media` (inline photos/videos), `whatsapp_send_document` (uncompressed raw files up to 100 MB+).
  - **Contact Synchronization**: `whatsapp_list_contacts`, `whatsapp_sync_contacts` (Peer AppState `CriticalUnblockLow` protocol).
  - **Campaign Scheduling**: `whatsapp_schedule_broadcast`, `whatsapp_get_broadcast_status`, `whatsapp_control_broadcast`, `whatsapp_list_broadcasts`, `whatsapp_delete_broadcast`, `whatsapp_update_campaign_template`.
  - **Utilities**: `whatsapp_open_dashboard` to launch the live web interface directly from agent conversation.

#### Multi-Account Architecture
- Concurrent multi-phone management within a single daemon process.
- Isolated filesystem workspaces per account under `data/accounts/{account_id}/session.db`.
- Dynamic on-the-fly registration, linking, and runtime switching without server restarts.
- Coordinated account removal pipeline with engine shutdown, metadata purge, and disk workspace cleanup.

#### Background Scheduler Sidecar
- Continuous background Tokio task monitoring scheduled campaigns and executing delivery queues.
- Single-daemon leader election: the primary process binds port `3030` and runs the scheduler; secondary instances (e.g. MCP stdio bridges) operate strictly as tool bridges.
- Atomic queue checkout (`claim_next_recipient`) protected by SQLite mutex transactions (`conn.lock()`), guaranteeing zero race conditions between concurrent worker threads.
- Multi-run isolation (`broadcast_campaign_runs` and `broadcast_delivery_logs`), disambiguating execution runs and preventing status bleed.
- Targeted recovery actions:
  - `retry_failed`: Resets only failed recipients to `queued` with backoff reset and spawns a dedicated run audit (`Run #N+1`).
  - `resend_aborted`: Resets only canceled recipients from aborted campaigns.

#### Anti-Abuse & Human Emulation Pacing
- Dynamic typing presence emulation calculated proportionally to message length: `t_typing = clamp(len(message) * U(30..50ms), 1.5s, 8.0s)`.
- Inter-recipient delay jittering uniformly sampled between `min_delay_secs` and `max_delay_secs` (default 25–90s).
- Template variable interpolation supporting `{{name}}`, `{{phone}}`, and custom JSON payload attributes.
- 3-strike circuit breaker: quarantines an account for 10 minutes upon 3 consecutive protocol failures to protect SIM reputation.
- Multi-tier anti-duplicate assignment system:
  - Database: Conditional `INSERT INTO broadcast_recipients ... WHERE NOT EXISTS`.
  - REST API: In-memory `HashSet` deduplicating batch request payloads.
  - UI Modal: Selection guard dimming already-added contacts with an `Added` badge.

#### Embedded Web Dashboard (Astro + SolidJS SPA)
- Built on Astro 7 and SolidJS, compiled to static assets and embedded directly into the Rust binary via `rust-embed`.
- Hosted on `http://127.0.0.1:3030` with immediate local browser access.
- Frame-0 SWR local storage hydration (`localStorage.getItem('wasche_cached_accounts')`) eliminating loading flicker.
- Welcoming root landing page (`/`) featuring official brand emblem and automated redirect countdown.
- Real-time campaign tracking: animated typing indicators, breadcrumb navigation, and dual-mode empty states.
- Dedicated tab sliding indicator with hardware-accelerated CSS transforms.
- Live contact avatar streaming proxy (`GET /api/contacts/{jid}/avatar-image`) caching profile photos.
- **WhatsApp Photo Studio**: In-browser canvas editor with cropping, rotating, doodling with 7-color palette, and text caption stamping.
- **Video Trimmer Studio**: Filmstrip scrubber with millisecond precision, keyframe capture, audio mute toggle, and automated 16 MB WhatsApp compliance enforcement.
- Outgoing message preview bubble emulating WhatsApp dark green speech bubble (`#005c4b`) with line break formatting and interactive playable media.

#### npm Distribution & CI/CD
- Cross-platform npm executable wrapper (`npm/bin/run.js`) enabling instant `npx wasche` execution.
- Multi-platform GitHub Actions release workflow cross-compiling for Windows x64, Linux x64, and macOS (arm64 & x64).
- Automatic publishing to the npm registry and creation of GitHub Releases with checksum archives.

---

### Fixed

- **Infinite Staged Run Incrementing**: Fixed issue where starting a newly staged draft campaign queried only `status = 'running'`, causing `COALESCE(MAX(run_number), 0) + 1` to spawn `Run #2` instead of executing `Run #1`.
- **Recipient JID Population**: Fixed missing JID in recipient payloads by implementing fallback resolution from `phone_number` and automatic `@s.whatsapp.net` normalization.
- **Circuit Breaker Deadlock**: Fixed issue where the 10-minute quarantine sleep re-evaluated historical error counts in SQLite, preventing operator resumption actions (`resume`, `start`, `retry_failed`) from resetting the breaker.
- **Multi-Attachment Stanza Deduplication**: Fixed dropped photos when broadcasting bundles containing both photo and video by generating fresh, cryptographically unique stanza IDs for every attachment rather than reusing the first recipient stanza ID.
- **Attachment Inter-Message Delay**: Introduced a 1,500ms pacing delay between multi-media stanzas to prevent WhatsApp server packet collisions.
- **Top Action Bar Style Normalization**: Unified button styling across `Back`, `Start/Pause`, `Abort`, `Retry Failed`, and `Delete` with consistent 32px heights and active scale animations.
- **Account Deletion JSON Parse**: Fixed `ReferenceError: data is not defined` in `store.ts` when removing accounts.
- **Default Account Resurrection**: Removed auto-insertion of `"default"` account in `AccountManager::init()`, enabling users to maintain a clean zero-account state.
- **QR Code Modal Polling**: Restored omitted `else if (m.type === 'qr')` branch in `Modals.tsx`, enabling automatic 30s SVG QR code polling on modal open.
- **Blurry Status Glows**: Removed muddy box-shadow glow halos from `.status-dot.online` and sidebar indicators, rendering clean circular emerald dots.

---

### Security & Durability

- **Local-First Session Storage**: WhatsApp Signal/Noise prekeys and session credentials remain strictly on local disk (`data/accounts/{id}/`), never transmitted to external services.
- **Pre-Flight Handshake Barrier**: Implemented `engine.wait_until_connected(10)` to eliminate false-positive `Connected` states before TLS/Noise handshakes finish.
- **Automated SQLite WAL Checkpoints**: Enforces passive WAL checkpointing on worker shutdown and periodic intervals, preventing unbounded database growth.
- **Single-Flight Transmission Mutex**: Prevents socket collisions and concurrent message transmission from the same SIM card.
- **Apache-2.0 Licensing**: Standardized under the Apache License, Version 2.0 with explicit patent and trademark protections.
