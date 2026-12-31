<div align="center">

<img src="dashboard/public/wasche.png" width="140" alt="Wasche" />

# **Wasche**

[![Rust](https://img.shields.io/badge/Rust-2024_edition-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![MCP](https://img.shields.io/badge/MCP-19_Modular_Tools-purple?style=flat-square)](docs/mcp-tools.md)
[![Dashboard](https://img.shields.io/badge/Dashboard-SolidJS_v2_%2B_Vite-emerald?style=flat-square)](dashboard/)
[![License](https://img.shields.io/badge/License-Apache--2.0-blue?style=flat-square)](./LICENSE)

*Local-first WhatsApp MCP server, embedded web dashboard & multi-account broadcast scheduler.*  
*One single compiled Rust binary—one shared daemon for all your AI agents, zero cloud relays, and compact token-friendly outputs built for small and large models alike.*

</div>

<br/>

## **What is Wasche?**

**Wasche** connects AI agents (Operon, Claude, Cursor, Codex, Gemini, and any stdio MCP client) to one or more WhatsApp accounts while keeping your chats, media cache, contacts, and broadcast queues **100% local** in SQLite.

Unlike typical MCP servers that dump massive JSON blobs across dozens of repetitive tools, Wasche exposes **19 focused, modular tools** with flat schemas, compact raw-text outputs, and 3-part self-healing error messages—plus an embedded **SolidJS v2** web dashboard compiled directly into the binary via `rust-embed`.

- **Shared Daemon + Thin MCP Bridges**: Every MCP client connects over `stdin`/`stdout` to one persistent local daemon (`http://127.0.0.1:3030`). Closing or restarting your agent never drops your WhatsApp connection, active sync, or scheduled broadcast campaigns.
- **One Binary, Two Smart Launch Modes**: Double-click `wasche` (or run it in a terminal) to launch the daemon interactively with live logs (also saved to `wasche.log`) and auto-open the dashboard in your browser. When an MCP client launches it with piped stdio, it quietly switches to MCP bridge mode with zero browser popups.
- **Multi-Account Engine & Anti-Ban Broadcasts**: Manage multiple linked WhatsApp numbers simultaneously, pool senders across campaigns with strict per-account typing mutual exclusion, proportional typing presence, randomized jitter delays, idempotency stanza IDs, and 3-strike circuit breakers.
- **Local-First SQLite Archive**: Stores Noise E2EE session keys (`session.db`), chat messages, edits, revokes, read receipts, contacts, contact groups, and delivery audit logs locally in `archive.db`—listening on `127.0.0.1` only.

## **Why Wasche?**

Most messaging MCP servers expose 50–80 overlapping tools with nested JSON schemas and multi-kilobyte raw responses that quickly drain context windows and confuse smaller models. Wasche was reshaped around two practical goals:

1. **Token-Disciplined & Small-Model Friendly**: Consolidating **58 legacy tools down to 19** (a **71% reduction** across existing capabilities, plus profile & group-member parity) cuts schema overhead drastically while keeping every feature accessible via simple flat `action` / `view` parameters.
2. **Reliable Local Operation**: One compiled binary embeds the entire dashboard, reads live SQLite WAL state properly for accurate LID-to-phone chat merging and contact sync, hides empty WhatsApp system-only stub chats, and keeps a single daemon alive across every AI client on your machine.

| Common WhatsApp MCP Friction | How Wasche Handles It |
| --- | --- |
| **Too many overlapping tools** (50+ schemas flooding every turn) | **19 modular tools** under `src/tools/<tool>/` with flat JSON schemas (`additionalProperties: false`, no `oneOf`, no `default`). |
| **Verbose JSON tool responses** burning tokens | **Compact raw-text outputs** (`=== Banner ===`, `Key: value` lines, quoted message bodies, paging hints only when more data exists). |
| **Cryptic tool failures** causing retry loops | **3-part recovery errors** (`What failed` / `Context` / `How to fix`) plus explicit `Outcome Unknown` warnings for timed-out sends. |
| **Duplicate `"Unknown number"` chats & ghost stubs** | Reads live **`session.db-wal`** mappings (no `immutable=1`) to merge `@lid` chats into real contacts and hides system-only `e2e encrypted` placeholder chats. |
| **Agents killing the WhatsApp connection on exit** | **Detached shared daemon** owns the WhatsApp engines, scheduler, and dashboard; MCP clients spawn lightweight stdio bridges. |
| **Awkward manual startup & hidden logs** | **Interactive terminal detection**: double-click to see live logs (tee'd to `wasche.log`) and auto-open the dashboard; already running? Opens the dashboard and tails `wasche.log` until `Ctrl+C`. |

## **System Architecture**

Wasche separates the WhatsApp/scheduler daemon from short-lived MCP client processes, and keeps every MCP tool isolated in its own 6-file module:

```mermaid
flowchart TB
    subgraph CLIENTS["Callers"]
        direction LR
        MCP["MCP Clients<br/>(Operon, Claude, Cursor, Codex)"]
        USER["Human / Double-Click<br/>(Interactive Terminal)"]
        WEB["Browser<br/>(http://127.0.0.1:3030)"]
    end

    subgraph ENTRY["src/main.rs (Smart Launch Mode)"]
        direction LR
        BR["Bridge Mode<br/>(piped stdio -> JSON-RPC)"]
        INT["Interactive Mode<br/>(tee logs + auto-open browser)"]
    end

    subgraph DAEMON["Wasche Daemon (Single Instance per Port)"]
        direction TB
        API["src/web.rs<br/>REST API + Embedded SolidJS UI"]
        TOOLS["src/tools/*<br/>19 Modular Tools (direct or bridge)"]
        ACC["src/account.rs<br/>AccountManager & Multi-Sender Pool"]
        SIDE["src/sidecar.rs + pacing.rs<br/>Campaign Scheduler & Anti-Ban Pacing"]
        WA["src/whatsapp.rs<br/>whatsapp-rust Protocol Engine"]
        DB["src/archive/* + session.db<br/>SQLite WAL Archive & E2EE Keys"]
    end

    MCP --> BR
    USER --> INT
    WEB --> API
    BR --> API
    INT --> DAEMON
    API --> ACC
    API --> SIDE
    TOOLS --> ACC
    TOOLS --> SIDE
    ACC --> WA
    SIDE --> ACC
    WA --> DB
    ACC --> DB
```

## **MCP Tool Surface (19 Modular Tools)**

Every tool lives under `src/tools/<tool>/` with `mod.rs`, `args.rs`, `executor.rs`, `output.rs`, `error.rs`, and `tests.rs`. See the full schemas and output examples in [`docs/mcp-tools.md`](docs/mcp-tools.md).

| Domain | Tool | Purpose |
| --- | --- | --- |
| **Account & Dashboard** | `status` | Account connection states, active account, history sync progress, and contact counts. |
| | `manage_account` | Add/link (QR), switch active, rename, reconnect, or remove WhatsApp accounts. |
| | `manage_profile` | View or update own profile name, about text, and profile photo. |
| | `open_dashboard` | Return and open the embedded web dashboard URL in the default browser. |
| **Chats & Contacts** | `list_chat` | List direct and group chats (filtered by `query`, `kind`, `account_id`, or live group `refresh`). |
| | `get_chat` | Inspect details, metadata, read state, and contact groups for one chat. |
| | `list_contact` | Search and page contacts or local contact groups (`view: "contacts" \| "groups"`). |
| | `manage_contact` | Rename contacts, sync from session, create/update/delete groups, manage members, or import CSV/Excel. |
| **History & Search** | `get_message` | Page messages in a chat (`before_ms`, `around_message_id`, or `around_ms`). Read-only (never sends read receipts). |
| | `search_message` | Full-text search across archived messages with relevance/recent sorting and snippets. |
| | `sync_history` | Request older per-chat history or trigger a full history backfill from the phone. |
| **Messaging & Actions** | `send_message` | Send text, attachments (image/video/audio/document), or both together, with optional `reply_to_message_id`. |
| | `update_chat_setting` | Mark read/unread, archive/unarchive, pin/unpin, mute/unmute, or set disappearing timer. |
| | `update_message` | Edit, react/unreact, star/unstar, or pin/unpin a message. |
| | `delete_message` | Delete a message for yourself or for everyone (where WhatsApp allows). |
| | `manage_group_member` | Add, remove, promote, demote members, or leave a real `@g.us` group chat. |
| **Broadcast Campaigns** | `list_campaign` | Inspect campaigns, status, paged recipients, template variables, runs, or delivery logs. |
| | `manage_campaign` | Create, update, duplicate, delete, or control campaigns (`start`/`pause`/`resume`/`cancel`). |
| | `manage_campaign_audience` | Add/remove recipients, queue contact groups, import CSV/Excel, or manage sender pools. |

## **Project Layout**

```text
wasche/
├── src/
│   ├── main.rs                    # Smart CLI entrypoint (interactive, bridge, daemon, stop)
│   ├── lib.rs                     # Crate root & shared open_url() browser helper
│   ├── mcp.rs                     # Thin rmcp server registering all 19 tools
│   ├── account.rs                 # Multi-account lifecycle & active account routing
│   ├── whatsapp.rs                # whatsapp-rust engine, history sync & LID resolution
│   ├── sidecar.rs                 # Background broadcast campaign scheduler worker
│   ├── pacing.rs                  # Typing duration, jitter delays & phone normalization
│   ├── import.rs                  # CSV / XLSX / XLS contact & recipient import
│   ├── web.rs                     # Local REST API & rust-embed SolidJS SPA server
│   ├── archive.rs                 # SQLite archive core, WAL helper & contact sync
│   ├── archive/                   # Personal/group chats, search, read state, media & changes
│   └── tools/                     # 19 modular MCP tool directories + shared.rs helpers
├── dashboard/                     # SolidJS v2 + Vite 8 + Tailwind CSS v4 frontend
├── scripts/
│   ├── build-wasche.bat           # One-click Windows single-binary builder (Debug/Release)
│   └── ...                        # Release packaging, npm assembly & fixture scripts
├── docs/                          # Tool specs, architecture, daemon model & anti-abuse guides
└── tests/                         # Integration, schema contract, fixture & collision tests
```

## **Local Storage Layout**

Data is stored locally in the platform app data folder unless `WASCHE_DATA_DIR` is set (or `./data` exists in the current working directory):

- **Windows:** `%APPDATA%\wasche\wasche\data`
- **Linux:** `~/.local/share/wasche`
- **macOS:** `~/Library/Application Support/com.wasche.wasche`

```text
<data-dir>/
├── archive.db                     # Chats, messages, contacts, groups, campaigns & logs
├── archive.db-wal / -shm          # SQLite WAL journal
├── wasche.log                     # Daemon log (rotated to wasche.log.1 past 10 MB)
└── accounts/
    └── <account-id>/
        ├── session.db             # Noise E2EE session keys & lid_pn_mapping (WAL mode)
        ├── qr.html                # Latest QR pairing page (while linking)
        └── media/                 # Cached media files & video preview frames
```

## **Getting Started**

### Prerequisites

- **Rust**: 1.88+ (2024 edition) via [rustup.rs](https://rustup.rs/)
- **Node.js**: 20+ via [nodejs.org](https://nodejs.org/)
- **pnpm**: 9+ *(recommended for exact `pnpm-lock.yaml` versions; `scripts\build-wasche.bat` falls back to `npm --legacy-peer-deps` automatically)*

### Build a Single Binary (Windows — Recommended)

Double-click **`scripts\build-wasche.bat`** (or pass `debug` / `release` / `--run`):

```powershell
# Interactive menu (choose Debug or Release, optionally launch right after)
scripts\build-wasche.bat

# Direct builds
scripts\build-wasche.bat release
scripts\build-wasche.bat debug --run
```

This builds `dashboard/dist/` first and then compiles `wasche.exe` with the dashboard embedded directly inside (`target\release\wasche.exe` or `target\debug\wasche.exe`).

### Build from Source (Manual / macOS / Linux)

```bash
# 1. Build the embedded web dashboard
cd dashboard
pnpm install --frozen-lockfile
pnpm run build
cd ..

# 2. Compile the single release binary
cargo build --release --bin wasche
```

### Run Modes

| Command | Behavior |
| --- | --- |
| `wasche` *(double-click / terminal)* | Runs the daemon interactively with live logs (also saved to `wasche.log`) and opens `http://127.0.0.1:3030` in your browser. If a daemon is already running, opens the dashboard and tails `wasche.log` until `Ctrl+C`. |
| `wasche` *(piped stdio / MCP client)* | Starts a quiet MCP stdio bridge to the daemon on `WASCHE_WEB_PORT` (spawning a detached daemon if none answers) without opening a browser. |
| `wasche daemon` | Runs the daemon headless (stderr logging only, no browser popup). |
| `wasche stop` | Gracefully stops the running daemon and waits until its port closes. |

### Connect to an MCP Client

Point **Operon** (**Settings → Connectors → Add → Add custom MCP** → Local stdio), Claude Desktop, Cursor, or any stdio MCP host at your compiled binary with **no arguments**:

```json
{
  "mcpServers": {
    "wasche": {
      "command": "/path/to/wasche",
      "args": [],
      "env": {
        "RUST_LOG": "info"
      }
    }
  }
}
```

> **Tip:** Give every MCP client (and any interactive terminal launch) the same `WASCHE_WEB_PORT` and `WASCHE_DATA_DIR` so they all share one daemon and database.

### Environment Variables

| Variable | Purpose |
| --- | --- |
| `WASCHE_WEB_PORT` | Local HTTP port for the dashboard and daemon lock (default: `3030`). |
| `WASCHE_DATA_DIR` | Override the local data folder (default: `./data` if present, else platform app data). |
| `WASCHE_NO_BROWSER` | Set to `1` / `true` / `yes` / `on` to skip auto-opening the browser in interactive mode. |
| `WASCHE_UPLOAD_ROOTS` | Optional allowlist of directories for outbound media/file uploads (path-separated). |
| `WASCHE_DIST_DIR` | Optional path to serve an external `dashboard/dist` folder instead of embedded assets. |
| `RUST_LOG` | Tracing log filter (default: `info`). |

## **Verification & Test Suite**

```bash
# Clippy check
cargo clippy --lib --bins

# Full Rust unit, integration & 19-tool schema contract tests
cargo test --all-targets

# Build dashboard frontend
cd dashboard && pnpm run build
```

## **Documentation**

- [MCP Tools Reference](docs/mcp-tools.md) — 19-tool schemas, raw-text examples, and 58 → 19 mapping table
- [Daemon & MCP Clients](docs/daemon-and-mcp-clients.md) — process model, upgrades, and troubleshooting
- [Architecture Specification](docs/whatsapp-mcp-scheduler-architecture.md) — multi-account model, scheduler internals, and REST API
- [Development](docs/development.md) — demo data fixtures
- [Broadcast Durability & Anti-Abuse Realities](docs/broadcast-durability-and-anti-abuse.md)
- [WhatsApp Media & Multi-Attachment Protocol Realities](docs/whatsapp-media-multi-attachment-realities.md)

## **License & Contributing**

Wasche is licensed under the **Apache License, Version 2.0**. See [LICENSE](./LICENSE) for full terms.

Contributions are welcome! Before sending a PR that adds tools or changes the RPC/archive behavior, please check [`docs/mcp-tools.md`](docs/mcp-tools.md) and include targeted unit tests under `src/tools/<tool>/tests.rs` or `tests/`.

---

<div align="center">

<br/>

Created by [**Akin01**](https://github.com/Akin01)  
*"Local-first WhatsApp automation. Compact for models, durable for real chats."*

<br/>

</div>
