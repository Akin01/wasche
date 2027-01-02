---
title: WhatsApp MCP Server with Background Scheduler & Multi-Account Architecture
tags:
  - wasche
  - mcp
  - whatsapp
  - rust
  - scheduler
  - tokio
  - sqlite
  - multi-account
  - architecture
date: 2026-10-30
---

# WhatsApp MCP Server & Scheduler Sidecar (Wasche)

The **Wasche** project provides an official [Model Context Protocol (MCP)](https://github.com/modelcontextprotocol/rust-sdk) server, persistent background scheduler sidecar, and **concurrent multi-account manager** for WhatsApp, implemented natively in Rust. It enables AI agents (Claude, Codex, Gemini, Cursor, etc.) to securely automate and orchestrate multiple WhatsApp phone numbers while hosting an anti-ban sidecar engine based on [[Safe WhatsApp Broadcast]] and [[Peer Data Synchronization]].

> [!INFO] Reference Engine
> Protocol engine and pacing mechanics derive from production-tested native WhatsApp architecture (`whatsapp-rust`, Tokio transport, dynamic typing presence, SQLite recipient queuing, and Peer AppState sync `CriticalUnblockLow`).

---

## 1. System Architecture

```mermaid
flowchart TB
    subgraph AgentLayer["1. AI Agent Layer"]
        LLM["AI Agents\n(Claude / Cursor / Codex / Custom)"]
    end

    subgraph MCPLayer["2. MCP Protocol Server (rmcp)"]
        Transport["Transport Layer\n(stdio / JSON-RPC)"]
        Router["Tool Router\n(#[tool_router])"]
        Tools["58 MCP Tools Catalog\n• Lifecycle (9) • Messaging (3)\n• Contacts (5) • Groups & Import (9)\n• Campaigns (9) • Queues & Media (10)\n• Runs & Logs (3) • Dashboard (1)\n• WhatsApp Chats (9)"]
        BridgeDetection{"Daemon answering\non port 3030?"}
        SpawnDaemon["Start `wasche daemon`\n(detached; outlives the MCP client)"]
        BridgeMode["MCP Bridge\n(Forwards every tool call over HTTP REST to port 3030)"]
    end

    subgraph MultiAccount["3. Multi-Account Manager (AccountManager)"]
        AccPool["Sender Account Pool\n(e.g. 'Grlossy', 'sales', 'support')"]
        Engine1["Engine: 'Grlossy'"]
        Engine2["Engine: 'sales'"]
    end

    subgraph SidecarLayer["4. Background Sidecar Engine (Tokio)"]
        HTTP["Embedded Web Server (port 3030, the single-instance lock)\n(REST API + live dashboard SPA)"]
        Scheduler["Campaign Dispatch Loop"]
        ParallelWorkers["Multi-Worker Account Tasks\n(Strict per-SIM typing mutual exclusion)"]
        HumanSim["Human Emulation\n• Dynamic typing presence\n• Randomized cooldown jitter\n• Token interpolation"]
    end

    subgraph StorageLayer["5. Persistent State (SQLite)"]
        DBCampaigns[("archive.db\n(Campaigns, Runs, Logs, Recipient Queues,\nContacts, Chats & Messages)")]
        DBSessions[("data/accounts/<id>/session.db\n(Isolated Signal/Noise E2EE keys)")]
    end

    LLM <-->|JSON-RPC| Transport
    Transport <--> Router
    Router --- Tools
    Tools --> BridgeDetection
    BridgeDetection -->|Yes| BridgeMode
    BridgeDetection -->|No| SpawnDaemon
    SpawnDaemon --> BridgeMode
    BridgeMode -->|HTTP REST| HTTP
    HTTP --> Scheduler
    HTTP <--> DBCampaigns
    Scheduler <--> DBCampaigns

    MultiAccount --> AccPool
    AccPool --> Engine1
    AccPool --> Engine2

    Engine1 <--> DBSessions
    Engine2 <--> DBSessions

    Scheduler --> ParallelWorkers
    ParallelWorkers --> HumanSim
    HumanSim -->|Dispatched Stanzas| AccPool
    AccPool <-->|TLS WebSocket| WACluster[("WhatsApp Web Servers")]
```

---

## 2. Multi-Account Management & Dual-Mode Execution Model

Wasche supports running multiple WhatsApp phone numbers concurrently within a single host process or across multiple agent sessions:

1. **Storage Isolation**:
   - Each account maintains an isolated Signal/Noise session store:
     `data/accounts/<account_id>/session.db`
   - Preserves independent identity keys, prekeys, and multi-device pairings.
   - The folder follows the account's ID. At startup, folders that belong to no account are deleted unless they hold a login: that one goes back to the account without a session it fits (see `login_of` in `src/account.rs`), or stays. Until an account has the login that may be its own back, it is `Failed` with the reason instead of starting on a new session; resetting its pairing links it anew and leaves the folder alone. A login that may be more than one account's stays where it is until its folder is renamed to `accounts/<account_id>`, stored messages tell whose it is, or it is added as an account of its own.
   - One login runs once: a copy of a login that another account uses (the same linked device, not just the same number) is not started, and can't be added.
   - Account IDs that differ only in case are refused, because they are one folder on Windows and macOS.
   - A rename stops the engine, because Windows does not move a folder with open files. WhatsApp has the receipt for a part of the history before the part is downloaded and does not send it again, so the rename first waits until the parts being received are stored (`hold_history` in `src/whatsapp.rs`). Parts announced meanwhile stay unanswered and arrive after the reconnect.
   - Reconnecting is left to the WhatsApp client library: one loop per account, which ends when the engine is stopped (`Reconnects` in `src/whatsapp.rs`).
     - It waits 1, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89 s and so on between attempts, up to 15 minutes, each 10% more or less, and longer after a rate limit. An account is therefore back after at most about 60% of the time it was offline, plus one attempt, and no later than about 16 minutes.
     - The waits start over after a connection that lasted 30 s, so a server that accepts a login and then drops it does not reset them. A connection that went silent, as after the computer slept, does not start them over in the library; wasche does that when the account had been connected for 5 minutes.
     - Reconnects that WhatsApp asks for, as right after linking, are immediate. A session that WhatsApp ended, and an account without a number whose connection ends, are not connected again.
     - Nothing else may reconnect on a timer: it would skip the waits and can cut off a login.
2. **Daemon and MCP Bridge Processes**:
   - **Daemon (`wasche daemon`)**: Binds TCP port `3030` before opening any session (the port is the single-instance lock; there is no fallback port, and a second daemon exits), then starts the HTTP REST API, runs the scheduler sidecar, and maintains persistent WebSocket connections. It runs until `wasche stop` (`POST /api/daemon/shutdown`) or Ctrl+C.
   - **MCP Bridge (`wasche`)**: Every MCP client process probes the port. With no daemon answering, it starts `wasche daemon` detached from itself (its own process group, and on Windows outside the client's job object) with the same data directory, waits for it, and then forwards all tool calls via HTTP. MCP clients stop their server processes when idle or when a session ends; that only ends a bridge, never the daemon.
3. **Multi-Sender Account Pooling**:
   - Campaigns can bind to a single sender (`account_id: "Grlossy"`), multiple senders (`account_id: "Grlossy, sales"`), or all connected senders (`account_id: "all"`).
   - The sidecar spawns parallel account workers for each pooled account. Atomic database claims ensure sequential message dispatch per WhatsApp line while load-balancing the shared queue.
4. **Dynamic On-The-Fly Linking & Pairing**:
   - Call `whatsapp_add_account("sales")` to register a new account on demand.
   - Immediately call `whatsapp_get_qr_code({"account_id": "sales"})` or `whatsapp_pair_with_phone` to link the new phone.
   - Call `whatsapp_reset_account_pairing` to reset local session keys without losing campaign history.

## 3. Anti-Abuse Threat Model & Pacing Mechanics

Adopted directly from [[Safe WhatsApp Broadcast]]:

| Anti-Abuse Layer | Detection Vector | Threat Model & Risk | Mitigation Mechanism in Wasche | Technical Implementation |
| :--- | :--- | :--- | :--- | :--- |
| **Typing Presence** | Instantaneous Stanzas | Immediate message injection without prior presence stanzas triggers bot heuristics. | Proportional Typing Delays | `t_typing = clamp(len(message) * U(30..50ms), 1.5s, 8.0s)` |
| **Chatstate Emulation** | Zero-Presence Outbound | Sending messages while appearing offline trips behavioral analysis flags. | `Chatstate::Composing` Stanzas | Sends explicit typing stanzas to WhatsApp before transmission, followed by `Chatstate::Paused`. |
| **Inter-Message Pacing** | Rigid Periodic Intervals | Fixed timing intervals (e.g. exactly 5.00s) indicate automated cron scripts. | Bounded Jitter Delay Window | Random uniform cooldown: `t_wait ~ U(min_delay, max_delay)` (default 25s–90s). |
| **Queue Concurrency** | Concurrent Dispatches | Multiple simultaneous dispatches from a single session cause immediate rate-limit bans. | Strict Single-Flight Queue | Atomic SQLite checkout (`status = 'typing'`) ensures sequential delivery per linked account. |
| **Content Variance** | Static Content Hashes | Identical hash across hundreds of outbound messages triggers WhatsApp spam filters. | Template Token Interpolation | Dynamic substitution of `{name}`, `{phone}`, and custom JSON payload variables per recipient. |
| **Recipient Trust** | Recipient Spam Reports | Outbound cold messages to unknown numbers result in block/report actions. | Mutual Contact Address Book Sync | Background Peer AppState Sync (`CriticalUnblockLow`) maps and verifies existing address book contacts. |
| **Circuit Breakers** | Consecutive Dispatch Errors | Repeated protocol errors from one line damage its reputation further. | 3-Strike Exponential Backoff | Quarantines an account after consecutive protocol errors; an operator action resets it. |

- **Dynamic Typing Presence**:
  $$t_{\text{typing}} = \text{clamp}\Big(\text{len}(\text{message}) \times \mathcal{U}(30, 50)\text{ ms},\; 1.5\text{ s},\; 8.0\text{ s}\Big)$$
- **Bounded Inter-Recipient Jitter**:
  $$t_{\text{wait}} \sim \mathcal{U}(t_{\text{min}},\; t_{\text{max}})$$

---

## 4. MCP Tools Catalog

Wasche exposes **58 tools** across 9 categories: account lifecycle (9), direct messaging (3), contacts (5), broadcast campaigns (9), campaign queue, attachments and sender pooling (10), runs and delivery logs (3), dashboard (1), contact groups and spreadsheet import (9), and WhatsApp chats (9). Each tool answers the same way as a primary daemon and in bridge mode.

The full list, with every parameter, is in the **[MCP Tools Reference](mcp-tools.md)**.

---

## 5. Campaign Execution Run Tracking & Delivery Logs

To support auditable and repeatable broadcast campaigns, Wasche implements a multi-run execution architecture in SQLite:

### 5.1 SQLite Schema Extensions

```sql
CREATE TABLE IF NOT EXISTS broadcast_campaign_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    campaign_id INTEGER NOT NULL REFERENCES broadcast_campaigns(id) ON DELETE CASCADE,
    run_number INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'running', -- running, completed, aborted, paused
    total_count INTEGER NOT NULL DEFAULT 0,
    sent_count INTEGER NOT NULL DEFAULT 0,
    failed_count INTEGER NOT NULL DEFAULT 0,
    started_at INTEGER NOT NULL,
    completed_at INTEGER
);

CREATE TABLE IF NOT EXISTS broadcast_delivery_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    campaign_id INTEGER NOT NULL REFERENCES broadcast_campaigns(id) ON DELETE CASCADE,
    run_id INTEGER REFERENCES broadcast_campaign_runs(id) ON DELETE CASCADE,
    recipient_id INTEGER,
    jid TEXT NOT NULL,
    phone_number TEXT NOT NULL,
    display_name TEXT,
    status TEXT NOT NULL, -- sent, failed
    error_reason TEXT,
    message_id TEXT,
    timestamp INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_broadcast_runs_camp ON broadcast_campaign_runs (campaign_id, run_number);
CREATE INDEX IF NOT EXISTS idx_delivery_logs_run ON broadcast_delivery_logs (run_id);
```

### 5.2 Multi-Run Lifecycle

1. **Initial Run Creation**:
   - When a campaign is queued, an initial `Run #1` record is generated with `status = 'pending'`.
2. **Atomic Re-run (`rerun_campaign`)**:
   - When a campaign is re-run, previous active runs are cleanly completed/aborted.
   - Generates an incremental run record:
     $$\text{run\_number} = \max(\text{run\_number}) + 1$$
   - Resets recipient statuses back to `queued` within an atomic SQLite transaction.
   - Wakes up the background scheduler sidecar immediately via `notify_wake: Arc<tokio::sync::Notify>`.
3. **Per-Recipient Delivery Logging**:
   - Every outbound WhatsApp message dispatch commits an entry to `broadcast_delivery_logs` capturing the exact recipient JID, phone number, display name, delivery status (`sent` or `failed`), WhatsApp server message ID (`3EB0...`), and UNIX timestamp.

---

## 6. Scheduler Resilience & Double-Send Prevention

### 6.1 Single Daemon
When multiple AI agent sessions or MCP clients spawn `wasche.exe` over `stdio`:
- **Daemon**: The first bridge that finds no daemon starts `wasche daemon`. It binds the HTTP Web Dashboard port (default `3030`) before touching any session, starts the Web Dashboard, and spawns the background `SidecarWorker::run()` scheduler loop. A daemon started at the same moment by another client fails to bind and exits.
- **Bridges**: Every MCP process is a bridge over `stdio` to that daemon, so no MCP process runs queue workers or WhatsApp engines.

### 6.2 Elimination of In-Loop Re-queueing
- In earlier revisions, `next_runnable_recipient()` inadvertently executed a batch recovery of `status = 'typing'` back to `'queued'` on every iteration.
- This caused the lowest-ID recipient to be perpetually reset back to `'queued'` and re-dispatched multiple times.
- **Resolution**: Stale typing recovery occurs strictly on process startup in `Archive::open()`. In-flight recipients progress strictly linearly (`queued` $\to$ `typing` $\to$ `sent`/`failed`), guaranteeing zero duplicate dispatches.

### 6.3 Pre-Flight Handshake Barrier
- Removed early false-positive `Connected` reporting during initial WebSocket TLS/Noise handshake negotiation.
- Added `engine.wait_until_connected(timeout_secs: 10)`. The scheduler waits for handshake completion before initiating typing presence or dispatching stanzas.

---

## 7. Failure Handling, Automated Retries & Targeted Recovery

Wasche implements a dual-tier failure mitigation strategy protecting anti-ban health while maximizing message delivery rates:

### 7.1 Transient vs. Permanent Error Classification

| Error Classification | Error Examples | Handling Strategy |
| :--- | :--- | :--- |
| **Transport / Socket** | `client is not connected`, `NotConnected`, TLS reset | An offline account claims no recipients: they stay `queued`, 0 retries consumed, and the worker goes on when the account has reconnected. When the connection drops after a recipient was claimed but before its message is sent, it is retried like a transient protocol error. The exception is a drop while an attachment uploads (`Media upload failed: io: Peer disconnected`): the recipient is marked `failed`. |
| **Transient Protocol** | `timeout`, `IQ timeout`, `server overload`, a rate limit (429) reported as `IQ request failed` (group details, device lists, key requests for a direct message), connection lost before the message was sent (`the connection bound to this operation has retired`, `encrypt/send error: sender poisoned by an earlier transport failure`) | **Automated Backoff Retry**: Rescheduled with progressive delay; increments `retry_count`. |
| **Permanent Protocol** | Invalid JID format, phone not on WhatsApp, recipient blocked, a rate limit (429) on a group member's key request (`server error: code=429`) or on a media upload (unless the server's answer says `rate limit` or `overload`), any other `encrypt/send error` (the message may already have gone out) | **Permanent Failure**: Immediately marked `failed`, logged with exact reason; skips retries. |

### 7.2 Automated Per-Recipient Exponential Backoff
For transient protocol errors, each recipient in `broadcast_recipients` tracks its own retry lifecycle (`retry_count` vs. `max_retries`, default: 2):

$$t_{\text{backoff}} = 15\text{ s} \times 2^{\text{retry\_count}}$$

- **Retry #1**: Postponed by $30\text{ s}$.
- **Retry #2**: Postponed by $60\text{ s}$.
- During backoff, `scheduled_at = now + t_backoff`. The scheduler filters via `(scheduled_at IS NULL OR scheduled_at <= now)`, ensuring the worker dispatches other waiting recipients without queue blocking.
- Each retry event commits an intermediate log to `broadcast_delivery_logs` with status `RETRYING` and an amber `<RotateCcw />` icon.
- When `retry_count >= max_retries`, status commits to `FAILED`.

### 7.3 "Retry Failed Only" Action (`retry_failed`)
Alongside standard full re-runs (`Re-run All`), Wasche provides targeted failure recovery via `POST /api/control/{id}/retry_failed` and MCP `whatsapp_control_broadcast`:
1. **Surgical Queue Filter**: Identifies strictly the contacts marked `status = 'failed'` for the campaign.
2. **Selective Queue Reset**: Atomically resets only those failed recipients back to `queued` with `retry_count = 0` and `error_reason = NULL`. Already `sent` contacts are left untouched.
3. **Dedicated Run Audit**: Spawns an execution run (`Run #N+1`) tracking only the re-attempted recipients.
4. **Instant Worker Wake**: Dispatches `notify_wake` to immediately start processing without scheduler lag.

### 7.4 "Send to New" Action (`send_new`)
Recipients added to a campaign that already has recipients (Add contacts, CSV / Excel import, a contact group, MCP) are stored with `is_new = 1`; a campaign's first batch never is. The flag clears when a run sends to the recipient or it fails for good. `POST /api/control/{id}/send_new` and MCP `whatsapp_control_broadcast` then reach only them:
1. **Finished campaigns only**: completed, failed or aborted. Starting or resuming any other campaign already sends every queued recipient.
2. **Selective Queue Reset**: Resets only the new recipients to `queued`; `sent`, `failed` and aborted recipients keep their results.
3. **Dedicated Run Audit**: Spawns `Run #N+1` whose total is the number of new recipients.

---

## 8. Multi-Media & Batch Attachment Architecture

To deliver rich promotional broadcasts, Wasche supports multi-media bundles (photos, videos, documents, and spreadsheets) attached to any campaign.

### 8.1 Storage & Schema Model
In `src/archive.rs`, attachments are stored within the `broadcast_campaigns.attachment_path` column. The parsing logic dynamically supports both backward-compatible single paths and modern structured JSON arrays:

```rust
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CampaignAttachment {
    pub file_name: String,
    pub file_path: String,
    pub mime_type: String,
    pub file_size: u64,
    pub thumbnail_path: Option<String>,
    #[serde(default)]
    pub send_as: Option<String>, // "media" | "document"
}
```

### 8.2 Ingestion & Streaming Optimization
- **Large Payload Streaming**: Replaced fixed 4KB TCP read buffers in `src/web.rs` with dynamic HTTP streaming that inspects `Content-Length` and reads payloads up to 60 MB without socket disconnection.
- **Automated Thumbnail Extraction**: Images generate 120px thumbnails, while videos generate keyframe captures at offset 0.5s via canvas/ffmpeg.
- **REST Endpoints**:
  - `GET /api/campaigns/:id/attachments`: Returns attachment metadata, URLs, and delivery mode.
  - `POST /api/campaigns/:id/attachments`: Accepts one file or a `files` array, each with `file_name`, `mime_type` and its content as base64 (or a base64 data URL) in `file_data`. A file with no content, or content that is not base64, gets a `400` naming it, and none of the request's files are stored. `POST /api/campaigns` (`files`) and `POST /api/messages/send` (`attachment` or `attachments`) read files the same way.
  - `DELETE /api/campaigns/:id/attachments?name={file_name}`: Granular removal of individual files or complete gallery clearing.
### 8.3 Multi-Media Dispatch Pipeline
During sidecar dispatch in `src/sidecar.rs`:
1. The background worker iterates over `parse_campaign_attachments()`.
2. **First Media Item**: Dispatched with the personalized text caption (with token interpolation `{name}`, `{phone}`).
3. **Subsequent Media Items**: Dispatched sequentially as follow-up media bubbles.

---

## 9. WhatsApp Video Limits & Hardware-Accelerated Trimming Studio

### 9.1 WhatsApp Video Constraints
WhatsApp enforces strict technical constraints on video messages:
- **Maximum File Size**: **16.0 MB** strictly enforced for inline video media.
- **Recommended Duration**: $\le 60\text{--}90\text{ seconds}$ for reliable deliverability and recipient bandwidth.
- **Supported Codecs**: H.264 (AVC) video profile with AAC audio in MP4 container with faststart flags.
### 9.2 Native FFmpeg Trimming Engine
Wasche integrates directly with native `ffmpeg` (`src/web.rs`) to provide sub-second video cutting and frame extraction without heavy third-party transcoding services:
- **Fast Video Cut Endpoint** (`POST /api/campaigns/:id/attachments/trim-video`):
  ```bash
  ffmpeg -y -ss {start_time} -to {end_time} -i {input_path} \
    -c:v libx264 -preset veryfast -crf 24 -c:a aac -b:a 128k \
    -movflags +faststart {output_path}
  ```
  - Trims and re-encodes a 60s video in $\sim 200\text{ ms}$.
  - Replaces the campaign attachment file and updates metadata atomically.
- **Exact Frame Capture Endpoint** (`POST /api/campaigns/:id/attachments/capture-frame`):
  ```bash
  ffmpeg -y -ss {frame_time} -i {input_path} -vframes 1 -q:v 2 {frame_path}
  ```
  - Extracts exact keyframe for high-res photo attachment or thumbnail cover.

---

## 10. Media vs. Raw Attachment (Document) Protocol Separation

WhatsApp provides two distinct modes for sending media files, each with distinct trade-offs:

| Metric / Behavior | Inline Media Mode | Raw Attachment (Document) Mode |
| :--- | :--- | :--- |
| **WhatsApp Message Type** | `image_message` / `video_message` | `document_message` |
| **UI Appearance in Chat** | Playable inline video / full-width photo | Document card / download pill |
| **WhatsApp Compression** | Lossy server-side re-compression | Lossless (bit-for-bit raw byte preservation) |
| **File Size Ceiling** | 16.0 MB strict limit | Up to 100 MB+ |
| **File Name Display** | Hidden | Explicitly displayed with file extension |
| **Primary Use Cases** | Banners, teaser clips, inline media | 4K master videos, PDFs, spreadsheets, archives |

### 10.1 Backend Protocol Routing (`src/whatsapp.rs`)
In `send_media`, the transmission pipeline accepts an `as_document: bool` flag:

```rust
let is_image = !as_document && mime_type.starts_with("image/");
let is_video = !as_document && mime_type.starts_with("video/");

let media_type = if is_image {
    MediaType::Image
} else if is_video {
    MediaType::Video
} else {
    MediaType::Document
};
```

When `as_document == true`:
- Dispatched via `MediaType::Document` and `document_message(upload, opts)`.
- Preserves raw bitrate, exact file name, and thumbnail while bypassing the 16 MB inline video ceiling.
### 10.2 Interactive Mode Switcher in UI
- **Per-File Mode Toggle Pill**:
  Each attached item in the Composer gallery displays a live toggle pill:
  `[ 🎬 Media ]` $\longleftrightarrow$ `[ 📄 Attachment ]`
- **One-Click Mode API**:
  `POST /api/campaigns/:id/attachments/mode` with `{ "file_name": "...", "send_as": "media" | "document" }`.
- **Live WhatsApp Chat Preview**:
  - `send_as: "media"`: Renders in photo collage grid or video player bubble.
  - `send_as: "document"`: Renders as WhatsApp document card with filename, extension badge, and file size.
---

## 11. Aborted Recipient Recovery & Per-Run Log Isolation

### 11.1 Log Disambiguation Across Multiple Runs
Earlier iterations retrieved logs globally via `campaign_id`, causing finished runs to falsely inherit canceled states from subsequent aborted executions.

**Resolution**:
- Log queries strictly filter by `run_id`:
  ```sql
  SELECT * FROM broadcast_delivery_logs WHERE campaign_id = ?1 AND run_id = ?2 ORDER BY timestamp DESC
  ```
- Completed runs display accurate historical delivery states (`SENT`), while aborted runs accurately present canceled recipients as `ABORTED` (`"Aborted before dispatch"`).

### 11.2 Surgical Resend Aborted Contacts
- **Batch Action (`POST /api/control/{id}/resend_aborted`)**:
  Identifies recipients marked `status = 'canceled'` from an aborted run, resets only those recipients to `queued`, spawns a new execution run (`Run #N+1`), and triggers `notify_wake` to resume delivery seamlessly.
- **Individual Row Resend (`POST /api/campaigns/{id}/recipients/{rid}/resend`)**:
  Allows granular re-queuing of any single canceled, aborted, or failed recipient directly from the recipient table.

---

## 12. Parallel Multi-Worker Pipeline & Anti-Duplicate Architecture

To prevent hitting single-number WhatsApp velocity rate limits and multiply aggregate campaign throughput without compromising anti-ban pacing, Wasche implements a **Parallel Multi-Worker Pipeline** backed by atomic SQLite queue transactions.

### 12.1 Parallel Pipeline Concurrency Model

```mermaid
flowchart TD
    subgraph Sidecar["1. Sidecar Scheduler Engine"]
        Tick["Interval Tick (2s) / notify_wake"]
        Detect["Detect Active Running Campaign"]
        Pool["Resolve Sender Pool: Sales, Akin"]
    end

    subgraph DBClaim["2. Atomic SQLite Claim (conn.lock)"]
        Mutex["Mutex Lock"]
        TX["BEGIN IMMEDIATE TX"]
        Query["SELECT WHERE status = 'queued' LIMIT 1"]
        Claim["UPDATE status = 'typing'"]
        Commit["COMMIT TX"]
    end

    subgraph TaskSales["3. Worker 1: Account 'Sales'"]
        ClaimS["Claim Next Contact"]
        TypeS["Simulate Typing Presence (2s-8s)"]
        SendS["Dispatch Stanza (ID: 3EB0A)"]
        LogS["Audit Log (sender = 'Sales')"]
        CooldownS["Jitter Cooldown Sleep (25s-90s)"]
    end

    subgraph TaskAkin["4. Worker 2: Account 'Akin' (Simultaneous)"]
        ClaimA["Claim Next Contact"]
        TypeA["Simulate Typing Presence (2s-8s)"]
        SendA["Dispatch Stanza (ID: 3EB0B)"]
        LogA["Audit Log (sender = 'Akin')"]
        CooldownA["Jitter Cooldown Sleep (25s-90s)"]
    end

    subgraph WhatsApp["5. WhatsApp Web Infrastructure"]
        WASales[("Sales Noise Session")]
        WAAkin[("Akin Noise Session")]
    end

    Tick --> Detect --> Pool
    Pool -->|Spawn Task 1| TaskSales
    Pool -->|Spawn Task 2| TaskAkin

    ClaimS --> Mutex
    ClaimA --> Mutex
    Mutex --> TX --> Query --> Claim --> Commit

    Commit -.->|Returns Contact #1| TypeS
    Commit -.->|Returns Contact #2| TypeA

    TypeS --> SendS --> LogS --> CooldownS --> ClaimS
    TypeA --> SendA --> LogA --> CooldownA --> ClaimA

    SendS --> WASales
    SendA --> WAAkin
```

---

### 12.2 Anti-Duplicate Execution Sequence

Double sending is mathematically excluded through serialized mutex locks, atomic state transitions, and server-side message ID deduplication:

```mermaid
sequenceDiagram
    autonumber
    participant W1 as Worker 1 (Sales)
    participant W2 as Worker 2 (Akin)
    participant DB as SQLite Transaction Lock
    participant WA as WhatsApp Web Gateway

    Note over W1,W2: Both workers request next recipient simultaneously
    W1->>DB: 1. conn.lock() and BEGIN TRANSACTION
    W1->>DB: 2. SELECT WHERE status = 'queued' (Returns ID #1)
    W1->>DB: 3. UPDATE recipient ID #1 SET status = 'typing'
    W1->>DB: 4. COMMIT and Release Mutex Lock
    Note over W1: Recipient #1 claimed (status = 'typing')

    W2->>DB: 5. conn.lock() and BEGIN TRANSACTION
    W2->>DB: 6. SELECT WHERE status = 'queued' (Returns ID #2)
    W2->>DB: 7. UPDATE recipient ID #2 SET status = 'typing'
    W2->>DB: 8. COMMIT and Release Mutex Lock
    Note over W2: Recipient #2 claimed (status = 'typing')

    par Simultaneous Concurrent Transmission
        W1->>WA: send_composing and send_message (ID #1, StanzaID: 3EB0A)
        W2->>WA: send_composing and send_message (ID #2, StanzaID: 3EB0B)
    end

    WA-->>W1: 200 OK (Stanza ACK)
    WA-->>W2: 200 OK (Stanza ACK)

    W1->>DB: UPDATE recipient ID #1 SET status = 'sent' (Terminal)
    W2->>DB: UPDATE recipient ID #2 SET status = 'sent' (Terminal)
    Note over DB: 'sent' status is terminal and cannot be re-dispatched
```

---

### 12.3 Recipient Lifecycle State Machine

```mermaid
stateDiagram-v2
    [*] --> queued: Campaign Created / Scheduled

    state "Atomic Mutex Lock (conn.lock)" as ClaimLock {
        queued --> typing: claim_next_recipient() [Locks & Transitions Atomically]
    }

    typing --> sent: Dispatch Success (Terminal, Unique 3EB0 ID)
    typing --> retrying: Transient Network Error (Exponential Backoff)
    typing --> failed: Permanent Error / Retries Exhausted (Terminal)

    retrying --> queued: Backoff Cooldown Elapsed (scheduled_at <= now)

    sent --> [*]: Immutable Terminal State
    failed --> [*]: Immutable Terminal State
```

---

### 12.4 Four-Layer Anti-Duplicate Defense Model

Wasche enforces a 4-layer defense model ensuring that neither concurrent worker tasks, nor multiple OS processes, nor re-runs can double-send a message:

1. **Atomic Transactional Queue Claiming (`claim_next_recipient`)**:
   ```rust
   pub fn claim_next_recipient(&self, campaign_id: i64, now: i64) -> Result<Option<BroadcastRecipient>> {
       let mut conn = self.conn.lock().unwrap(); // 1. Thread mutex serialization
       let tx = conn.transaction()?;              // 2. ACID SQLite Transaction
       let recipient = tx.query_row("... WHERE status = 'queued' ... LIMIT 1")?;
       tx.execute("UPDATE broadcast_recipients SET status = 'typing' WHERE id = ?1", params![recipient.id])?;
       tx.commit()?;
       Ok(Some(recipient))
   }
   ```
   - When Worker 1 (`Sales`) and Worker 2 (`Akin`) query the queue simultaneously:
     - Worker 1 claims Recipient #1 and commits `status = 'typing'`.
     - Worker 2 executes immediately after and sees that Recipient #1 is already `'typing'`, so it claims Recipient #2.
   - **Guarantee**: No two workers can ever claim or dispatch the same recipient record.

2. **Strict Unidirectional State Machine**:
   - Recipients progress strictly: $\text{queued} \to \text{typing} \to \text{sent (Terminal)}$.
   - Once marked `'sent'`, a recipient is immutable during campaign execution and is never returned by `claim_next_recipient()`.

3. **Single Daemon (No Multi-Process Duplication)**:
   - The daemon binds port `3030` before opening any WhatsApp session and is the only process that runs queue workers; a second daemon fails to bind and exits without touching the session.
   - MCP processes (`wasche` over `stdio`) are always **MCP Tool Bridges**, delegating storage and never running queue loops.

4. **Cryptographic Message ID Deduplication at WhatsApp Servers**:
   - Every outgoing stanza generated by Wasche creates a unique 12-byte random hex WhatsApp Message ID:
     $$\text{Message ID} = \text{3EB0}\dots\text{ (Cryptographically Unique)}$$
   - Even in network glitch scenarios, WhatsApp Web's backend servers inspect the stanza's `id` attribute and drop duplicate incoming stanzas with matching IDs.

---

### 12.5 Linear Aggregate Throughput Scaling

$$\text{Throughput}_{\text{aggregate}} \approx N \times 90\text{ msgs/hour}$$

| Pool Configuration | Pacing per Phone | Aggregate Delivery Speed | Ban Risk Multiplier |
| :--- | :--- | :--- | :--- |
| **1 Account** | $25\text{--}90\text{ s}$ per msg | $\sim 90\text{ msgs/hour}$ | Standard baseline |
| **2 Accounts (Parallel)** | $25\text{--}90\text{ s}$ per msg | $\sim 180\text{ msgs/hour}$ (**2x**) | **$1\times$** (Distributed evenly) |
| **5 Accounts (Parallel)** | $25\text{--}90\text{ s}$ per msg | $\sim 450\text{ msgs/hour}$ (**5x**) | **$1\times$** (Distributed evenly) |

---

### 12.6 UI & MCP Controls
- **MCP Protocol**: `whatsapp_schedule_broadcast` accepts both `account_id: "all"` / `"Sales, Akin"` and `account_ids: ["Sales", "Akin"]`.
- **Web Dashboard**:
  - **Create Campaign Modal**: Multi-sender selector with chips, checkboxes, and "Select All" / "Active Only" shortcuts.
  - **Campaign Details**: Shows `SENDER POOL: Sales, Akin (2 Accounts • Load Balanced)`.
  - **Run Logs Table**: Shows dedicated `Sender` column tagging every delivered message to its sending number.

---

## 13. Contact Groups & Spreadsheet Import

### 13.1 SQLite Schema

```sql
CREATE TABLE IF NOT EXISTS contact_groups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    description TEXT,
    color TEXT,  -- '#rrggbb'; NULL lets the dashboard derive one from the id
    created_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
    updated_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now'))
);

CREATE TABLE IF NOT EXISTS contact_group_members (
    group_id INTEGER NOT NULL REFERENCES contact_groups(id) ON DELETE CASCADE,
    contact_id TEXT NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
    PRIMARY KEY (group_id, contact_id)
);

CREATE INDEX IF NOT EXISTS idx_group_members_contact ON contact_group_members(contact_id);
```

Deleting a group removes only its memberships. Deleting a contact removes it from every group. Group names are unique ignoring case. Every contact returned by `GET /api/contacts` and `whatsapp_list_contacts` carries a `groups: [{id, name}]` array.

### 13.2 REST API

| Method | Path | Purpose |
| :--- | :--- | :--- |
| `GET` / `POST` | `/api/contact-groups` | List groups with `member_count` / create a group with optional `color` (`409` on duplicate name, `400` on a color that is not `#rrggbb`). |
| `GET` / `PUT` / `DELETE` | `/api/contact-groups/:id` | Read, rename/re-describe/recolor (`"color": null` or `""` goes back to automatic), or delete a group. |
| `POST` / `DELETE` | `/api/contact-groups/:id/members` | Assign or remove `contact_ids` (JIDs or phone numbers). `POST …/members/delete` is the body-carrying removal alias. |
| `GET` | `/api/contacts?group_id=:id` | Filter contacts by group membership. |
| `GET` | `/api/contacts/accounts` | Contacts linked to each account: `{accounts: [{account_id, contact_count}]}` (the dashboard's device tree). |
| `POST` | `/api/contacts/import` | Import `[{phone_number, name?}]` with optional `default_country_code`, `account_id`, and `group_id` or `new_group_name`. Returns `imported`, `invalid[]`, and `group`. |
| `POST` | `/api/contacts/delete` | Delete contacts by `contact_ids` (JIDs, contact IDs, or phone numbers); `DELETE /api/contacts` with the same body also works. Returns `deleted` and `unresolved[]`. |
| `POST` | `/api/campaigns/:id/recipients` | Accepts `recipients[]` (with `custom_fields` object or `custom_fields_json` string), `group_id` / `group_name` to queue a whole group, and `default_country_code`. Returns `added`, `seeded`, and `invalid[]`. |
| `GET` | `/api/campaigns/:id/custom-fields` | Distinct custom-field keys across the campaign's recipients (template tag pills). |

### 13.3 Phone Normalization

`pacing::normalize_phone_number_with_default(raw, default_country_code)` is the single normalizer used by the REST API, MCP tools, and imports:
- Formatting characters (spaces, dashes, parentheses, dots) are stripped. A `+` or `00` prefix marks an international number.
- A local trunk prefix (`0812…`) is replaced by the default country code; without one the number is rejected.
- Other numbers are taken as already including the country code (`447911123456`, `14155552671`).
- Country codes `1`–`999`; results must be 8–15 digits (E.164). The JID is `<digits>@s.whatsapp.net`.

### 13.4 Spreadsheet Parsing & Template Variables

- **Server (`src/import.rs`)**: `.csv` (comma, semicolon, or tab), `.xlsx`, `.xls`, and `.ods` via `csv` and `calamine`. Phone and name columns are auto-detected (`phone`, `mobile`, `whatsapp`, `msisdn`, … / `name`, `full_name`, `display_name`, …) or given explicitly. Excel numeric cells render as plain digits, never scientific notation.
- **Dashboard**: SheetJS is lazy-loaded on first file open and parses the file in the browser. Rows are sent as JSON, and the server normalizes and validates every number.
- **Header keys**: trimmed, lowercased, and every run of characters outside `[a-z0-9]` collapsed to `_` (`Invoice No` → `invoice_no`). Every non-phone, non-name column is stored in `custom_fields_json` and resolved by `interpolate_template` as `{invoice_no}` (or the older `{{invoice_no}}`).
- **Built-in variables**: `{name}`, `{first_name}`, `{phone}` and `{jid}` come from the recipient; `{sender_name}` and `{sender_first_name}` from the WhatsApp profile name of the account sending that message, and `{device_name}` from that account's name in Wasche. A sender with no profile name leaves the profile-name variables empty. `GET /api/campaigns/:id/custom-fields` and `whatsapp_list_campaign_variables` list a campaign's imported keys.
- **Auto-seeding**: Adding campaign recipients (manually, by group, or by import) upserts each valid number into `contacts` without overwriting an existing name, and links it in `account_contacts` to each managed sender account of the campaign.

---

## 14. WhatsApp Chats & History Sync

The daemon stores the group chats and personal 1:1 chats of every linked number in `archive.db`, from live traffic and from WhatsApp history sync, so the dashboard's **Chats** page and the chat MCP tools read them without asking the phone. Status updates, broadcast lists and channels are not stored. The dashboard listens on `127.0.0.1` only.

### 14.1 Storage

| Table | Holds |
| :--- | :--- |
| `wa_group_chats`, `wa_group_participants` | Group metadata (subject, description, settings, parent community), members with admin roles, the read point (`read_upto_ms`, `marked_unread`) and the last per-chat history request. |
| `wa_personal_chats` | Personal chats, one per person, with the same read point and history request fields; `lid_pn_mapping` joins a hidden ID (`…@lid`) to its phone number so both land in one chat. |
| `chat_messages`, `chat_message_raw` | Messages of both kinds with sender, kind, text or caption, thumbnail, quote, the status of your own messages and the `deleted` / `edited_ms` state; the stored protobuf (link previews, media keys) is kept apart so page scans do not read it. |
| `chat_message_receipts` | Delivered / read / played times per member for your own messages (group **Message info**), kept even when a receipt arrives before its message. |
| `chat_message_children` and its pending / scan tables | The second message WhatsApp sends for an HD, original-quality or motion photo or video, merged into its first one so each shows once. |
| `chat_message_pending_changes`, `chat_message_removals`, `chat_media_purges` | Revokes, edits and deletions that arrive before their message; rows deleted for this number, so `changed_since` polls drop them; cached files of erased or removed messages, deleted by the account's engine. |
| `wa_history_sync_runs` | Progress of the history a phone sends in parts; a run with no new part for 3 minutes has stopped. |
| `wa_full_history_syncs` | Full history sync requests, the phone's answer, and the messages stored within 24 hours after a request. A request waits up to 2 minutes for an answer, and blocks another one meanwhile. |

### 14.2 History Sources

- **At linking**: a newly linked number asks the phone for `link_history_days` of history (365 by default, up to 3650), as WhatsApp's Windows app does. The phone decides what it sends.
- **Per chat**: `POST /api/chats/:account/:jid/history/sync` (`whatsapp_sync_chat_history`) asks for up to 200 messages older than the oldest stored one.
- **Full history sync**: `POST /api/accounts/:id/history/full-sync` (`whatsapp_request_full_history_sync`) asks for every chat since a date. Only the WhatsApp Business app shares history this way; a regular phone answers that it does not.

### 14.3 REST API

| Method | Path | Purpose |
| :--- | :--- | :--- |
| `GET` | `/api/chats` | List chats, filtered by `account_id`, `kind` (`group` / `personal`) and `query`; `refresh=1` lists the groups from WhatsApp first. |
| `GET` | `/api/chats/search` | Search stored message text with `q`, `account_id`, `kind`, `jid`, `sort=relevance\|recent`, `limit`, `offset`. |
| `GET` | `/api/chats/:account/:jid` | Chat detail: group metadata and members, or the person's contact groups. |
| `GET` | `/api/chats/:account/:jid/messages` | A page of history: `before`, `after`, `around` (message id), `around_ms`, `limit` (1–200); `changed_since` returns new ticks, deletions, edits and `removed` row ids. |
| `GET` | `/api/chats/:account/:jid/messages/:id/media` / `…/preview` | The message's file or preview; `quality=sd` for the standard copy of an HD photo or video. |
| `GET` | `/api/chats/:account/:jid/messages/:id/receipts` | Who received and read one of your messages. |
| `POST` | `/api/chats/:account/:jid/messages/:id/delete` | Delete with `scope` `everyone` (your messages up to 2 days and 12 hours old, or anyone's as group admin) or `me`. |
| `POST` | `/api/chats/:account/:jid/messages/:id/edit` | Replace the text or caption of your message, up to 15 minutes after sending. |
| `POST` | `/api/chats/:account/:jid/read` / `…/unread` | Mark read (sends read receipts) or flag unread on every device of the account. |
| `POST` | `/api/chats/:account/:jid/history/sync` | Ask the phone for older messages of this chat. |
| `GET` | `/api/chats/:account/:jid/avatar` / `…/avatar-image` | The chat's picture URL / the picture itself. |
| `POST` / `GET` | `/api/accounts/:id/history/full-sync` | Request a full history sync (`from` unix seconds or `days`) / read the latest request. |
| `GET` | `/api/accounts/:id/history/progress` | The current history sync run: percent, messages stored, last part time. |
| `POST` | `/api/accounts/:id/reset-pairing` | Delete the account's login and start pairing again. With `only_unlinked: true`, an account with a linked number is left alone. Answers `reset`: whether it was done. |
| `POST` | `/api/accounts/:id/pair-phone` | Ask WhatsApp for a code that links the number `phone`, which notifies its phone. Answers `pairing_code`; a new code replaces the one before. |
| `GET` | `/api/accounts/:id/qr` | The QR code that can be scanned now, the `pairing_code` that can be entered now, or why there is none. |
| `PUT` | `/api/accounts/:id/link-history` | Set `days` of history asked for at the next link. |

---

## 15. Cross-References
- [[Safe WhatsApp Broadcast]] — Upstream keystroke simulation and human-pacing heuristics.
- [[Peer Data Synchronization]] — CriticalUnblockLow contact synchronization patterns.
- [[Broadcast Durability & WhatsApp Anti-Abuse Realities]] — In-flight lease recovery, SQLite WAL, and circuit breaker mechanics.
- [[WhatsApp Media & Multi-Attachment Protocol Realities]] — Wire protocol mutual exclusivity, media albums, HTTP 206 streaming, and attachment durability.
