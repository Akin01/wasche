//! Wasche: WhatsApp MCP Server & Background Scheduler Sidecar entrypoint.
//!
//! - `wasche` with stdin/stderr attached to a terminal (e.g., double-clicking `wasche.exe`)
//!   runs the daemon interactively with live logs (also saved to `wasche.log`) and opens the
//!   dashboard in the browser. If a daemon is already running, it opens the dashboard and tails
//!   `wasche.log` until Ctrl+C.
//! - `wasche` with piped stdio (MCP clients) serves MCP over stdio as a bridge to the daemon,
//!   starting the daemon in the background when none answers.
//! - `wasche daemon` runs the WhatsApp engines, scheduler and dashboard until stopped.
//! - `wasche stop` asks the running daemon to shut down.

use anyhow::{Context, Result, bail};
use directories::ProjectDirs;
use rmcp::{ServiceExt, transport::stdio};
use std::io::{IsTerminal, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

use wasche::account::AccountManager;
use wasche::archive::Archive;
use wasche::mcp::WascheMcpServer;
use wasche::sidecar::SidecarHandle;
use wasche::web::WebDashboard;

/// How long a bridge waits for the daemon it started to answer (engine and archive start-up).
const DAEMON_START_TIMEOUT: Duration = Duration::from_secs(60);

/// Size at which the daemon log is rotated to `wasche.log.1` when a daemon is started.
const LOG_ROTATE_BYTES: u64 = 10 * 1024 * 1024;

/// How far back from EOF to scan when attaching the log tailer to an existing `wasche.log`.
const TAIL_INITIAL_BYTES: u64 = 8 * 1024;

/// Maximum number of recent lines displayed when attaching to an already-running daemon's log.
const TAIL_INITIAL_LINES: usize = 25;

/// Poll interval used while tailing `wasche.log` for new lines.
const TAIL_POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchMode<'a> {
    Interactive,
    Bridge,
    Daemon,
    Stop,
    Unknown(&'a str),
}

fn select_launch_mode(arg: Option<&str>, interactive: bool) -> LaunchMode<'_> {
    match arg {
        None if interactive => LaunchMode::Interactive,
        None => LaunchMode::Bridge,
        Some("daemon") => LaunchMode::Daemon,
        Some("stop") => LaunchMode::Stop,
        Some(other) => LaunchMode::Unknown(other),
    }
}

fn should_open_browser(env_val: Option<&str>) -> bool {
    !matches!(
        env_val.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// Writes formatted tracing output to both stderr and `wasche.log` in interactive mode.
struct TeeWriter<T: Write> {
    terminal: T,
    file: Arc<Mutex<std::fs::File>>,
}

impl<T: Write> Write for TeeWriter<T> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = self.terminal.write_all(buf);
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = self.terminal.flush();
        if let Ok(mut file) = self.file.lock() {
            let _ = file.flush();
        }
        Ok(())
    }
}

struct TeeMakeWriter {
    file: Arc<Mutex<std::fs::File>>,
}

impl<'a> MakeWriter<'a> for TeeMakeWriter {
    type Writer = TeeWriter<std::io::Stderr>;

    fn make_writer(&'a self) -> Self::Writer {
        TeeWriter {
            terminal: std::io::stderr(),
            file: Arc::clone(&self.file),
        }
    }
}

fn init_tracing(log_file: Option<Arc<Mutex<std::fs::File>>>) {
    let filter = EnvFilter::from_default_env().add_directive(tracing::Level::INFO.into());
    if let Some(file) = log_file {
        // Tracing writes to stderr + log file (never stdout) for safe formatting everywhere.
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(TeeMakeWriter { file })
            .with_ansi(false)
            .init();
    } else {
        // Tracing MUST log to stderr because stdout is dedicated to the MCP stdio protocol.
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .init();
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let web_port = std::env::var("WASCHE_WEB_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(3030);

    let arg = std::env::args().nth(1);
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();

    match select_launch_mode(arg.as_deref(), interactive) {
        LaunchMode::Interactive => run_interactive(web_port).await,
        LaunchMode::Bridge => {
            init_tracing(None);
            run_bridge(web_port).await
        }
        LaunchMode::Daemon => {
            init_tracing(None);
            run_daemon(web_port, false).await
        }
        LaunchMode::Stop => {
            init_tracing(None);
            stop_daemon(web_port)
        }
        LaunchMode::Unknown(other) => {
            init_tracing(None);
            bail!("Unknown command `{other}`. Usage: wasche [daemon | stop]");
        }
    }
}

/// True when a Wasche daemon answers on the dashboard port.
fn daemon_running(port: u16) -> bool {
    let agent: ureq::Agent = ureq::config::Config::builder()
        .timeout_global(Some(Duration::from_millis(500)))
        .build()
        .into();
    agent
        .get(&format!("http://127.0.0.1:{}/api/accounts", port))
        .call()
        .is_ok()
}

/// `WASCHE_DATA_DIR`, else `./data` when it exists, else the platform app-data folder.
fn data_dir() -> PathBuf {
    if let Ok(val) = std::env::var("WASCHE_DATA_DIR") {
        return PathBuf::from(val);
    }
    let local_data = PathBuf::from("./data");
    if local_data.exists() {
        return local_data;
    }
    ProjectDirs::from("com", "wasche", "wasche")
        .map(|dirs| dirs.data_dir().to_path_buf())
        .unwrap_or(local_data)
}

async fn run_bridge(web_port: u16) -> Result<()> {
    if daemon_running(web_port) {
        info!("Wasche daemon found on port {}", web_port);
    } else {
        let data_dir = data_dir();
        let mut child = spawn_daemon(&data_dir)?;
        let log = data_dir.join("wasche.log");
        info!(
            "Started Wasche daemon (pid {}); log: {}",
            child.id(),
            log.display()
        );
        wait_for_daemon(web_port, &mut child, &log)?;
    }

    let service = WascheMcpServer::new_bridge(web_port)
        .serve(stdio())
        .await
        .context("Failed to start MCP bridge server over stdio")?;
    info!("Wasche MCP bridge is forwarding requests to the daemon");
    tokio::select! {
        res = service.waiting() => {
            if let Err(e) = res {
                error!("MCP stdio service encountered error: {}", e);
            }
        }
        _ = tokio::signal::ctrl_c() => {
            info!("Received Ctrl+C interrupt; initiating bridge shutdown...");
        }
    }
    Ok(())
}

/// Creates `data_dir` if needed, rotates `wasche.log` to `wasche.log.1` when it exceeds
/// `LOG_ROTATE_BYTES`, and opens `wasche.log` in append mode.
fn open_log_file(data_dir: &Path) -> Result<(PathBuf, std::fs::File)> {
    std::fs::create_dir_all(data_dir)
        .with_context(|| format!("Failed to create data directory at {:?}", data_dir))?;
    let data_dir = std::path::absolute(data_dir)?;
    let log_path = data_dir.join("wasche.log");
    if std::fs::metadata(&log_path).is_ok_and(|m| m.len() > LOG_ROTATE_BYTES) {
        let _ = std::fs::rename(&log_path, data_dir.join("wasche.log.1"));
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("Failed to open daemon log {:?}", log_path))?;
    Ok((log_path, log))
}

fn maybe_open_browser(url: &str) {
    let env_val = std::env::var("WASCHE_NO_BROWSER").ok();
    if !should_open_browser(env_val.as_deref()) {
        info!("Skipping auto-open of browser (WASCHE_NO_BROWSER is set). Dashboard: {}", url);
        return;
    }
    info!("Opening dashboard in your browser: {}", url);
    if !wasche::open_url(url) {
        warn!("Could not launch a browser automatically. Open {} manually.", url);
    }
}

/// Interactive double-click / terminal entrypoint:
/// - If a daemon already answers on `web_port`, opens the dashboard and tails `wasche.log`.
/// - Otherwise runs the daemon in this terminal with logs tee'd to both stderr and `wasche.log`,
///   and opens the dashboard once the HTTP server is listening.
async fn run_interactive(web_port: u16) -> Result<()> {
    let data_dir = data_dir();
    if daemon_running(web_port) {
        init_tracing(None);
        let url = format!("http://127.0.0.1:{web_port}");
        let log_path = std::path::absolute(data_dir.join("wasche.log"))
            .unwrap_or_else(|_| data_dir.join("wasche.log"));
        info!("Wasche daemon is already running at {}", url);
        info!("Streaming logs from {}", log_path.display());
        info!(
            "Press Ctrl+C to close this viewer (the background daemon keeps running; run `wasche stop` to stop it)."
        );
        maybe_open_browser(&url);
        tail_log_file(&log_path).await;
        return Ok(());
    }

    let (log_path, file) = open_log_file(&data_dir)?;
    init_tracing(Some(Arc::new(Mutex::new(file))));
    info!("Logging to terminal and {}", log_path.display());
    run_daemon(web_port, true).await
}

/// Returns a slice containing at most the last `max_lines` lines from `bytes`.
fn tail_initial_slice(bytes: &[u8], max_lines: usize) -> &[u8] {
    if max_lines == 0 || bytes.is_empty() {
        return &[];
    }
    let trimmed = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let mut lines_seen = 0;
    for (idx, &b) in trimmed.iter().enumerate().rev() {
        if b == b'\n' {
            lines_seen += 1;
            if lines_seen == max_lines {
                return &bytes[idx + 1..];
            }
        }
    }
    bytes
}

/// Reads bytes appended to `path` since `*offset`. If the file shrank (e.g., rotated to
/// `wasche.log.1` or truncated), resets `*offset` to 0 and reads from the beginning.
fn tail_step(path: &Path, offset: &mut u64) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len < *offset {
        *offset = 0;
    }
    if len == *offset {
        return None;
    }
    file.seek(SeekFrom::Start(*offset)).ok()?;
    let mut buf = Vec::with_capacity((len - *offset) as usize);
    let read = file.read_to_end(&mut buf).ok()?;
    if read == 0 {
        return None;
    }
    *offset += read as u64;
    Some(buf)
}

async fn tail_log_file(log_path: &Path) {
    let mut offset = if let Ok(mut file) = std::fs::File::open(log_path)
        && let Ok(meta) = file.metadata()
    {
        let len = meta.len();
        let start = len.saturating_sub(TAIL_INITIAL_BYTES);
        if file.seek(SeekFrom::Start(start)).is_ok() {
            let mut buf = Vec::new();
            if file.read_to_end(&mut buf).is_ok() {
                let slice = tail_initial_slice(&buf, TAIL_INITIAL_LINES);
                let _ = std::io::stderr().write_all(slice);
                let _ = std::io::stderr().flush();
            }
        }
        len
    } else {
        0
    };

    let mut interval = tokio::time::interval(TAIL_POLL_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("Stopped log viewer. Background daemon is still running.");
                break;
            }
            _ = interval.tick() => {
                if let Some(chunk) = tail_step(log_path, &mut offset) {
                    let _ = std::io::stderr().write_all(&chunk);
                    let _ = std::io::stderr().flush();
                }
            }
        }
    }
}

/// Starts `wasche daemon` detached from this process, so it outlives this MCP session and the
/// client that started it. Its stderr is appended to `<data dir>/wasche.log`, rotated to
/// `wasche.log.1` past `LOG_ROTATE_BYTES`. Rotating by size, not per start, keeps bridges that
/// race at a cold start from moving the winning daemon's log aside.
fn spawn_daemon(data_dir: &Path) -> Result<Child> {
    let (log_path, log) = open_log_file(data_dir)?;
    let data_dir = log_path
        .parent()
        .context("Daemon log path has no parent directory")?;

    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("daemon")
        // Pinned so the daemon resolves the same data directory whatever its working directory.
        .env("WASCHE_DATA_DIR", data_dir)
        // A long-lived process holds its working directory open (on Windows it cannot then be
        // renamed or deleted), so the daemon runs in its data directory, not the client's.
        .current_dir(data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    let dist = Path::new("dashboard/dist");
    if std::env::var_os("WASCHE_DIST_DIR").is_none() && dist.exists() {
        cmd.env("WASCHE_DIST_DIR", std::path::absolute(dist)?);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Own process group: the client's Ctrl+C or group kill does not reach the daemon.
        cmd.process_group(0);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const ERROR_ACCESS_DENIED: i32 = 5;

        // Windows children inherit every inheritable handle. The client's stdio pipes are, and
        // a daemon holding them would keep the client from ever seeing this bridge's stdout
        // close.
        windows::disinherit_std_handles();

        // Clients put their servers in a job object that kills them with it; breaking away keeps
        // the daemon alive. A job that forbids breakaway refuses the spawn, so retry inside it.
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED) => {
                cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
            }
            spawned => return spawned.context("Failed to start the Wasche daemon"),
        }
    }

    cmd.spawn().context("Failed to start the Wasche daemon")
}

/// Waits until a daemon answers on the port. Another client's daemon may win the start-up race,
/// in which case ours exits and the winner is used.
fn wait_for_daemon(port: u16, child: &mut Child, log: &Path) -> Result<()> {
    let deadline = Instant::now() + DAEMON_START_TIMEOUT;
    loop {
        if daemon_running(port) {
            return Ok(());
        }
        if let Some(status) = child.try_wait()? {
            if daemon_running(port) {
                return Ok(());
            }
            bail!(
                "Wasche daemon exited during start-up ({}); see {}",
                status,
                log.display()
            );
        }
        if Instant::now() >= deadline {
            bail!(
                "Wasche daemon did not answer on port {} within {}s; see {}",
                port,
                DAEMON_START_TIMEOUT.as_secs(),
                log.display()
            );
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

async fn run_daemon(web_port: u16, open_browser: bool) -> Result<()> {
    info!("Starting Wasche daemon: WhatsApp engines, scheduler and dashboard");
    if daemon_running(web_port) {
        info!("A Wasche daemon already answers on port {}", web_port);
        if open_browser {
            maybe_open_browser(&format!("http://127.0.0.1:{web_port}"));
        }
        return Ok(());
    }
    // Bound before anything opens the session: the port is the single-instance lock, so a
    // daemon that loses a start-up race exits here without touching WhatsApp.
    let listener = WebDashboard::bind(web_port).await?;

    let data_dir = data_dir();
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("Failed to create data directory at {:?}", data_dir))?;

    let archive_path = data_dir.join("archive.db");
    info!("Using data directory: {:?}", data_dir);
    info!("SQLite archive database: {:?}", archive_path);
    info!(
        "WhatsApp session database: {:?}",
        data_dir.join("session.db")
    );

    let archive = Archive::open(&archive_path)
        .with_context(|| format!("Failed to initialize archive at {:?}", archive_path))?;
    let account_manager = AccountManager::init(data_dir.clone(), archive.clone())
        .await
        .with_context(|| "Failed to initialize AccountManager")?;
    let (sidecar_handle, sidecar_worker) =
        SidecarHandle::new(archive.clone(), account_manager.clone());

    let dist_dir = match std::env::var("WASCHE_DIST_DIR") {
        Ok(val) => PathBuf::from(val),
        Err(_) => {
            let relative = PathBuf::from("dashboard/dist");
            let beside_data = data_dir.parent().map(|p| p.join("dashboard/dist"));
            match beside_data {
                Some(candidate) if !relative.exists() && candidate.exists() => candidate,
                _ => relative,
            }
        }
    };
    info!("SolidJS Vite UI distribution directory: {:?}", dist_dir);

    let web_dashboard = Arc::new(WebDashboard::new(
        account_manager.clone(),
        Arc::new(sidecar_handle),
        web_port,
        dist_dir,
    ));
    let shutdown = web_dashboard.shutdown_token();
    web_dashboard.serve(listener)?;

    let cancel_token = tokio_util::sync::CancellationToken::new();
    let worker_token = cancel_token.clone();
    tokio::spawn(async move {
        sidecar_worker.run(worker_token).await;
    });

    info!("Wasche daemon is running at http://127.0.0.1:{}", web_port);
    if open_browser {
        maybe_open_browser(&format!("http://127.0.0.1:{web_port}"));
    }
    tokio::select! {
        _ = shutdown.cancelled() => {}
        _ = tokio::signal::ctrl_c() => {
            info!("Received Ctrl+C interrupt; initiating cooperative shutdown...");
        }
    }

    cancel_token.cancel();
    account_manager.shutdown_all().await;
    let _ = archive.wal_checkpoint();
    info!("Wasche daemon shut down cleanly");
    Ok(())
}

/// `wasche stop`: asks the daemon to shut down and waits until its port closes.
fn stop_daemon(web_port: u16) -> Result<()> {
    let url = format!("http://127.0.0.1:{}/api/daemon/shutdown", web_port);
    if ureq::post(&url).send_empty().is_err() {
        println!("No Wasche daemon is running on port {}", web_port);
        return Ok(());
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    while daemon_running(web_port) {
        if Instant::now() >= deadline {
            bail!(
                "Wasche daemon on port {} is still running after 30s",
                web_port
            );
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    println!("Wasche daemon on port {} stopped", web_port);
    Ok(())
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };

    /// Clears the inherit flag on this process's std handles.
    pub fn disinherit_std_handles() {
        for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: GetStdHandle has no preconditions; SetHandleInformation only changes the
            // flag and fails harmlessly on a null or invalid handle.
            unsafe {
                let handle = GetStdHandle(id);
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_launch_mode_respects_tty_and_subcommands() {
        assert_eq!(select_launch_mode(None, true), LaunchMode::Interactive);
        assert_eq!(select_launch_mode(None, false), LaunchMode::Bridge);
        assert_eq!(
            select_launch_mode(Some("daemon"), true),
            LaunchMode::Daemon
        );
        assert_eq!(
            select_launch_mode(Some("daemon"), false),
            LaunchMode::Daemon
        );
        assert_eq!(select_launch_mode(Some("stop"), true), LaunchMode::Stop);
        assert_eq!(
            select_launch_mode(Some("bogus"), true),
            LaunchMode::Unknown("bogus")
        );
    }

    #[test]
    fn should_open_browser_honors_disable_values() {
        assert!(should_open_browser(None));
        assert!(should_open_browser(Some("")));
        assert!(should_open_browser(Some("0")));
        assert!(should_open_browser(Some("false")));
        assert!(!should_open_browser(Some("1")));
        assert!(!should_open_browser(Some("TRUE")));
        assert!(!should_open_browser(Some(" yes ")));
        assert!(!should_open_browser(Some("on")));
    }

    #[test]
    fn tee_writer_writes_to_both_terminal_and_log_file() {
        let dir = tempfile::tempdir().unwrap();
        let (log_path, file) = open_log_file(dir.path()).unwrap();
        let mut writer = TeeWriter {
            terminal: Vec::<u8>::new(),
            file: Arc::new(Mutex::new(file)),
        };

        writer.write_all(b"hello interactive log\n").unwrap();
        writer.flush().unwrap();

        assert_eq!(writer.terminal, b"hello interactive log\n");
        let saved = std::fs::read(&log_path).unwrap();
        assert_eq!(saved, b"hello interactive log\n");
    }

    #[test]
    fn tail_initial_slice_limits_to_recent_lines() {
        let sample = b"l1\nl2\nl3\nl4\nl5\n";
        assert_eq!(tail_initial_slice(sample, 2), b"l4\nl5\n");
        assert_eq!(tail_initial_slice(sample, 10), sample);
        assert_eq!(tail_initial_slice(b"single", 3), b"single");
        assert_eq!(tail_initial_slice(b"", 3), b"");
    }

    #[test]
    fn tail_step_reads_appends_and_handles_missing_and_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("wasche.log");
        let mut offset = 0;

        assert_eq!(tail_step(&log_path, &mut offset), None);

        std::fs::write(&log_path, b"first line\n").unwrap();
        assert_eq!(
            tail_step(&log_path, &mut offset),
            Some(b"first line\n".to_vec())
        );
        assert_eq!(tail_step(&log_path, &mut offset), None);

        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        f.write_all(b"second line\n").unwrap();
        drop(f);
        assert_eq!(
            tail_step(&log_path, &mut offset),
            Some(b"second line\n".to_vec())
        );

        // Simulate log rotation / truncation to a smaller file.
        std::fs::write(&log_path, b"new\n").unwrap();
        assert_eq!(tail_step(&log_path, &mut offset), Some(b"new\n".to_vec()));
        assert_eq!(offset, 4);
    }

    #[test]
    fn open_log_file_rotates_oversized_log() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("wasche.log");
        let rotated = dir.path().join("wasche.log.1");
        let file = std::fs::File::create(&log_path).unwrap();
        file.set_len(LOG_ROTATE_BYTES + 1).unwrap();
        drop(file);

        let (opened_path, mut new_file) = open_log_file(dir.path()).unwrap();
        assert_eq!(opened_path, std::path::absolute(&log_path).unwrap());
        new_file.write_all(b"fresh\n").unwrap();
        drop(new_file);

        assert!(rotated.exists());
        assert_eq!(std::fs::read(&log_path).unwrap(), b"fresh\n");
    }
}
