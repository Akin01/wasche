# Daemon & MCP Clients

Wasche runs as two kinds of process:

- **The daemon** (`wasche daemon`) owns everything stateful: the WhatsApp connections, the campaign scheduler, the SQLite archive and the web dashboard with its REST API.
- **MCP bridges** (`wasche`) are what MCP clients (Claude Desktop, Cursor, Codex, Antigravity, omp, …) launch over stdio. A bridge forwards every tool call to the daemon's REST API and holds no state of its own.

MCP clients start and stop their server processes on their own schedule: some stop a server after a few idle minutes, most stop it when a session or the app closes. Only bridges are affected by that. The daemon keeps running, so the dashboard stays reachable and scheduled campaigns keep sending between agent sessions.

## Commands

| Command | What it does |
| --- | --- |
| `wasche` | MCP server over stdio. Forwards every tool call to the daemon on `WASCHE_WEB_PORT` (default `3030`), starting the daemon first when none answers. |
| `wasche daemon` | Runs the daemon in the foreground until `wasche stop` or Ctrl+C. Exits at once if a daemon already answers on the port. |
| `wasche stop` | Asks the daemon on `WASCHE_WEB_PORT` to shut down (`POST /api/daemon/shutdown`) and waits up to 30 s for the port to close. |

The npm package forwards its arguments, so `npx @akin01/wasche daemon` and `npx @akin01/wasche stop` work the same way.

## Start-up

```mermaid
sequenceDiagram
    participant Client as MCP client
    participant Bridge as wasche (bridge)
    participant Daemon as wasche daemon
    Client->>Bridge: launch over stdio
    Bridge->>Daemon: GET /api/accounts (500 ms timeout)
    alt daemon answers
        Bridge-->>Client: serve MCP, forward tool calls
    else nothing answers
        Bridge->>Daemon: spawn detached "wasche daemon"
        Daemon->>Daemon: bind port, then open archive and sessions
        Bridge->>Daemon: poll until it answers (up to 60 s)
        Bridge-->>Client: serve MCP, forward tool calls
    end
```

A daemon started by a bridge is detached from it:

- it runs in its own process group (Unix) or outside the client's job object (Windows), so the client stopping its server, or killing the server's process tree, does not reach the daemon;
- on Windows the bridge clears the inherit flag on its stdio handles first, so the daemon never holds the client's pipes open;
- it gets `WASCHE_DATA_DIR` set to the bridge's resolved (absolute) data directory, and `WASCHE_DIST_DIR` when `dashboard/dist` exists relative to the bridge;
- its working directory is the data directory, so it never keeps the client's folder in use;
- its log is appended to `wasche.log` in the data directory and moved to `wasche.log.1` once it passes 10 MB. A daemon started with `wasche daemon` from a terminal logs to that terminal instead.

If the daemon exits during start-up, or does not answer within 60 s, the bridge fails to start with an error naming the log file.

## One daemon per port

The daemon binds its port **before** it opens the archive or any WhatsApp session, and the port is its only single-instance lock:

- A second `wasche daemon` on the same port exits: either it sees a daemon answering, or it fails to bind (10 attempts, 300 ms apart, to ride out a socket a restarted daemon left in `TIME_WAIT`).
- Several bridges starting at the same moment with no daemon running may each spawn one. One wins the bind; the others exit without touching WhatsApp, and every bridge uses the winner.
- There is no fallback port. A second daemon on another port would run a second WhatsApp engine on the same `session.db`.

Nothing locks the data directory itself: two daemons on **different** ports with the same `WASCHE_DATA_DIR` would both open the same sessions. Give every client the same port.

## Configuring several MCP clients

Every client should use the same three settings:

| Setting | Why |
| --- | --- |
| Binary (`command`) | The daemon is whichever binary started it. Clients on other builds get that daemon's behaviour, and clients on older builds can bypass the daemon entirely (see below). |
| `WASCHE_DATA_DIR` | The client that starts the daemon decides its data directory. A bridge configured with another directory silently uses the daemon's data instead. |
| `WASCHE_WEB_PORT` | The port is how bridges find the daemon and how daemons exclude each other. |

For example, in `.mcp.json` or `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "wasche": {
      "command": "/opt/wasche/wasche",
      "env": {
        "WASCHE_DATA_DIR": "/home/me/.local/share/wasche",
        "RUST_LOG": "info"
      }
    }
  }
}
```

Codex uses TOML in `~/.codex/config.toml`:

```toml
[mcp_servers.wasche]
command = '/opt/wasche/wasche'

[mcp_servers.wasche.env]
WASCHE_DATA_DIR = "/home/me/.local/share/wasche"
RUST_LOG = "info"
```

## Mixing binaries and versions

Bridges and daemons never compare versions or data directories; a bridge talks to whatever answers on the port.

Releases up to 0.3.0 have no `wasche daemon` command. There, the first `wasche` process an MCP client starts acts as the daemon inside that same process (the "primary"): it runs WhatsApp, the scheduler and the dashboard, and later `wasche` processes bridge to it. The primary lives only as long as its client keeps it running, and it opens the WhatsApp sessions before it binds the port.

| Situation | Behaviour |
| --- | --- |
| Different binary paths, same version | Works. The daemon's own binary is locked while it runs (on Windows it cannot be replaced), so `wasche stop` before rebuilding or updating that file. |
| Newer bridge, older daemon | Tools the older daemon has no REST route for fail with the daemon's not-found error rather than a version hint. |
| Older bridge (with this daemon behaviour), newer daemon | Works for the tools the older bridge knows; it does not list tools added since. |
| 0.3.0 or earlier, a daemon running | It finds the daemon and runs as a bridge to it, with its older tool set. |
| 0.3.0 or earlier, no daemon running | It becomes a primary, on the data directory it resolves for itself (its client's `WASCHE_DATA_DIR`, else `./data` in its working directory, else the platform app-data folder). It stops whenever its client stops the server, and newer bridges started meanwhile use it as their daemon. |
| 0.3.0 or earlier, port already taken | It falls back to ports 3031–3035 and runs a second WhatsApp engine there. |
| `wasche stop` against a 0.3.0-or-earlier primary | Prints "No Wasche daemon is running" even though one is (that release has no shutdown route); stop that process yourself (see [Troubleshooting](#troubleshooting)). |
| Different versions on the same data directory, one at a time | Works. Archive migrations only add tables and columns and skip the ones that already exist, so an older build ignores what a newer one added. |

Until every client runs a release with the daemon behaviour, point all of them at the same binary.

## Stopping, restarting and upgrading

```bash
wasche stop                 # clean shutdown: scheduler stopped, sessions closed, WAL checkpointed
# replace or rebuild the binary
wasche daemon               # or let the next MCP bridge start it
```

Bridges check for the daemon only when they start. After the daemon stops (stopped, upgraded, crashed), tool calls in clients that are already connected fail with `Daemon communication failed` until the client restarts its MCP server; most clients have a reconnect or reload command. A bridge started after that starts a new daemon.

## Troubleshooting

**Dashboard unreachable.** Check what listens on the port and which process owns it:

```powershell
# Windows
Get-NetTCPConnection -LocalPort 3030 -State Listen |
  ForEach-Object { Get-CimInstance Win32_Process -Filter "ProcessId=$($_.OwningProcess)" } |
  Select-Object ProcessId, ParentProcessId, CommandLine
```

```bash
# Linux / macOS
lsof -nP -iTCP:3030 -sTCP:LISTEN
```

- Nothing listens: no daemon runs. Start one with `wasche daemon`, or make any MCP client call a wasche tool. The previous daemon's log is `wasche.log` in the data directory.
- A `wasche … daemon` process listens: the daemon is up; check `wasche.log` for WhatsApp connection errors.
- A `wasche` process **without** `daemon` listens: a 0.3.0-or-earlier primary is serving from inside an MCP client (see the table above). Its data directory may not be yours. Point that client at the current binary, restart the client, and stop the process.

**Bridge fails to start with "daemon exited during start-up".** Read the named `wasche.log`. A daemon that loses a start-up race also logs `Failed to bind dashboard listener`, but then the winner answers and the bridge starts normally; this error means no daemon answered at all, for example because another program holds the port.

**Stray processes.** Bridges are named like the daemon but have no `daemon` argument. Only one process should have `daemon` on its command line per port; every other `wasche` process belongs to an MCP client and exits with it.
