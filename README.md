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

**Wasche** is a Rust **Model Context Protocol (MCP)** server and background scheduler for WhatsApp. AI agents (Claude, Cursor, Codex, Gemini and others) use it to run several WhatsApp numbers, manage contacts, send messages and media, and run paced broadcast campaigns.

- **48 MCP tools** for accounts, messaging, contacts, contact groups, CSV / Excel import, campaigns, attachments and delivery logs.
- **Multi-account sending**: pool several numbers into one campaign, with one worker per number.
- **Pacing**: typing indicator before each message, a random delay between messages, and a circuit breaker after repeated errors.
- **Shared daemon**: the first process runs the daemon; later MCP sessions forward their calls to it, so agents never fight over ports or the database.
- **Web dashboard** at `http://127.0.0.1:3030`, built into the binary.
- **Local SQLite storage** for session keys, contacts, campaign queues and delivery logs.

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

Data lives in the platform's app data directory (`%APPDATA%\wasche\wasche\data` on Windows, `~/.local/share/wasche` on Linux, `~/Library/Application Support/com.wasche.wasche` on macOS). Set `WASCHE_DATA_DIR` to use another path.

## Documentation

- [MCP Tools Reference](docs/mcp-tools.md): every tool and its parameters
- [Architecture Specification](docs/whatsapp-mcp-scheduler-architecture.md): system diagram, multi-account model, pacing and scheduler internals
- [Development](docs/development.md): build from source and demo data
- [Broadcast Durability & Anti-Abuse Realities](docs/broadcast-durability-and-anti-abuse.md)
- [WhatsApp Media & Multi-Attachment Protocol Realities](docs/whatsapp-media-multi-attachment-realities.md)

## License

Licensed under the **Apache License, Version 2.0**. See [LICENSE](LICENSE) for details.
