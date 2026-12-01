//! Wasche: WhatsApp MCP Server & Background Scheduler Sidecar entrypoint.
//!
//! - `wasche` serves MCP over stdio as a bridge to the daemon, starting the daemon when none
//!   answers. MCP clients start and stop their servers as they please, so the WhatsApp
//!   connection, scheduler and dashboard never live in a client's process.
//! - `wasche daemon` runs the WhatsApp engines, scheduler and dashboard until stopped.
//! - `wasche stop` asks the running daemon to shut down.

use anyhow::{Context, Result, bail};
use directories::ProjectDirs;
use rmcp::{ServiceExt, transport::stdio};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use wasche::account::AccountManager;
use wasche::archive::Archive;
use wasche::mcp::WascheMcpServer;
use wasche::sidecar::SidecarHandle;
use wasche::web::WebDashboard;

/// How long a bridge waits for the daemon it started to answer (engine and archive start-up).
const DAEMON_START_TIMEOUT: Duration = Duration::from_secs(60);

/// Size at which the daemon log is rotated to `wasche.log.1` when a daemon is started.
const LOG_ROTATE_BYTES: u64 = 10 * 1024 * 1024;

#[tokio::main]
async fn main() -> Result<()> {
    // Tracing MUST log to stderr because stdout is dedicated to the MCP stdio protocol.
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive(tracing::Level::INFO.into()))
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    let web_port = std::env::var("WASCHE_WEB_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(3030);

    match std::env::args().nth(1).as_deref() {
        None => run_bridge(web_port).await,
        Some("daemon") => run_daemon(web_port).await,
        Some("stop") => stop_daemon(web_port),
        Some(other) => bail!("Unknown command `{other}`. Usage: wasche [daemon | stop]"),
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

/// Starts `wasche daemon` detached from this process, so it outlives this MCP session and the
/// client that started it. Its stderr is appended to `<data dir>/wasche.log`, rotated to
/// `wasche.log.1` past `LOG_ROTATE_BYTES`. Rotating by size, not per start, keeps bridges that
/// race at a cold start from moving the winning daemon's log aside.
fn spawn_daemon(data_dir: &Path) -> Result<Child> {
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

    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("daemon")
        // Pinned so the daemon resolves the same data directory whatever its working directory.
        .env("WASCHE_DATA_DIR", &data_dir)
        // A long-lived process holds its working directory open (on Windows it cannot then be
        // renamed or deleted), so the daemon runs in its data directory, not the client's.
        .current_dir(&data_dir)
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

async fn run_daemon(web_port: u16) -> Result<()> {
    info!("Starting Wasche daemon: WhatsApp engines, scheduler and dashboard");
    if daemon_running(web_port) {
        info!("A Wasche daemon already answers on port {}", web_port);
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

    info!("Wasche daemon is running on port {}", web_port);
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
