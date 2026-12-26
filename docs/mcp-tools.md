# MCP Tools Specification (Redesigned)

This document maps Wasche's current **58 [Model Context Protocol](https://modelcontextprotocol.io) tools** (defined in [`src/mcp.rs`](../src/mcp.rs)) to a streamlined **19-tool** design (17 replacing all 58 existing tools — **71% fewer** — plus 2 new parity tools: `manage_profile` and `manage_group_member`) inspired by small-model and token-efficiency best practices:

- **71% fewer existing tools** (58 → 17, plus 2 new parity tools = **19 total**) by grouping related CRUD/lifecycle operations under a single flat `action` or `view` field.
- **Flat JSON schemas** with no `oneOf`, no `default`, and `additionalProperties: false`.
- **Compact raw-text outputs** instead of verbose JSON blobs (summary banner, labeled values, quoted message bodies, one compact line per item).
- **Consistent 3-part recovery errors** (`What failed` / `Context` / `How to fix`) so agents can self-correct without guessing.
- **Modular `src/tools/` layout** separating schemas, execution, formatting, errors, and tests per tool.

> **Status:** Target specification for refactoring `src/mcp.rs` into `src/tools/`. Every existing Wasche capability is preserved in the [58 → 19 Mapping Table](#8-complete-mapping-58--19-tools). Remaining deferred items are listed under [Future Parity (Not Yet in Wasche)](#9-future-parity-not-yet-in-wasche).

---

## 1. Shared Tool Contracts

### 1.1 Registration and Input

- **Tool names:** Use short singular nouns without redundant `whatsapp_` prefixes when namespaced by the MCP host (e.g., `list_chat`, `list_contact`, `search_message`). Hosts namespace the model-facing name (for example `mcp__wasche__search_message`).
- **Flat schemas:** Use one JSON object per call. Fields omitted from `required` are optional. Every schema sets `"additionalProperties": false`. Keep defaults in descriptions and apply them in Rust. Validate action-dependent fields in Rust without schema `oneOf` or `default` keywords.
- **Account scope:** Resolve an explicit `account_id` first. If omitted, Wasche falls back to its `active_account` (default `"default"`, switched with `manage_account` → `set_active`). Read-across-all tools (`status`, `list_chat`, `list_contact`, `search_message`) list across all accounts when `account_id` is omitted.
- **Unified target IDs:** All chat/message tools use one `chat_id` parameter instead of Wasche's older mix (`recipient`, `chat`, `jid`, `group_jid`), since they accept the exact same chat JID or phone number. Contact-only tools (`manage_contact`) keep `contact` so contacts and `@g.us` group chats stay distinct. Executors must still preserve `normalize_phone_number` for new-number sends and `resolve_chat_jid` (`@lid` → `@s.whatsapp.net`) for existing chats.
- **IDs and pagination:** Verify that a message belongs to the target chat and account. Use Wasche's existing paging parameters so the archive and REST API stay unchanged: `offset` (default `0`) for `list_contact`, `search_message`, and `list_campaign` (`recipients`); `before_ms` (unix ms) for `get_message`. Existing limits apply: `get_message` `1–200` (default `50`), `search_message` `1–100` (default `30`), `sync_history` `count` `1–200` (default `50`), `list_contact` / `list_campaign` (`recipients`) default `50`, and `list_campaign` (`logs`) default `100`. `list_chat` and `get_chat` return all rows with no pagination today.
- **Read-state safety:** Reading chats, messages, or search results never marks chats read and never sends read receipts (blue ticks). Only `update_chat_setting` with `action: "mark_read"` sends read receipts.
- **Phone numbers & JIDs:** Accept international phone numbers (`+62 812-3456-7890`, `628123456789`) or exact WhatsApp JIDs (`…@s.whatsapp.net`, `…@g.us`, `…@lid`). A person messaging via LID is shown under their phone number once WhatsApp shares it.
- **Upload paths:** Interpret file paths on the Wasche host. Before reading a file, resolve symlinks/junctions, require a regular file, and reject device paths, special files, and paths outside configured allowed roots (when configured).

### 1.2 Raw-Text Result Contract

Return one MCP text content block per call:

- Start with a banner: `=== Wasche <Title> ===` (include counts in parentheses for lists, e.g., `=== Chats (4) ===`).
- Use labeled `Key: value` lines, with one compact pipe-separated line per list row where possible.
- Render WhatsApp message bodies as quoted conversation lines (`> ...`).
- Explicitly report empty lists (e.g., `No chats matched.`) rather than returning an empty string or `[]`.
- Include a paging hint (`Next offset: <n>` or `Next before_ms: <unix_ms>`) **only** when another page exists (`has_more` / `has_more_before`).
- Separate **connection state** (`connected`, `connecting`, `disconnected`) from **history sync state** (`idle`, `receiving`, `done`, `quiet`).
- Separate **provider acceptance** (`send_message`) from later delivery/read receipts (`sent`, `delivered`, `read`, `played`).
- Reference media files by local path and metadata — never inline base64 blobs in text output.

### 1.3 Validation and Recovery Errors

Set MCP `isError: true` for failed calls and return the three-part recovery format. Name the invalid field or failed operation, include a minimal copyable input when helpful, and omit raw parser traces or provider debug dumps:

```text
=== ERROR: Invalid Arguments (update_message) ===
What failed: The edit action requires text.
Context: Chat ID 628123456789@s.whatsapp.net, message ID 3EB0ABC.
How to fix: Call update_message with {"chat_id":"628123456789@s.whatsapp.net","message_id":"3EB0ABC","action":"edit","text":"I'll arrive at 6:30."}.
```

- **Outcome Unknown:** When an outbound send times out or loses confirmation after it may have reached WhatsApp, return `=== ERROR: Outcome Unknown ===` and instruct the caller to inspect `get_message` before retrying.
- **Partial batch results:** For multi-item operations (contacts, groups, recipients), list which items changed and which failed or were skipped with reasons.

---

## 2. Planned `src/tools/` Folder Structure

Refactor the monolithic `src/mcp.rs` (~3,600 lines) into a focused `src/tools/` directory, keeping `src/mcp.rs` as a thin `rmcp` router that delegates to `tools::*` (while preserving Wasche's daemon-bridge REST forwarding):

```text
src/
├── mcp.rs                        # Thin rmcp server & tool router registration
└── tools/
    ├── mod.rs                    # Tool registry, shared context (AccountManager / bridge client), account resolution, ToolOutput
    ├── shared.rs                 # Shared pagination validation, upload-path checks, formatting & 3-part error helpers
    ├── status/
    │   ├── mod.rs
    │   ├── args.rs               # Flat JSON schema struct + Rust validation
    │   ├── executor.rs           # Account/bridge execution logic
    │   ├── output.rs             # Raw-text formatter
    │   ├── error.rs              # Domain -> 3-part recovery error mapping
    │   └── tests.rs              # Unit tests (args, output, errors)
    ├── manage_account/           # (same 6-file layout)
    ├── manage_profile/           # (new parity tool)
    ├── open_dashboard/
    ├── list_chat/
    ├── get_chat/
    ├── list_contact/
    ├── manage_contact/
    ├── get_message/
    ├── search_message/
    ├── sync_history/
    ├── send_message/
    ├── update_chat_setting/
    ├── update_message/
    ├── delete_message/
    ├── manage_group_member/      # (new parity tool)
    ├── list_campaign/
    ├── manage_campaign/
    └── manage_campaign_audience/
```

**Why this layout:**
- Each tool stays small, readable, and testable in isolation.
- Contributors can improve a tool's schema (`args.rs`), output (`output.rs`), or errors (`error.rs`) without touching a 3,600-line file.
- `tests.rs` inside each folder guarantees flat schema validation, action-field exclusivity, pagination checks, and raw-text output stability.

---

## 3. Account, Profile & Dashboard Tools (4 Tools)

### 3.1 `status`

> List registered WhatsApp accounts with their connection state, history sync progress, and contact counts.

```json
{
  "type": "object",
  "properties": {
    "account_id": {
      "type": "string",
      "description": "Optional exact account ID. Omit to list all registered accounts."
    }
  },
  "required": [],
  "additionalProperties": false
}
```

**Rules:** Reports connection state (`connected`, `connecting`, `disconnected`), phone/push name, `active` marker, `link_history_days`, `history_sync` (`receiving`, `done`, `quiet`, progress, parts, new messages), and archived contact count. If no account is registered, returns success with a setup hint (`manage_account` or `open_dashboard`).

```text
=== Wasche Status (1) ===
Account ID: main | Active: Yes | Connection: Connected | Phone: +628123456789 | Name: Maya
History sync: done (parts: 4, messages: 1240, window: 365 days)
Contacts archived: 182
```

### 3.2 `manage_account`

> Add, activate, rename, remove, or link a WhatsApp account (QR code, phone pairing code, or pairing reset). Choose one action per call.

```json
{
  "type": "object",
  "properties": {
    "action": {
      "type": "string",
      "description": "Account lifecycle or pairing action.",
      "enum": ["add", "set_active", "rename", "remove", "get_qr_code", "pair_code", "reset_pairing"]
    },
    "account_id": {
      "type": "string",
      "description": "Target account ID. Required for add, set_active, rename, remove, and reset_pairing; optional for get_qr_code and pair_code."
    },
    "new_account_id": {
      "type": "string",
      "description": "New account identifier. Required for rename."
    },
    "phone_number": {
      "type": "string",
      "description": "International phone number for 8-character pairing code. Required for pair_code."
    },
    "link_history_days": {
      "type": "integer",
      "description": "History days to request when linking (1–3650, default 365). Allowed for add and reset_pairing.",
      "minimum": 1,
      "maximum": 3650
    }
  },
  "required": ["action"],
  "additionalProperties": false
}
```

**Rules:** Validate action-specific field exclusivity in Rust (e.g., reject `phone_number` on `add`, reject `new_account_id` outside `rename`). For `get_qr_code`, return the raw QR string, deep link, and local HTML path cleanly as labeled text lines.

```text
=== Account Updated ===
Action: pair_code
Account ID: main
Pairing code: ABCD-EFGH
```

```text
=== Account QR Code ===
Account ID: main
QR HTML: C:\Users\example\.wasche\qr\main.html
Deep link: https://wa.me/settings/linked_devices
```

### 3.3 `open_dashboard`

> Open the Wasche live web dashboard in the default browser.

```json
{
  "type": "object",
  "properties": {},
  "required": [],
  "additionalProperties": false
}
```

```text
=== Wasche Dashboard ===
URL: http://127.0.0.1:3030
Status: Opened in default browser
```

### 3.4 `manage_profile`

> Inspect or update the linked account's own WhatsApp profile (display name, About text, or photo). Choose one action per call.

```json
{
  "type": "object",
  "properties": {
    "action": {
      "type": "string",
      "description": "One operation on the linked account's own profile.",
      "enum": ["get", "set_name", "set_about", "set_photo", "remove_photo"]
    },
    "text": {
      "type": "string",
      "description": "New display name or About text. Required for set_name and set_about."
    },
    "path": {
      "type": "string",
      "description": "Local image path on the Wasche host. Required for set_photo."
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["action"],
  "additionalProperties": false
}
```

**Rules:** _(New capability — not yet in `src/mcp.rs`.)_ Validate action-specific field exclusivity in Rust (`text` only for `set_name` / `set_about`; `path` only for `set_photo` with upload-path safety checks). Label unavailable values as `unknown` on `get`. If a provider response leaves an update uncertain, instruct the caller to verify with `action: "get"` before retrying.

```text
=== Profile ===
Account ID: main
Display name: Maya
About: Away until Monday
Photo: Set
```

```text
=== Profile Updated ===
Account ID: main
Action: set_about
About: Back on Monday
```

---

## 4. Chats & Contacts (4 Tools)

### 4.1 `list_chat`

> Find direct and group chats in the local archive. Use the returned chat ID for follow-up calls.

```json
{
  "type": "object",
  "properties": {
    "query": {
      "type": "string",
      "description": "Optional subject, name, phone number, or JID filter."
    },
    "kind": {
      "type": "string",
      "description": "Optional chat type filter.",
      "enum": ["direct", "group"]
    },
    "refresh": {
      "type": "boolean",
      "description": "Fetch the latest group list from WhatsApp first (connected accounts only). Defaults to false."
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to list chats across all accounts."
    }
  },
  "required": [],
  "additionalProperties": false
}
```

**Rules:** Lists chats newest first with stable ID tie-breaker. Shows `kind`, `chat_id`, title/name, unread count, marked-unread flag, stored message count, and (for groups) member count, role, and community link when known. Never alters read state. Returns all matching chats (no pagination in Wasche today).

```text
=== Chats (2) ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net | Maya | Direct | Unread: 2 | Msgs: 84
Chat ID: 120363000111222@g.us | Weekend Plans | Group | Role: admin | Members: 6 | Unread: 0 | Msgs: 312
```

### 4.2 `get_chat`

> Inspect a direct or group chat. For groups, set include_members to true to include members and roles.

```json
{
  "type": "object",
  "properties": {
    "chat_id": {
      "type": "string",
      "description": "Exact chat JID from list_chat or phone number."
    },
    "include_members": {
      "type": "boolean",
      "description": "Include group member list (groups only). Defaults to false."
    },
    "refresh": {
      "type": "boolean",
      "description": "Refresh group metadata from WhatsApp when online. Defaults to false."
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["chat_id"],
  "additionalProperties": false
}
```

**Rules:** Uses cached group metadata when offline or younger than 10 minutes (unless `refresh: true`). Reports group description, creator, announcement/locked/disappearing settings, community parent, `can_send`, and `is_admin`. Rejects `include_members: true` on a direct chat with `Invalid Arguments`.

```text
=== Group Chat ===
Account ID: main
Chat ID: 120363000111222@g.us
Title: Weekend Plans
Description: Trip coordination and schedules (updated 2026-12-10)
Creator: 628123456789@s.whatsapp.net
Your role: admin | Can send: Yes | Announcement only: No | Locked: No | Disappearing: Off
Source: local cache
Members (2):
Member ID: 628123456789@s.whatsapp.net | Maya | admin
Member ID: 628987654321@s.whatsapp.net | Alex | member
```

```text
=== Direct Chat ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net
Name: Maya
Phone: +628123456789
Unread: 2 | Stored messages: 84
```

### 4.3 `list_contact`

> Search and list contacts in the WhatsApp archive, or list custom contact segments (not WhatsApp @g.us group chats) with view: "groups".

```json
{
  "type": "object",
  "properties": {
    "view": {
      "type": "string",
      "description": "What to list: contacts (default) or custom contact groups/segments (not @g.us group chats).",
      "enum": ["contacts", "groups"]
    },
    "query": {
      "type": "string",
      "description": "Optional name, phone number, or exact JID filter (contacts view only)."
    },
    "group_id": {
      "type": "string",
      "description": "Optional contact segment ID from list_contact with view: groups (contacts view only)."
    },
    "group_name": {
      "type": "string",
      "description": "Optional contact segment name from list_contact with view: groups. Do not combine with group_id (contacts view only)."
    },
    "limit": {
      "type": "integer",
      "description": "Maximum contacts to return. Defaults to 50 (contacts view only).",
      "minimum": 1
    },
    "offset": {
      "type": "integer",
      "description": "Number of contacts to skip for paging. Defaults to 0 (contacts view only).",
      "minimum": 0
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to filter across all archived contacts (contacts view only)."
    }
  },
  "required": [],
  "additionalProperties": false
}
```

**Rules:** Defaults to `view: "contacts"` and shows contact ID/JID, name, phone, assigned contact segments, and total match count. When `view` is `"groups"`, lists custom contact segments with member counts and rejects contact-only filter parameters (`query`, `group_id`, `group_name`, `limit`, `offset`, `account_id`) with `Invalid Arguments`.

```text
=== Contacts (1 of 1) ===
Contact ID: 628123456789@s.whatsapp.net | Maya | +628123456789 | Groups: Friends
```

```text
=== Contact Groups (2) ===
Group ID: grp_01 | VIP Customers | Members: 42 | Color: #53bdeb
Group ID: grp_02 | Friends | Members: 15
```

### 4.4 `manage_contact`

> Sync address-book names, fetch a contact avatar, manage contacts (update, delete, import), or manage custom contact groups/segments (create, update, delete, add/remove members). Choose one action per call.

```json
{
  "type": "object",
  "properties": {
    "action": {
      "type": "string",
      "description": "One contact or contact-segment operation.",
      "enum": [
        "sync", "get_avatar", "update", "delete", "import",
        "create_group", "update_group", "delete_group", "add_to_group", "remove_from_group"
      ]
    },
    "contact": {
      "type": "string",
      "description": "Single JID or phone number. Required for get_avatar and update."
    },
    "name": {
      "type": "string",
      "description": "New display name. Required for update."
    },
    "contacts": {
      "type": "array",
      "items": { "type": "string" },
      "description": "JIDs, contact IDs, or phone numbers. Required for delete, add_to_group, and remove_from_group; optional inline list for import."
    },
    "file_path": {
      "type": "string",
      "description": "Local .csv/.xlsx/.xls path for import. Do not combine with contacts."
    },
    "phone_column": {
      "type": "string",
      "description": "Optional spreadsheet phone column header (import only)."
    },
    "name_column": {
      "type": "string",
      "description": "Optional spreadsheet name column header (import only)."
    },
    "default_country_code": {
      "type": "string",
      "description": "Optional default country code for local numbers (import only)."
    },
    "group_id": {
      "type": "string",
      "description": "Existing contact segment ID (optional for import; alternative to group_name for group actions)."
    },
    "group_name": {
      "type": "string",
      "description": "Contact segment name (required for create_group; optional for import; alternative to group_id for existing segments)."
    },
    "new_group_name": {
      "type": "string",
      "description": "New contact segment name (creates a segment for import; renames a segment for update_group)."
    },
    "description": {
      "type": "string",
      "description": "Segment description (create_group and update_group only)."
    },
    "color": {
      "type": "string",
      "description": "Optional hex badge color such as #53bdeb; pass empty string to reset (create_group and update_group only)."
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status (used for sync and optional import linking)."
    }
  },
  "required": ["action"],
  "additionalProperties": false
}
```

**Rules:** Validate action-specific field exclusivity in Rust. Custom contact segments are local address-book tags and are distinct from WhatsApp `@g.us` group chats.

```text
=== Contact Updated ===
Action: update
Contact ID: 628123456789@s.whatsapp.net
Name: Maya Patel
```

```text
=== Contacts Imported ===
Action: import
Imported: 120 | Skipped (invalid): 3
Group: VIP Customers (grp_01)
```

```text
=== Contact Group Updated ===
Action: add_to_group
Group: VIP Customers (grp_01)
Added: 2 | Failed: 0
```

---

## 5. History & Search Tools (3 Tools)

### 5.1 `get_message`

> Read a page of locally stored messages in one chat, or read the surrounding context for a message ID or timestamp.

```json
{
  "type": "object",
  "properties": {
    "chat_id": {
      "type": "string",
      "description": "Exact chat JID or phone number."
    },
    "limit": {
      "type": "integer",
      "description": "Page size (1–200). Defaults to 50.",
      "minimum": 1,
      "maximum": 200
    },
    "before_ms": {
      "type": "integer",
      "description": "Optional Unix timestamp in milliseconds; returns messages older than it. Do not combine with around_message_id or around_ms."
    },
    "around_message_id": {
      "type": "string",
      "description": "Optional anchor message ID (e.g., from search_message)."
    },
    "around_ms": {
      "type": "integer",
      "description": "Optional Unix timestamp in milliseconds to center context around."
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["chat_id"],
  "additionalProperties": false
}
```

**Rules:** Rejects mixing `before_ms` with `around_message_id` or `around_ms`. Preserves Wasche's timestamp-boundary grouping, receipt `status`/`receipts` counts, `hd` media flag, `deleted` (`sender`/`admin`), `edited_ms`, and `history_sync` summary. Never marks the chat read.

```text
=== Messages (2) ===
Chat ID: 628123456789@s.whatsapp.net | History sync: answered (received: 50, more_available)
2026-12-23 10:00 UTC | Maya | Message ID: 3EB0AAA
> Meet at 6:30?
2026-12-23 10:02 UTC | You (read) | Message ID: 3EB0AAB
> Sounds good, see you there.
Next before_ms: 1766484000000
```

### 5.2 `search_message`

> Search locally stored message text and file names across the account or within one chat.

```json
{
  "type": "object",
  "properties": {
    "query": {
      "type": "string",
      "description": "Nonempty plain-text search query (words must be at least 2 characters)."
    },
    "chat_id": {
      "type": "string",
      "description": "Optional exact chat JID or phone number to scope the search."
    },
    "kind": {
      "type": "string",
      "description": "Optional chat type filter.",
      "enum": ["direct", "group"]
    },
    "sort": {
      "type": "string",
      "description": "Sort order. Defaults to relevance.",
      "enum": ["relevance", "recent"]
    },
    "limit": {
      "type": "integer",
      "description": "Maximum hits to return (1–100). Defaults to 30.",
      "minimum": 1,
      "maximum": 100
    },
    "offset": {
      "type": "integer",
      "description": "Number of hits to skip for paging. Defaults to 0.",
      "minimum": 0
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to search across all accounts."
    }
  },
  "required": ["query"],
  "additionalProperties": false
}
```

**Rules:** Treats `query` strictly as plain text. Formats each hit with chat ID/title, message ID, sender, timestamp, and a short quoted excerpt with matched words highlighted in `**bold**`.

```text
=== Search Results (1) ===
Query: venue | Sort: relevance | Scope: Account main
Chat ID: 120363000111222@g.us (Weekend Plans) | Message ID: 3EB0CCC | Maya | 2026-12-22 14:10 UTC
> The **venue** opens at six.
```

### 5.3 `sync_history`

> Request older message history from the primary phone for one chat or for the whole account.

```json
{
  "type": "object",
  "properties": {
    "scope": {
      "type": "string",
      "description": "Sync one chat's older messages or request full account history (WhatsApp Business only).",
      "enum": ["chat", "full"]
    },
    "chat_id": {
      "type": "string",
      "description": "Exact chat JID or phone number. Required when scope is chat."
    },
    "count": {
      "type": "integer",
      "description": "Older messages to request for scope chat (1–200). Defaults to 50.",
      "minimum": 1,
      "maximum": 200
    },
    "days": {
      "type": "integer",
      "description": "Days of history to request for scope full (1–3650)."
    },
    "from_timestamp": {
      "type": "integer",
      "description": "Optional start Unix timestamp in seconds for scope full."
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["scope"],
  "additionalProperties": false
}
```

**Rules:** For `scope: "chat"`, requires at least one stored message in that chat and directs the caller to check `history_sync` via `get_message`. For `scope: "full"`, waits up to 15 seconds and reports `state` (`pending`, `answered`, `no_answer`), `response` (including `not_business` for regular personal accounts), and `messages_received`.

```text
=== History Sync Requested ===
Account ID: main
Scope: chat
Chat ID: 628123456789@s.whatsapp.net
Requested: 50 messages
Next step: Check get_message for updated history_sync status.
```

```text
=== Full History Sync ===
Account ID: main
Scope: full
State: answered | Response: not_business | Messages received: 0
Note: Only WhatsApp Business accounts share full history on demand; re-link to load personal history.
```

---

## 6. Messaging, Chat & Group Tools (5 Tools)

### 6.1 `send_message`

> Send text, an attachment, or both together (text becomes the caption) to one exact chat or phone number.

```json
{
  "type": "object",
  "properties": {
    "chat_id": {
      "type": "string",
      "description": "Exact chat JID (including @g.us groups) or international phone number."
    },
    "text": {
      "type": "string",
      "description": "Message text, or caption when attachment_path is also provided. Required when attachment_path is omitted."
    },
    "attachment_path": {
      "type": "string",
      "description": "Optional local file path on the Wasche host to send inline or as a document."
    },
    "send_as": {
      "type": "string",
      "description": "Optional delivery mode when sending attachment_path: media (inline photo/video/audio, max 16 MB) or document (raw uncompressed file, max 100 MB).",
      "enum": ["media", "document"]
    },
    "file_name": {
      "type": "string",
      "description": "Optional display filename (document mode only)."
    },
    "reply_to_message_id": {
      "type": "string",
      "description": "Optional ID of a message in chat_id to quote as a reply."
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["chat_id"],
  "additionalProperties": false
}
```

**Rules:** Requires at least one of `text` or `attachment_path`. Supports sending both in one call (`text` becomes the attachment caption). When `reply_to_message_id` is supplied, verify that the quoted message belongs to the same account and `chat_id`. Validates upload-path safety, file size limits, rejects `send_as` / `file_name` without `attachment_path`, and rejects `file_name` when `send_as` is `media`. Uses `normalize_phone_number` so brand-new numbers work without an existing chat row. Rejects offline accounts or groups where this account cannot send, and persists the accepted message immediately in local history.

```text
=== Message Accepted ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net
Message ID: 3EB0AAD
Reply to: 3EB0AAA
```

```text
=== Message Accepted ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net
Message ID: 3EB0AAE
Attachment: invoice.pdf (document)
Caption: Please review the attached invoice.
```

### 6.2 `update_chat_setting`

> Apply one read, archive/unarchive, pin/unpin, mute/unmute, or disappearing-message setting to a chat.

```json
{
  "type": "object",
  "properties": {
    "chat_id": {
      "type": "string",
      "description": "Exact chat JID or phone number."
    },
    "action": {
      "type": "string",
      "description": "One chat state change.",
      "enum": [
        "mark_read", "mark_unread",
        "archive", "unarchive",
        "pin", "unpin",
        "mute", "unmute",
        "set_disappearing"
      ]
    },
    "duration_seconds": {
      "type": "integer",
      "description": "For set_disappearing, supply a provider-supported duration in seconds or 0 to turn off. For mute, supply a positive duration or omit for indefinite mute. Omit for all other actions.",
      "minimum": 0
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["chat_id", "action"],
  "additionalProperties": false
}
```

**Rules:** Only `mark_read` sends blue-tick read receipts (subject to WhatsApp's DM privacy setting); `mark_unread` only toggles the unread badge on your own devices and sends no receipts. Reject `duration_seconds` on every action except `mute` and `set_disappearing`. (`archive`/`unarchive`, `pin`/`unpin`, `mute`/`unmute`, and `set_disappearing` are new parity actions not yet in `src/mcp.rs`.)

```text
=== Chat Updated ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net
Action: mark_read
Unread: 0 | Marked unread: No | Receipts sent: 2
```

```text
=== Chat Updated ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net
Action: mute
Muted: Yes | Duration: 3600 seconds
```

### 6.3 `update_message`

> Edit a sent message (within 15 minutes) or change its reaction, star, or pin state. Choose one action per call.

```json
{
  "type": "object",
  "properties": {
    "chat_id": {
      "type": "string",
      "description": "Exact chat JID or phone number."
    },
    "message_id": {
      "type": "string",
      "description": "Exact message ID from get_message or search_message."
    },
    "action": {
      "type": "string",
      "description": "One message update action.",
      "enum": ["edit", "react", "unreact", "star", "unstar", "pin", "unpin"]
    },
    "text": {
      "type": "string",
      "description": "Nonblank replacement text or caption. Required for edit."
    },
    "emoji": {
      "type": "string",
      "description": "Reaction emoji. Required for react."
    },
    "duration_seconds": {
      "type": "integer",
      "description": "Optional positive pin duration in seconds (pin only). Omit for default; use unpin to remove.",
      "minimum": 1
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["chat_id", "message_id", "action"],
  "additionalProperties": false
}
```

**Rules:** Validate action-specific field exclusivity in Rust (`text` only for `edit`; `emoji` only for `react`; `duration_seconds` only for `pin`). `edit` enforces WhatsApp's 15-minute edit window, ownership, and non-deleted state (`not_allowed` / `too_old`). `react` adds or replaces the account's reaction; `unreact` removes it. (`react`, `unreact`, `star`, `unstar`, `pin`, and `unpin` are new parity actions not yet in `src/mcp.rs`.)

```text
=== Message Updated ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net
Message ID: 3EB0AAD
Action: edit
Edited at: 2026-12-23 10:05 UTC
> I'll arrive at 6:30 instead.
```

```text
=== Message Updated ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net
Message ID: 3EB0AAD
Action: react
Emoji: 👍
```

### 6.4 `delete_message`

> Delete one message for me or revoke it for everyone.

```json
{
  "type": "object",
  "properties": {
    "chat_id": {
      "type": "string",
      "description": "Exact chat JID or phone number."
    },
    "message_id": {
      "type": "string",
      "description": "Exact message ID from get_message or search_message."
    },
    "scope": {
      "type": "string",
      "description": "Delete only for this account or revoke for everyone.",
      "enum": ["me", "everyone"]
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["chat_id", "message_id", "scope"],
  "additionalProperties": false
}
```

**Rules:** Never falls back from `everyone` to `me`. Enforces the 60-hour revoke window and admin rights for other members' messages in groups. Reports `not_allowed` / `too_old` using the 3-part error format.

```text
=== Message Deleted ===
Account ID: main
Chat ID: 628123456789@s.whatsapp.net
Message ID: 3EB0AAD
Scope: everyone
Deleted as: sender
```

### 6.5 `manage_group_member`

> Add, remove, promote, or demote members of a real WhatsApp @g.us group chat, or leave the group as the linked account.

```json
{
  "type": "object",
  "properties": {
    "chat_id": {
      "type": "string",
      "description": "Exact WhatsApp group chat JID (…@g.us)."
    },
    "action": {
      "type": "string",
      "description": "One group membership operation.",
      "enum": ["add", "remove", "promote", "demote", "leave"]
    },
    "member_ids": {
      "type": "array",
      "items": { "type": "string" },
      "minItems": 1,
      "description": "Exact member JIDs or phone numbers. Required for add, remove, promote, and demote. Omit for leave."
    },
    "account_id": {
      "type": "string",
      "description": "Account ID from status. Omit to use the active account (default \"default\")."
    }
  },
  "required": ["chat_id", "action"],
  "additionalProperties": false
}
```

**Rules:** _(New capability — not yet in `src/mcp.rs`.)_ Kept separate from `manage_contact` so local address-book segments are never confused with real WhatsApp `@g.us` group membership. Verifies that `chat_id` is a group and the account has rights for the action. Reports per-member outcomes when results differ (e.g., `Invite required`). `leave` applies to the linked account and rejects `member_ids`.

```text
=== Group Membership Updated ===
Account ID: main
Chat ID: 120363000111222@g.us
Action: add
Member ID: 628123456789@s.whatsapp.net | Added
Member ID: 628987654321@s.whatsapp.net | Invite required
```

---

## 7. Broadcast Campaign Tools (3 Tools, down from 23!)

### 7.1 `list_campaign`

> Inspect broadcast campaigns, progress status, recipients, template variables, execution runs, or delivery logs.

```json
{
  "type": "object",
  "properties": {
    "view": {
      "type": "string",
      "description": "What campaign data to return.",
      "enum": ["campaigns", "status", "recipients", "variables", "runs", "logs"]
    },
    "campaign_id": {
      "type": "string",
      "description": "Campaign ID. Required for status, recipients, variables, runs, and logs."
    },
    "run_id": {
      "type": "string",
      "description": "Optional run ID to scope logs to one execution run (defaults to all runs when omitted)."
    },
    "status": {
      "type": "string",
      "description": "Optional status filter (campaigns: draft/running/paused/completed/aborted; recipients: queued/sent/failed/aborted/new; logs: sent/failed/retrying)."
    },
    "query": {
      "type": "string",
      "description": "Optional search query for recipients or logs."
    },
    "limit": {
      "type": "integer",
      "description": "Maximum rows to return (recipients default: 50; logs default: 100).",
      "minimum": 1
    },
    "offset": {
      "type": "integer",
      "description": "Number of rows to skip for paging (recipients view only). Defaults to 0.",
      "minimum": 0
    },
    "account_id": {
      "type": "string",
      "description": "Optional sender account filter (campaigns view only)."
    }
  },
  "required": ["view"],
  "additionalProperties": false
}
```

```text
=== Campaigns (2) ===
Campaign ID: cmp_01 | December Promo | Status: running | Sent: 45/120 | Failed: 2
Campaign ID: cmp_02 | Renewal Reminder | Status: draft | Sent: 0/30 | Failed: 0
```

```text
=== Campaign Recipients (2 of 120) ===
Campaign ID: cmp_01
Recipient ID: rec_01 | Maya | +628123456789 | Status: sent
Recipient ID: rec_02 | Alex | +628987654321 | Status: queued | New: Yes
Next offset: 2
```

### 7.2 `manage_campaign`

> Create/schedule, control, rename, duplicate, delete, or update the template or delay range of a broadcast campaign. Choose one action per call.

```json
{
  "type": "object",
  "properties": {
    "action": {
      "type": "string",
      "description": "One campaign lifecycle or settings action.",
      "enum": [
        "create", "pause", "resume", "abort", "delete",
        "rerun", "retry_failed", "resend_aborted", "send_new",
        "rename", "duplicate", "update_template", "update_delay"
      ]
    },
    "campaign_id": {
      "type": "string",
      "description": "Target campaign ID. Required for every action except create."
    },
    "name": {
      "type": "string",
      "description": "Campaign name. Required for create and rename; optional for duplicate."
    },
    "template": {
      "type": "string",
      "description": "Message template supporting {name}, {first_name}, {phone}, {sender_name}, {device_name}, and imported columns. Required for create and update_template."
    },
    "recipients": {
      "type": "array",
      "items": { "type": "object" },
      "description": "Initial recipient objects (create only)."
    },
    "attachment_path": {
      "type": "string",
      "description": "Optional initial attachment path (create only)."
    },
    "send_as": {
      "type": "string",
      "description": "Optional attachment mode for create: media or document.",
      "enum": ["media", "document"]
    },
    "scheduled_at": {
      "type": "string",
      "description": "Optional ISO-8601 schedule time (create only)."
    },
    "min_delay_secs": {
      "type": "integer",
      "description": "Minimum anti-ban jitter delay in seconds (create and update_delay).",
      "minimum": 0
    },
    "max_delay_secs": {
      "type": "integer",
      "description": "Maximum anti-ban jitter delay in seconds (create and update_delay).",
      "minimum": 0
    },
    "include_recipients": {
      "type": "boolean",
      "description": "Copy recipients reset to queued (duplicate only)."
    },
    "account_id": {
      "type": "string",
      "description": "Primary sender account ID (create only)."
    },
    "account_ids": {
      "type": "array",
      "items": { "type": "string" },
      "description": "Sender account IDs for multi-sender pooling (create only)."
    }
  },
  "required": ["action"],
  "additionalProperties": false
}
```

```text
=== Campaign Updated ===
Action: create
Campaign ID: cmp_03
Name: January Launch
Status: running | Senders: main | Recipients: 85 | Delay: 8–20s
```

### 7.3 `manage_campaign_audience`

> Manage a campaign's recipients, attachments, or pooled sender accounts. Choose one action per call.

```json
{
  "type": "object",
  "properties": {
    "action": {
      "type": "string",
      "description": "One audience, attachment, or sender-pool action.",
      "enum": [
        "add_recipients", "import_recipients", "remove_recipients", "resend_recipient",
        "attach_media", "remove_attachment", "set_attachment_mode",
        "add_sender", "remove_sender"
      ]
    },
    "campaign_id": {
      "type": "string",
      "description": "Target campaign ID."
    },
    "recipients": {
      "type": "array",
      "items": { "type": "object" },
      "description": "Recipient objects to add (add_recipients only)."
    },
    "recipient_ids": {
      "type": "array",
      "items": { "type": "string" },
      "description": "Recipient IDs to delete (remove_recipients only)."
    },
    "recipient_id": {
      "type": "string",
      "description": "Single recipient ID to requeue (resend_recipient only)."
    },
    "group_id": {
      "type": "string",
      "description": "Contact segment ID whose members to add (add_recipients only)."
    },
    "group_name": {
      "type": "string",
      "description": "Contact segment name whose members to add (add_recipients only)."
    },
    "file_path": {
      "type": "string",
      "description": "Local file path (import_recipients or attach_media)."
    },
    "file_name": {
      "type": "string",
      "description": "Attachment file name (optional for remove_attachment to delete one; required for set_attachment_mode)."
    },
    "send_as": {
      "type": "string",
      "description": "Attachment delivery mode: media or document (attach_media and set_attachment_mode).",
      "enum": ["media", "document"]
    },
    "phone_column": {
      "type": "string",
      "description": "Optional spreadsheet phone column header (import_recipients only)."
    },
    "name_column": {
      "type": "string",
      "description": "Optional spreadsheet name column header (import_recipients only)."
    },
    "default_country_code": {
      "type": "string",
      "description": "Optional default country code (add_recipients and import_recipients)."
    },
    "account_id": {
      "type": "string",
      "description": "Sender account ID (required for add_sender and remove_sender)."
    }
  },
  "required": ["action", "campaign_id"],
  "additionalProperties": false
}
```

```text
=== Campaign Audience Updated ===
Action: add_recipients
Campaign ID: cmp_03
Added: 18 | Skipped (invalid): 1 | Source: VIP Customers (grp_01)
```

> **Tip for small models / AI agents:** Consider adding an optional CLI/env mode (e.g., `--mcp-profile=personal`) that hides the 3 campaign tools so personal-assistant clients only load **16 tools** (or **15 tools** if account lifecycle stays dashboard-only).

---

## 8. Complete Mapping (58 → 19 Tools)

Every existing tool in `src/mcp.rs` maps directly to 17 of the new tools (**71% fewer**); 2 tools (`manage_profile` and `manage_group_member`) add new parity capabilities:

| New Tool | Action / View | Replaces Existing Wasche Tool(s) | Old Count |
| :--- | :--- | :--- | :---: |
| **`status`** | _(default)_ | `whatsapp_list_accounts`, `whatsapp_get_status`, `whatsapp_list_contact_accounts` | 3 |
| **`manage_account`** | `add` | `whatsapp_add_account` | 1 |
| | `set_active` | `whatsapp_set_active_account` | 1 |
| | `rename` | `whatsapp_rename_account` | 1 |
| | `remove` | `whatsapp_remove_account` | 1 |
| | `get_qr_code` | `whatsapp_get_qr_code` | 1 |
| | `pair_code` | `whatsapp_pair_with_phone` | 1 |
| | `reset_pairing` | `whatsapp_reset_account_pairing` | 1 |
| **`manage_profile`** | `get`, `set_name`, `set_about`, `set_photo`, `remove_photo` | _(new parity capability)_ | 0 |
| **`open_dashboard`** | _(default)_ | `whatsapp_open_dashboard` | 1 |
| **`list_chat`** | _(default)_ | `whatsapp_list_chats` | 1 |
| **`get_chat`** | _(default)_ | `whatsapp_get_group_chat` (extended to direct chats) | 1 |
| **`list_contact`** | `view: "contacts"` _(default)_ | `whatsapp_list_contacts` | 1 |
| | `view: "groups"` | `whatsapp_list_contact_groups` | 1 |
| **`manage_contact`** | `sync` | `whatsapp_sync_contacts` | 1 |
| | `get_avatar` | `whatsapp_get_contact_avatar` | 1 |
| | `update` | `whatsapp_update_contact` | 1 |
| | `delete` | `whatsapp_delete_contacts` | 1 |
| | `import` | `whatsapp_import_contacts` | 1 |
| | `create_group` | `whatsapp_create_contact_group` | 1 |
| | `update_group` | `whatsapp_update_contact_group` | 1 |
| | `delete_group` | `whatsapp_delete_contact_group` | 1 |
| | `add_to_group` | `whatsapp_add_contacts_to_group` | 1 |
| | `remove_from_group` | `whatsapp_remove_contacts_from_group` | 1 |
| **`get_message`** | _(default)_ | `whatsapp_get_chat_messages` | 1 |
| **`search_message`** | _(default)_ | `whatsapp_search_messages` | 1 |
| **`sync_history`** | `scope: "chat"` | `whatsapp_sync_chat_history` | 1 |
| | `scope: "full"` | `whatsapp_request_full_history_sync` | 1 |
| **`send_message`** | _(text, attachment, or both + optional `reply_to_message_id`)_ | `whatsapp_send_direct`, `whatsapp_send_media`, `whatsapp_send_document` | 3 |
| **`update_chat_setting`** | `mark_read`, `mark_unread` (+ new: `archive`, `unarchive`, `pin`, `unpin`, `mute`, `unmute`, `set_disappearing`) | `whatsapp_mark_chat_read` | 1 |
| **`update_message`** | `edit` (+ new: `react`, `unreact`, `star`, `unstar`, `pin`, `unpin`) | `whatsapp_edit_message` | 1 |
| **`delete_message`** | `scope: "me"` / `"everyone"` | `whatsapp_delete_message` | 1 |
| **`manage_group_member`** | `add`, `remove`, `promote`, `demote`, `leave` | _(new parity capability)_ | 0 |
| **`list_campaign`** | `view: "campaigns"` | `whatsapp_list_broadcasts` | 1 |
| | `view: "status"` | `whatsapp_get_broadcast_status` | 1 |
| | `view: "recipients"` | `whatsapp_list_campaign_recipients` | 1 |
| | `view: "variables"` | `whatsapp_list_campaign_variables` | 1 |
| | `view: "runs"` | `whatsapp_list_campaign_runs` | 1 |
| | `view: "logs"` | `whatsapp_get_campaign_logs`, `whatsapp_get_run_logs` | 2 |
| **`manage_campaign`** | `create` | `whatsapp_schedule_broadcast` | 1 |
| | `pause`/`resume`/`abort`/`rerun`/`retry_failed`/`resend_aborted`/`send_new` | `whatsapp_control_broadcast` | 1 |
| | `delete` | `whatsapp_delete_broadcast` | 1 |
| | `rename` | `whatsapp_rename_campaign` | 1 |
| | `duplicate` | `whatsapp_duplicate_campaign` | 1 |
| | `update_template` | `whatsapp_update_campaign_template` | 1 |
| | `update_delay` | `whatsapp_update_campaign_delay_range` | 1 |
| **`manage_campaign_audience`** | `add_recipients` | `whatsapp_add_campaign_recipients` | 1 |
| | `import_recipients` | `whatsapp_import_campaign_recipients` | 1 |
| | `remove_recipients` | `whatsapp_delete_campaign_recipients` | 1 |
| | `resend_recipient` | `whatsapp_resend_recipient` | 1 |
| | `attach_media` | `whatsapp_attach_campaign_media` | 1 |
| | `remove_attachment` | `whatsapp_remove_campaign_attachments` | 1 |
| | `set_attachment_mode` | `whatsapp_set_campaign_attachment_mode` | 1 |
| | `add_sender` | `whatsapp_add_campaign_sender` | 1 |
| | `remove_sender` | `whatsapp_remove_campaign_sender` | 1 |
| **Total** | | **All 58 existing tools mapped + 2 new parity tools (19 total)** | **58** |

---

## 9. Future Parity (Not Yet in Wasche)

These remaining features from the Operon reference concept are deferred for later. Adding them fits directly into the 19-tool layout with minimal tool growth:

| Future Capability | Where It Fits |
| :--- | :--- |
| Image/video/audio/voice_note/sticker kinds | Expand `send_as` / add `kind` on `send_message` |
| Download cached attachment | New tool: `download_media` |
| Forward message to another chat | New tool: `forward_message` |
