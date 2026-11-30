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

- **48 Native MCP Tools Across 8 Domains**: Full programmatic control over multi-account lifecycles, 1:1 direct messaging, uncompressed document/media attachments, address book contact sync, contact groups and CSV/Excel import, anti-ban campaign automation, recipient queue manipulation, multi-sender account pooling, and historical run auditing. See the [MCP Tools Reference](docs/mcp-tools.md).
- **Contact Groups & Spreadsheet Import**: Segment contacts into named groups (`"VIP Clients"`, `"October Leads"`), queue a whole group into a campaign in one call, and import `.csv` / `.xlsx` / `.xls` files with international phone normalization (`+1` to `+999`, optional default country code for local `0…` numbers). Extra spreadsheet columns become per-recipient template variables (`{invoice_no}`), and imported campaign recipients are saved to the contacts archive.
- **Primary Daemon & Lightweight MCP Bridge Architecture**: Zero port or database lock collisions across multiple agent sessions or subagents. The first process initializes the primary daemon; concurrent sessions automatically detect the daemon and bridge commands via HTTP REST.
- **Multi-Sender Account Pooling & Load Balancing**: Pool multiple WhatsApp numbers into a single campaign (`account_id: "Grlossy, sales"` or `"all"`) with parallel workers and strict per-account typing mutual exclusion.
- **Anti-Ban Heuristics**: Proportional typing presence (`Chatstate::Composing`), configurable randomized inter-recipient jitter (e.g. 5–15s or 20–45s), single-flight transaction locks, pre-persisted idempotency stanza IDs, and 3-strike circuit breakers with operator-action auto-quarantine reset.
- **Embedded Web Dashboard (SPA)**: Modern client-side SPA (SolidJS v2 + Vite 8) embedded directly into the binary via `rust-embed` (`http://127.0.0.1:3030`), featuring live delivery log streams, automatic run focus on re-run, instant campaign search, inline jitter editor, and multi-account selection popover.
- **SQLite Durability**: Complete local storage for Noise E2EE session keys, campaign queues, contacts, and delivery audit logs with automatic WAL checkpointing.

## Quick start

Run it with npx:

```bash
npx @akin01/wasche
```

Or add it to your MCP client (`claude_desktop_config.json`, Cursor, or `.mcp.json`):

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

### Build from source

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

The web dashboard will be available at **`http://127.0.0.1:3030`**. To try it with a dummy dataset, see [Development](docs/development.md#demo-data-fixtures).

### Data location

Data lives in the platform's app data directory (`%APPDATA%\wasche\wasche\data` on Windows, `~/.local/share/wasche` on Linux, `~/Library/Application Support/com.wasche.wasche` on macOS). Set `WASCHE_DATA_DIR` to use another path.

## Documentation

- [MCP Tools Reference](docs/mcp-tools.md): every tool and its parameters
- [Architecture Specification](docs/whatsapp-mcp-scheduler-architecture.md): system diagram, multi-account model, pacing and scheduler internals
- [Development](docs/development.md): demo data fixtures
- [Broadcast Durability & Anti-Abuse Realities](docs/broadcast-durability-and-anti-abuse.md)
- [WhatsApp Media & Multi-Attachment Protocol Realities](docs/whatsapp-media-multi-attachment-realities.md)

## License

Licensed under the **Apache License, Version 2.0**. See [LICENSE](LICENSE) for details.
