# wasche

> Official [Model Context Protocol (MCP)](https://modelcontextprotocol.io) server and background scheduler sidecar for WhatsApp.

[![npm version](https://img.shields.io/npm/v/@akin01/wasche.svg)](https://www.npmjs.com/package/@akin01/wasche)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![MCP](https://img.shields.io/badge/MCP-Compatible-purple.svg)](https://modelcontextprotocol.io)
[![M8ven Score](https://m8ven.ai/badge/mcp/akin01-wasche-14ow30?v=0626be58d33bb37971b8ce32f22a3d2a)](https://m8ven.ai/mcp/akin01-wasche-14ow30?s=readme)

**Wasche** provides an official MCP server and persistent background scheduler sidecar for WhatsApp, implemented natively in Rust. It enables AI agents (Claude, Cursor, Codex, Gemini, etc.) to safely orchestrate multiple WhatsApp phone numbers, query contacts, dispatch media, and execute high-durability broadcast campaigns protected by human behavioral emulation heuristics.

---

## Quick Start (npx)

Run the server directly without manual installation:

```bash
npx @akin01/wasche
```

---

## MCP Client Configuration

### Claude Desktop

Add to your `claude_desktop_config.json`:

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

### Cursor & Codex

Add to your workspace `.mcp.json`:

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

---

## Key Features

- **58 Native MCP Tools**: Full programmatic control across Account Lifecycle (9), Direct Messaging (3), Contacts (5), Contact Groups & Import (9), Broadcast Campaigns (9), Queue & Media Attachments (10), Execution Runs & Logs (3), Dashboard Monitoring (1), and WhatsApp Chats (9).
- **WhatsApp Chats**: Read, search and answer the group and personal chats of every linked number, with read state, deletions and edits; load older history per chat or ask the phone for a full history sync.
- **Contact Groups & CSV/Excel Import**: Segment contacts into named groups, queue a whole group into a campaign, and import `.csv` / `.xlsx` / `.xls` files with international phone normalization; extra columns become `{template}` variables, and `{sender_name}` / `{device_name}` sign each message with its sender.
- **One Shared Daemon**: A background `wasche daemon` owns the WhatsApp connections, scheduler and dashboard; every MCP client process is a thin bridge to it, so agents and sessions share one WhatsApp process and stopping a client never stops campaigns.
- **Multi-Sender Account Pooling & Load Balancing**: Pool multiple WhatsApp numbers into a single campaign (`account_id: "Grlossy, sales"` or `"all"`) with SIM-level typing mutual exclusion.
- **Anti-Ban Pacing Heuristics**: Dynamic typing presence (`Chatstate::Composing`), configurable randomized inter-recipient jitter (e.g. 5–15s or 20–45s), single-flight transaction locks, pre-persisted stanza IDs, and 3-strike circuit breakers.
- **Embedded Web Dashboard (SPA)**: Modern SolidJS v2 + Vite 8 browser interface on `http://127.0.0.1:3030` featuring a Chats page, live progress tracking, auto-opened run logs on re-run, instant campaign search, campaign duplication, multi-account selection popover, and Photo/Video Studios.
- **Persistent Local State**: SQLite storage for device session keys, recipient queues, contacts, and delivery audit metrics.
- **Cross-Platform Prebuilt Binaries**: Automatic native binary resolution for Windows (x64), Linux (x64), and macOS (arm64 & x64).

---

## MCP Tools

Wasche registers **58 MCP tools** in your client: account lifecycle (9), direct messaging (3), contacts (5), contact groups and import (9), broadcast campaigns (9), queue and attachments (10), runs and delivery logs (3), the dashboard (1), and WhatsApp chats (9).

Every tool, with its parameters, is listed in the **[MCP Tools Reference](https://github.com/Akin01/wasche/blob/main/docs/mcp-tools.md)**.

---

## Configuration & Environment Variables

- `WASCHE_DATA_DIR`: Custom path for SQLite databases, accounts, and attachments. Defaults to standard OS user application directory:
  - Windows: `%APPDATA%\wasche\wasche\data`
  - Linux: `~/.local/share/wasche`
  - macOS: `~/Library/Application Support/com.wasche.wasche`
- `RUST_LOG`: Log level filter (`info`, `debug`, `warn`, `trace`).

---

## License

Licensed under the **Apache License, Version 2.0**.
