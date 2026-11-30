<p align="center">
  <img src="dashboard/public/wasche.png" alt="Wasche Logo" width="160" />
</p>

<h1 align="center">Wasche</h1>

<p align="center">
  <strong>Native WhatsApp Model Context Protocol (MCP) Server, Background Scheduler Sidecar & Multi-Account Engine</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License" /></a>
  <a href="https://github.com/modelcontextprotocol/rust-sdk"><img src="https://img.shields.io/badge/MCP-Official%20Rust%20SDK-purple.svg" alt="Model Context Protocol" /></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/rust-2024%20edition-orange.svg" alt="Rust 2024" /></a>
  <a href="https://solidjs.com"><img src="https://img.shields.io/badge/dashboard-SolidJS%20v2%20%2B%20Vite-emerald.svg" alt="SolidJS v2 + Vite" /></a>
  <a href="https://m8ven.ai/mcp/akin01-wasche-14ow30?s=readme"><img src="https://m8ven.ai/badge/mcp/akin01-wasche-14ow30?v=0626be58d33bb37971b8ce32f22a3d2a" alt="M8ven Score" /></a>
</p>

---

## Overview

**Wasche** is a native Rust-powered **Model Context Protocol (MCP)** server and persistent background scheduler sidecar for WhatsApp. It enables AI agents (Claude, Cursor, Codex, Gemini, etc.) to safely orchestrate multiple WhatsApp phone numbers, query contacts, dispatch interactive media, and execute high-durability broadcast campaigns protected by human behavioral emulation heuristics.

### Key Capabilities

- **48 Native MCP Tools Across 8 Domains**: Full programmatic control over multi-account lifecycles, 1:1 direct messaging, uncompressed document/media attachments, address book contact sync, contact groups and CSV/Excel import, anti-ban campaign automation, recipient queue manipulation, multi-sender account pooling, and historical run auditing.
- **Contact Groups & Spreadsheet Import**: Segment contacts into named groups (`"VIP Clients"`, `"October Leads"`), queue a whole group into a campaign in one call, and import `.csv` / `.xlsx` / `.xls` files with international phone normalization (`+1` to `+999`, optional default country code for local `0…` numbers). Extra spreadsheet columns become per-recipient template variables (`{invoice_no}`), and imported campaign recipients are saved to the contacts archive.
- **Primary Daemon & Lightweight MCP Bridge Architecture**: Zero port or database lock collisions across multiple agent sessions or subagents. The first process initializes the primary daemon; concurrent sessions automatically detect the daemon and bridge commands via HTTP REST.
- **Multi-Sender Account Pooling & Load Balancing**: Pool multiple WhatsApp numbers into a single campaign (`account_id: "Grlossy, sales"` or `"all"`) with parallel workers and strict per-account typing mutual exclusion.
- **Anti-Ban Heuristics**: Proportional typing presence (`Chatstate::Composing`), configurable randomized inter-recipient jitter (e.g. 5–15s or 20–45s), single-flight transaction locks, pre-persisted idempotency stanza IDs, and 3-strike circuit breakers with operator-action auto-quarantine reset.
- **Embedded Web Dashboard (SPA)**: Modern client-side SPA (SolidJS v2 + Vite 8) embedded directly into the binary via `rust-embed` (`http://127.0.0.1:3030`), featuring live delivery log streams, automatic run focus on re-run, instant campaign search, inline jitter editor, and multi-account selection popover.
- **SQLite Durability**: Complete local storage for Noise E2EE session keys, campaign queues, contacts, and delivery audit logs with automatic WAL checkpointing.
---

## Architecture

```mermaid
flowchart TB
    subgraph AgentLayer["1. AI Agent Layer"]
        LLM["AI Agents\n(Claude / Cursor / Codex / Custom)"]
    end

    subgraph MCPLayer["2. MCP Protocol Server (rmcp)"]
        Transport["Transport Layer\n(stdio / JSON-RPC)"]
        Router["Tool Router\n(#[tool_router])"]
        Tools["48 Native MCP Tools\n• Account Lifecycle (9) • Messaging (3)\n• Contacts (5) • Groups & Import (9)\n• Campaigns & Pacing (8) • Queues & Media (10)\n• Runs & Logs (3) • Dashboard (1)"]
        Bridge["Lightweight MCP Bridge\n(Auto-proxies to primary daemon if port 3030 bound)"]
    end

    subgraph CoreEngine["3. Multi-Account Engine & Scheduler Sidecar"]
        Manager["Account Manager\n(Multi-Number Pool & Pairing)"]
        Sidecar["Background Worker Loop\n(Multi-Sender Parallel Dispatch, Jitter, Circuit Breaker)"]
        HTTP["Embedded Web Server (Port 3030/3031)\n(REST API + Live Dashboard SPA)"]
    end
    subgraph StorageLayer["4. Persistent State (SQLite)"]
        DB["archive.db\n(Campaigns, Queues, Delivery Logs)"]
        Sessions["accounts/{id}/session.db\n(E2EE Signal Keys & Device State)"]
    end

    subgraph WhatsAppNet["5. WhatsApp Web Network"]
        WACluster[("WhatsApp Web Servers\n(WebSocket + Noise Protocol)")]
    end

    LLM <-->|stdio JSON-RPC| Transport --> Router --> Tools
    Tools <--> CoreEngine
    CoreEngine <--> StorageLayer
    CoreEngine <-->|TLS WebSocket| WACluster
```

---

## Quick Start

### 1. Using `npx` (No Manual Installation)

Run the server directly through npx:

```bash
npx @akin01/wasche
```

### 2. Configure with MCP Clients

Add Wasche to your MCP client configuration (`claude_desktop_config.json`, Cursor, or `.mcp.json`):

```json
{
  "mcpServers": {
    "wasche": {
      "command": "npx",
      "args": ["-y", "@akin01/wasche"],
      "env": {
        "RUST_LOG": "info"
      }
    }
  }
}
```

### 3. Build from Source

Requirements: **Rust 1.88+ (2024 edition)**, **Node.js 20+**, and **pnpm 9+**.

```bash
# 1. Clone repository
git clone https://github.com/Akin01/wasche.git
cd wasche

# 2. Build web dashboard frontend
cd dashboard
pnpm install
pnpm build
cd ..

# 3. Compile release binary
cargo build --release

# 4. Run Wasche daemon
./target/release/wasche
```

The web dashboard will be available at **`http://127.0.0.1:3030`**.

### 4. Demo Data (Fixtures)

`tests/fixtures/` holds a dummy dataset used by `tests/fixtures_test.rs` and for trying the dashboard:

| File | Contents |
| :--- | :--- |
| `contacts.csv` | 18 contacts in US, UK and Australian formats (`+`, `00`, bare international, local `07700 …`), a `Group` column, a quoted name with a comma, a duplicate, and three bad rows (blank, letters, too short). |
| `contacts.xlsx` | The same rows as a workbook, with digit-only phone numbers stored as Excel numbers. Regenerate with `node scripts/generate-fixtures.js`. |
| `campaign-recipients.csv` | Campaign targets with `Invoice No`, `Amount Due`, `Discount` and `Due Date` columns (template variables `{invoice_no}` and so on) and two bad rows. |

Every number is from a range reserved for fiction (US 202-555-01xx, UK 07700 900xxx, AU 0491 570 xxx). To load the dataset into a throwaway daemon (contacts grouped by their `Group` column, plus one draft campaign that is never started):

```bash
WASCHE_DATA_DIR=/tmp/wasche-demo WASCHE_WEB_PORT=3047 ./target/release/wasche &
node scripts/seed-demo.js http://127.0.0.1:3047
```

Pick United Kingdom (`+44`) as the default country code when importing these files through the dashboard so the local `07700 …` numbers resolve.

---

## MCP Tools

Wasche provides an official [Model Context Protocol (MCP)](https://modelcontextprotocol.io) interface with **48 tools** across 8 categories:

| Category | Tools |
| :--- | ---: |
| Account & Connection Lifecycle | 9 |
| Direct Messaging & Media | 3 |
| Contacts & Address Book | 5 |
| Broadcast Campaigns & Pacing | 8 |
| Campaign Queue, Attachments & Multi-Sender Pooling | 10 |
| Execution Runs & Delivery Logs | 3 |
| Dashboard & Monitoring | 1 |
| Contact Groups & Spreadsheet Import | 9 |

Every tool, with its parameters and behavior, is listed in the **[MCP Tools Reference](docs/mcp-tools.md)**.

---

## Anti-Abuse Threat Model & Pacing Mechanics

Wasche incorporates multi-layer safeguards against automated rate-limiting:

| Anti-Abuse Layer | Detection Vector | Mitigation Mechanism | Implementation Formula |
| :--- | :--- | :--- | :--- |
| **Typing Presence** | Instantaneous stanzas | Proportional Typing Delays | `t_typing = clamp(len(msg) * U(30..50ms), 1.5s, 8.0s)` |
| **Chatstate Emulation** | Zero-presence outbound | `Chatstate::Composing` Stanzas | Sends explicit typing stanzas followed by paused state. |
| **Inter-Message Pacing**| Rigid periodic intervals | Bounded Jitter Delay Window | Uniform random cooldown: `t_wait ~ U(min_delay, max_delay)` (25s–90s default). |
| **Queue Concurrency** | Socket collision | Strict Single-Flight Queue | Mutex-guarded atomic SQLite checkout per sending SIM card. |
| **Content Variance** | Static content hashes | Template Token Interpolation | Dynamic substitution of `{name}`, `{phone}`, and custom variables. |
| **Circuit Breakers** | Consecutive dispatches | 3-Strike Exponential Backoff | Quarantines accounts after consecutive protocol errors to protect reputation. |

---

## Data Storage Locations

Wasche stores persistent data in the platform user application data directory:

- **Windows**: `C:\Users\<User>\AppData\Roaming\wasche\wasche\data\`
- **Linux**: `~/.local/share/wasche/`
- **macOS**: `~/Library/Application Support/com.wasche.wasche/`

Override via environment variable:
```bash
export WASCHE_DATA_DIR="/custom/path/to/data"
```

---

## Technical Documentation

Detailed architectural deep dives and durability models are available in [`docs/`](docs/):

- [MCP Tools Reference](docs/mcp-tools.md)
- [Architecture Specification](docs/whatsapp-mcp-scheduler-architecture.md)
- [Broadcast Durability & Anti-Abuse Realities](docs/broadcast-durability-and-anti-abuse.md)
- [WhatsApp Media & Multi-Attachment Protocol Realities](docs/whatsapp-media-multi-attachment-realities.md)

---

## License

Licensed under the **Apache License, Version 2.0**. See [LICENSE](LICENSE) for details.
