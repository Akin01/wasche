//! Embedded HTTP Web Dashboard and REST API for real-time campaign monitoring.

use anyhow::{Result, anyhow};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing::{error, info};

use crate::account::AccountManager;
use crate::archive::{ChatKind, MessageAround, MessageSearchSort, chat_kind};
use crate::sidecar::SidecarHandle;
use crate::whatsapp::{DeleteScope, MediaQuality};

/// ffmpeg filter for standard-quality (non-HD) video trims: the short side is capped at
/// WhatsApp's 480p, keeping the aspect ratio and even dimensions; smaller videos are untouched.
const SD_VIDEO_SCALE: &str =
    "scale='if(lte(iw,ih),min(480,iw),-2)':'if(lte(iw,ih),-2,min(480,ih))'";

#[derive(rust_embed::RustEmbed)]
#[folder = "dashboard/dist/"]
pub struct DashboardAssets;

pub struct WebDashboard {
    account_manager: Arc<AccountManager>,
    sidecar: Arc<SidecarHandle>,
    port: u16,
    dist_dir: PathBuf,
    /// Cancelled by `POST /api/daemon/shutdown` (`wasche stop`).
    shutdown: CancellationToken,
}

impl WebDashboard {
    pub fn new(
        account_manager: Arc<AccountManager>,
        sidecar: Arc<SidecarHandle>,
        port: u16,
        dist_dir: PathBuf,
    ) -> Self {
        Self {
            account_manager,
            sidecar,
            port,
            dist_dir,
            shutdown: CancellationToken::new(),
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Cancelled when a client asks the daemon to stop.
    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    /// Binds the dashboard port. The port is the daemon's single-instance lock, so there is no
    /// fallback port: a second daemon on another port would run a second WhatsApp engine on the
    /// same session. Retries ride out a socket a restarted daemon left in TIME_WAIT.
    pub async fn bind(port: u16) -> Result<TcpListener> {
        let addr = format!("127.0.0.1:{}", port);
        let mut last_err = None;
        for _attempt in 1..=10 {
            match TcpListener::bind(&addr).await {
                Ok(l) => return Ok(l),
                Err(e) => {
                    last_err = Some(e);
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                }
            }
        }
        Err(anyhow!(
            "Failed to bind dashboard listener to {}: {}",
            addr,
            last_err.map(|e| e.to_string()).unwrap_or_default()
        ))
    }

    pub async fn start(self: Arc<Self>) -> Result<u16> {
        let listener = Self::bind(self.port).await?;
        self.serve(listener)
    }

    /// Serves the dashboard and REST API on an already bound listener; returns its port.
    pub fn serve(self: Arc<Self>, listener: TcpListener) -> Result<u16> {
        let actual_port = listener.local_addr()?.port();
        info!(
            "Wasche Web Dashboard is live at http://127.0.0.1:{}",
            actual_port
        );
        let this = Arc::clone(&self);
        tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((mut stream, _)) => {
                        let dashboard = Arc::clone(&this);
                        tokio::spawn(async move {
                            let mut buf = Vec::with_capacity(32 * 1024);
                            let mut temp = [0u8; 16384];
                            let mut header_end = None;
                            let mut content_length = 0usize;

                            loop {
                                let n = match stream.read(&mut temp).await {
                                    Ok(n) if n > 0 => n,
                                    _ => break,
                                };
                                buf.extend_from_slice(&temp[..n]);

                                if header_end.is_none() {
                                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                                    {
                                        let end = pos + 4;
                                        header_end = Some(end);
                                        let header_str = String::from_utf8_lossy(&buf[..end]);
                                        for line in header_str.lines() {
                                            if line
                                                .to_ascii_lowercase()
                                                .starts_with("content-length:")
                                            {
                                                if let Some(val) = line.split(':').nth(1) {
                                                    content_length =
                                                        val.trim().parse::<usize>().unwrap_or(0);
                                                }
                                            }
                                        }
                                    }
                                }

                                if let Some(end) = header_end {
                                    if buf.len() >= end + content_length {
                                        break;
                                    }
                                }

                                if buf.len() > 60 * 1024 * 1024 {
                                    break;
                                }
                            }

                            if buf.is_empty() {
                                return;
                            }

                            let request_str = String::from_utf8_lossy(&buf);
                            let mut lines = request_str.lines();
                            let first_line = match lines.next() {
                                Some(l) => l,
                                None => return,
                            };

                            let parts: Vec<&str> = first_line.split_whitespace().collect();
                            if parts.len() < 2 {
                                return;
                            }

                            let method = parts[0];
                            let uri = parts[1];

                            if method == "OPTIONS" {
                                let header = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nConnection: close\r\n\r\n";
                                let _ = stream.write_all(header.as_bytes()).await;
                                let _ = stream.flush().await;
                                return;
                            }

                            let (status, content_type, body) =
                                dashboard.route_request(method, uri, &request_str).await;

                            let is_media = content_type.starts_with("video/")
                                || content_type.starts_with("audio/");
                            let range_header = if is_media && status.starts_with("200") {
                                request_str
                                    .lines()
                                    .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                                    .and_then(|l| l.split(':').nth(1))
                                    .map(|s| s.trim().to_string())
                            } else {
                                None
                            };

                            if let Some(range_val) = range_header
                                .as_deref()
                                .and_then(|r| r.strip_prefix("bytes="))
                            {
                                let total = body.len();
                                let parts: Vec<&str> = range_val.split('-').collect();
                                let start = parts
                                    .first()
                                    .and_then(|s| s.parse::<usize>().ok())
                                    .unwrap_or(0);
                                let end = parts
                                    .get(1)
                                    .and_then(|s| s.parse::<usize>().ok())
                                    .unwrap_or(total.saturating_sub(1))
                                    .min(total.saturating_sub(1));

                                if start <= end && start < total {
                                    let chunk = &body[start..=end];
                                    let header = format!(
                                        "HTTP/1.1 206 Partial Content\r\nContent-Type: {}\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Range, Authorization\r\nConnection: close\r\n\r\n",
                                        content_type,
                                        start,
                                        end,
                                        total,
                                        chunk.len()
                                    );
                                    let _ = stream.write_all(header.as_bytes()).await;
                                    let _ = stream.write_all(chunk).await;
                                    let _ = stream.flush().await;
                                    return;
                                } else {
                                    let header = format!(
                                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\nAccept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
                                        total
                                    );
                                    let _ = stream.write_all(header.as_bytes()).await;
                                    let _ = stream.flush().await;
                                    return;
                                }
                            }

                            let accept_ranges = if is_media {
                                "Accept-Ranges: bytes\r\n"
                            } else {
                                ""
                            };
                            let header = format!(
                                "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{}Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Range, Authorization\r\nConnection: close\r\n\r\n",
                                status,
                                content_type,
                                body.len(),
                                accept_ranges
                            );

                            let _ = stream.write_all(header.as_bytes()).await;
                            let _ = stream.write_all(&body).await;
                            let _ = stream.flush().await;
                        });
                    }
                    Err(e) => {
                        error!("TCP accept error in WebDashboard: {}", e);
                    }
                }
            }
        });

        Ok(actual_port)
    }

    async fn route_request(
        &self,
        method: &str,
        uri: &str,
        request_str: &str,
    ) -> (&'static str, &'static str, Vec<u8>) {
        let path = uri.split('?').next().unwrap_or("/");
        let clean_path = path.trim_end_matches('/');

        if method == "GET"
            && (clean_path.is_empty()
                || clean_path == "/index.html"
                || clean_path == "/campaign"
                || clean_path == "/devices"
                || clean_path == "/contacts"
                || clean_path == "/chats")
        {
            let index_file = self.dist_dir.join("index.html");
            if index_file.exists() {
                if let Ok(bytes) = std::fs::read(&index_file) {
                    return ("200 OK", "text/html; charset=utf-8", bytes);
                }
            }
            if let Some(file) = DashboardAssets::get("index.html") {
                return ("200 OK", "text/html; charset=utf-8", file.data.to_vec());
            }
            (
                "404 Not Found",
                "text/plain",
                b"Dashboard Not Found".to_vec(),
            )
        } else if method == "GET"
            && (path.starts_with("/assets/")
                || path.starts_with("/_astro/")
                || path.ends_with(".js")
                || path.ends_with(".css")
                || path.ends_with(".svg")
                || path.ends_with(".ico")
                || path.ends_with(".png")
                || path.ends_with(".woff2"))
        {
            let rel_path = path.trim_start_matches('/');
            let file_path = self.dist_dir.join(rel_path);
            let (bytes, content_type) = if file_path.exists() {
                let b = std::fs::read(&file_path).ok();
                (b, get_content_type(path))
            } else if let Some(file) = DashboardAssets::get(rel_path) {
                (Some(file.data.to_vec()), get_content_type(path))
            } else {
                (None, "text/plain")
            };

            if let Some(data) = bytes {
                return ("200 OK", content_type, data);
            }
            ("404 Not Found", "text/plain", b"Asset Not Found".to_vec())
        } else if method == "GET" && path == "/api/accounts" {
            let accounts = self.account_manager.list_accounts().await;
            let json = serde_json::to_vec(&accounts).unwrap_or_else(|_| b"[]".to_vec());
            ("200 OK", "application/json", json)
        } else if method == "POST" && path == "/api/daemon/shutdown" {
            info!("Shutdown requested over the API");
            self.shutdown.cancel();
            (
                "200 OK",
                "application/json",
                b"{\"stopping\":true}".to_vec(),
            )
        } else if method == "POST" && (path == "/api/accounts/add" || path == "/api/accounts") {
            let mut account_id = None;
            let mut phone = None;

            if let Some(query) = uri.split('?').nth(1) {
                for pair in query.split('&') {
                    if pair.starts_with("account_id=") || pair.starts_with("id=") {
                        account_id = pair.split('=').nth(1).map(percent_decode_str);
                    } else if pair.starts_with("phone=") || pair.starts_with("phone_number=") {
                        phone = pair.split('=').nth(1).map(percent_decode_str);
                    }
                }
            }

            if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                    if account_id.is_none() {
                        account_id = val
                            .get("account_id")
                            .or(val.get("id"))
                            .and_then(|t| t.as_str())
                            .map(ToString::to_string);
                    }
                    if phone.is_none() {
                        phone = val
                            .get("phone")
                            .or(val.get("phone_number"))
                            .and_then(|t| t.as_str())
                            .map(ToString::to_string);
                    }
                }
            }

            let link_history_days = match link_history_days_param(request_str) {
                Ok(days) => days,
                Err(response) => return response,
            };
            if let Some(id) = account_id {
                match self
                    .account_manager
                    .add_account(&id, link_history_days)
                    .await
                {
                    Ok(engine) => {
                        let mut pairing_code = None;
                        if let Some(p) = phone {
                            let digits: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
                            if !digits.is_empty() {
                                match engine.pair_with_phone(&digits).await {
                                    Ok(code) => {
                                        pairing_code = Some(code);
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            "Failed to generate pairing code for phone: {}",
                                            e
                                        );
                                    }
                                }
                            }
                        }

                        let res_json = serde_json::json!({
                            "success": true,
                            "account_id": id,
                            "pairing_code": pairing_code
                        });
                        (
                            "200 OK",
                            "application/json",
                            serde_json::to_vec(&res_json).unwrap(),
                        )
                    }
                    Err(e) => (
                        "400 Bad Request",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Missing account_id parameter"}"#.to_vec(),
                )
            }
        } else if method == "POST"
            && path.starts_with("/api/accounts/")
            && path.ends_with("/pair-phone")
        {
            let id_str = path
                .trim_start_matches("/api/accounts/")
                .trim_end_matches("/pair-phone");
            let mut phone = None;
            if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                    phone = val
                        .get("phone")
                        .or(val.get("phone_number"))
                        .and_then(|t| t.as_str())
                        .map(ToString::to_string);
                }
            }
            if let Some(p) = phone {
                let digits: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
                match self.account_manager.get_account(Some(id_str)).await {
                    Ok(engine) => match engine.pair_with_phone(&digits).await {
                        Ok(code) => (
                            "200 OK",
                            "application/json",
                            format!(r#"{{"success":true,"code":"{}"}}"#, code).into_bytes(),
                        ),
                        Err(e) => (
                            "400 Bad Request",
                            "application/json",
                            format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                        ),
                    },
                    Err(e) => (
                        "404 Not Found",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Missing phone parameter"}"#.to_vec(),
                )
            }
        } else if method == "POST"
            && path.starts_with("/api/accounts/")
            && path.ends_with("/rename")
        {
            let old_id = path
                .trim_start_matches("/api/accounts/")
                .trim_end_matches("/rename");
            let new_id = if let Some(query) = uri.split('?').nth(1) {
                query
                    .split('&')
                    .find(|p| p.starts_with("new_id=") || p.starts_with("name="))
                    .and_then(|p| p.split('=').nth(1))
                    .map(percent_decode_str)
            } else {
                None
            }
            .or_else(|| {
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        val.get("new_id")
                            .or(val.get("name"))
                            .and_then(|t| t.as_str())
                            .map(ToString::to_string)
                    } else {
                        None
                    }
                } else {
                    None
                }
            });

            if let Some(nid) = new_id {
                match self.account_manager.rename_account(old_id, &nid).await {
                    Ok(_) => ("200 OK", "application/json", b"{\"success\":true}".to_vec()),
                    Err(e) => (
                        "400 Bad Request",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Missing new_id parameter"}"#.to_vec(),
                )
            }
        } else if method == "POST"
            && path.starts_with("/api/accounts/")
            && path.ends_with("/remove")
        {
            let acc_id = path
                .trim_start_matches("/api/accounts/")
                .trim_end_matches("/remove");
            let acc_id = percent_decode_str(acc_id);
            match self.account_manager.remove_account(&acc_id).await {
                Ok(_) => ("200 OK", "application/json", b"{\"success\":true}".to_vec()),
                Err(e) => (
                    "400 Bad Request",
                    "application/json",
                    format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                ),
            }
        } else if method == "POST"
            && path.starts_with("/api/accounts/")
            && path.ends_with("/reset-pairing")
        {
            let acc_id = path
                .trim_start_matches("/api/accounts/")
                .trim_end_matches("/reset-pairing");
            let link_history_days = match link_history_days_param(request_str) {
                Ok(days) => days,
                Err(response) => return response,
            };
            match self
                .account_manager
                .reset_account_pairing(acc_id, link_history_days)
                .await
            {
                Ok(_) => ("200 OK", "application/json", b"{\"success\":true}".to_vec()),
                Err(e) => (
                    "400 Bad Request",
                    "application/json",
                    format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                ),
            }
        } else if method == "GET" && path.starts_with("/api/accounts/") && path.ends_with("/qr") {
            let acc_id = path
                .trim_start_matches("/api/accounts/")
                .trim_end_matches("/qr");
            let acc_id = percent_decode_str(acc_id);
            match self.account_manager.get_account(Some(&acc_id)).await {
                Ok(engine) => {
                    let qr_opt = engine.get_qr_info().await;
                    let status = engine.get_status().await;
                    let status_str = match &status {
                        crate::whatsapp::ConnectionStatus::Connected { .. } => "Connected",
                        crate::whatsapp::ConnectionStatus::PairingQr { .. } => "Pairing",
                        crate::whatsapp::ConnectionStatus::Connecting => "Connecting",
                        crate::whatsapp::ConnectionStatus::Disconnected => "Disconnected",
                        crate::whatsapp::ConnectionStatus::Failed { .. } => "Failed",
                    };
                    let res = serde_json::json!({
                        "status": status_str,
                        "raw_code": qr_opt.as_ref().map(|q| &q.raw_code),
                        "deep_link": qr_opt.as_ref().map(|q| &q.deep_link),
                        "ascii_qr": qr_opt.as_ref().map(|q| &q.ascii_qr),
                        "svg_qr": qr_opt.as_ref().map(|q| &q.svg_qr),
                        "html_path": qr_opt.as_ref().and_then(|q| q.html_path.as_ref()),
                    });
                    (
                        "200 OK",
                        "application/json",
                        serde_json::to_vec(&res).unwrap_or_default(),
                    )
                }
                Err(e) => (
                    "404 Not Found",
                    "application/json",
                    format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                ),
            }
        } else if method == "POST"
            && path.starts_with("/api/accounts/")
            && (path.ends_with("/set-active") || path.ends_with("/active"))
        {
            let acc_id = if path.ends_with("/set-active") {
                path.trim_start_matches("/api/accounts/")
                    .trim_end_matches("/set-active")
            } else {
                path.trim_start_matches("/api/accounts/")
                    .trim_end_matches("/active")
            };
            let acc_id = percent_decode_str(acc_id);
            match self.account_manager.set_active_account(&acc_id).await {
                Ok(_) => ("200 OK", "application/json", b"{\"success\":true}".to_vec()),
                Err(e) => (
                    "400 Bad Request",
                    "application/json",
                    format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                ),
            }
        } else if path.starts_with("/api/accounts/") && path.ends_with("/link-history") {
            let acc_id = percent_decode_str(
                path.trim_start_matches("/api/accounts/")
                    .trim_end_matches("/link-history"),
            );
            self.link_history_api(method, &acc_id, request_str).await
        } else if path.starts_with("/api/accounts/") && path.ends_with("/history/progress") {
            if method != "GET" {
                return error_response("405 Method Not Allowed", "Method not allowed");
            }
            let acc_id = percent_decode_str(
                path.trim_start_matches("/api/accounts/")
                    .trim_end_matches("/history/progress"),
            );
            match self.account_manager.history_sync_run(&acc_id) {
                Ok(run) => json_response("200 OK", &serde_json::json!({ "progress": run })),
                Err(e) => match chat_error_response(&e) {
                    Some(response) => response,
                    None => error_response("500 Internal Server Error", &e.to_string()),
                },
            }
        } else if path.starts_with("/api/accounts/") && path.ends_with("/history/full-sync") {
            let acc_id = percent_decode_str(
                path.trim_start_matches("/api/accounts/")
                    .trim_end_matches("/history/full-sync"),
            );
            self.full_history_sync_api(method, &acc_id, request_str)
                .await
        } else if path.starts_with("/api/accounts/") && path.ends_with("/profile") {
            let acc_id = percent_decode_str(
                path.trim_start_matches("/api/accounts/")
                    .trim_end_matches("/profile")
                    .trim_matches('/'),
            );
            self.profile_api(method, &acc_id, request_str).await
        } else if path == "/api/chats" || path.starts_with("/api/chats/") {
            self.route_chats(method, uri, path, request_str).await
        } else if path == "/api/contact-groups" || path.starts_with("/api/contact-groups/") {
            self.route_contact_groups(method, path, request_str)
        } else if method == "POST" && path == "/api/contacts/import" {
            self.import_contacts_api(request_str)
        } else if (method == "POST" && path == "/api/contacts/delete")
            || (method == "DELETE" && path == "/api/contacts")
        {
            self.delete_contacts_api(request_str)
        } else if method == "GET" && path == "/api/contacts/accounts" {
            match self.sidecar.archive().contact_counts_by_account() {
                Ok(counts) => {
                    let accounts: Vec<_> = counts
                        .into_iter()
                        .map(|(account_id, contact_count)| {
                            serde_json::json!({ "account_id": account_id, "contact_count": contact_count })
                        })
                        .collect();
                    let json = serde_json::to_vec(&serde_json::json!({ "accounts": accounts }))
                        .unwrap_or_else(|_| b"{}".to_vec());
                    ("200 OK", "application/json", json)
                }
                Err(e) => error_response("500 Internal Server Error", &e.to_string()),
            }
        } else if method == "GET" && path == "/api/contacts" {
            let group_id = match query_param(uri, &["group_id"]) {
                Some(raw) if !raw.trim().is_empty() => match raw.trim().parse::<i64>() {
                    Ok(id) => Some(id),
                    Err(_) => return error_response("400 Bad Request", "Invalid group_id"),
                },
                _ => None,
            };
            let account_id = uri.split('?').nth(1).and_then(|q| {
                q.split('&')
                    .find(|p| p.starts_with("account_id=") || p.starts_with("account="))
                    .and_then(|p| p.split('=').nth(1))
                    .map(percent_decode_str)
            });
            let query = uri.split('?').nth(1).and_then(|q| {
                q.split('&')
                    .find(|p| p.starts_with("query=") || p.starts_with("q="))
                    .and_then(|p| p.split('=').nth(1))
                    .map(percent_decode_str)
            });
            let limit = uri
                .split('?')
                .nth(1)
                .and_then(|q| {
                    q.split('&')
                        .find(|p| p.starts_with("limit="))
                        .and_then(|p| p.split('=').nth(1))
                        .and_then(|s| s.parse::<usize>().ok())
                })
                .unwrap_or(60);
            let offset = uri
                .split('?')
                .nth(1)
                .and_then(|q| {
                    q.split('&')
                        .find(|p| p.starts_with("offset="))
                        .and_then(|p| p.split('=').nth(1))
                        .and_then(|s| s.parse::<usize>().ok())
                })
                .unwrap_or(0);

            let contacts = self
                .sidecar
                .archive()
                .list_contacts(
                    account_id.as_deref(),
                    query.as_deref(),
                    group_id,
                    limit,
                    offset,
                )
                .unwrap_or_default();
            let total = self
                .sidecar
                .archive()
                .get_contacts_count(account_id.as_deref(), query.as_deref(), group_id)
                .unwrap_or(contacts.len());

            let res = serde_json::json!({
                "contacts": contacts,
                "total": total,
                "account_id": account_id.unwrap_or_else(|| "all".to_string())
            });
            let json = serde_json::to_vec(&res).unwrap_or_else(|_| b"{}".to_vec());
            ("200 OK", "application/json", json)
        } else if method == "GET" && path.starts_with("/api/contacts/") && path.ends_with("/avatar")
        {
            let jid = path
                .trim_start_matches("/api/contacts/")
                .trim_end_matches("/avatar");
            let clean_jid = percent_decode_str(jid);
            let avatar = self
                .account_manager
                .get_contact_avatar_url(&clean_jid)
                .await
                .unwrap_or(None);
            let res = serde_json::json!({
                "jid": clean_jid,
                "avatar_url": avatar
            });
            let json = serde_json::to_vec(&res).unwrap_or_else(|_| b"{}".to_vec());
            ("200 OK", "application/json", json)
        } else if method == "GET"
            && path.starts_with("/api/contacts/")
            && path.ends_with("/avatar-image")
        {
            let jid = path
                .trim_start_matches("/api/contacts/")
                .trim_end_matches("/avatar-image");
            let clean_jid = percent_decode_str(jid);
            let avatar = self
                .account_manager
                .get_contact_avatar_url(&clean_jid)
                .await
                .unwrap_or(None);
            if let Some(url) = avatar {
                if let Ok(mut resp) = ureq::get(&url).call() {
                    let mut bytes = Vec::new();
                    if resp.body_mut().as_reader().read_to_end(&mut bytes).is_ok() {
                        return ("200 OK", "image/jpeg", bytes);
                    }
                }
            }
            ("404 Not Found", "text/plain", b"Avatar not found".to_vec())
        } else if (method == "PUT" || method == "PATCH" || method == "POST")
            && path.starts_with("/api/contacts/")
            && !path.ends_with("/avatar")
            && !path.ends_with("/avatar-image")
            && !path.ends_with("/sync")
        {
            let jid_raw = path.trim_start_matches("/api/contacts/");
            let clean_jid = percent_decode_str(jid_raw);
            if clean_jid.is_empty() {
                return (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Contact JID or identifier is required"}"#.to_vec(),
                );
            }
            let name = if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                    val.get("name")
                        .or_else(|| val.get("full_name"))
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string)
                } else {
                    None
                }
            } else {
                None
            };

            let name_str = match name {
                Some(n) => n,
                None => {
                    return (
                        "400 Bad Request",
                        "application/json",
                        br#"{"error":"'name' field is required in request body"}"#.to_vec(),
                    );
                }
            };

            match self
                .sidecar
                .archive()
                .update_contact_name(&clean_jid, &name_str)
            {
                Ok(_) => {
                    let res = serde_json::json!({
                        "success": true,
                        "jid": clean_jid,
                        "name": name_str.trim()
                    });
                    let json = serde_json::to_vec(&res).unwrap_or_else(|_| b"{}".to_vec());
                    ("200 OK", "application/json", json)
                }
                Err(e) => {
                    let res = serde_json::json!({
                        "error": format!("Failed to update contact: {}", e)
                    });
                    let json = serde_json::to_vec(&res).unwrap_or_else(|_| b"{}".to_vec());
                    ("500 Internal Server Error", "application/json", json)
                }
            }
        } else if method == "POST" && path == "/api/contacts/sync" {
            let account_id = uri.split('?').nth(1).and_then(|q| {
                q.split('&')
                    .find(|p| p.starts_with("account_id="))
                    .and_then(|p| p.split('=').nth(1))
                    .map(percent_decode_str)
            });

            let synced_result = if let Some(acc) = &account_id {
                if acc == "all" {
                    self.account_manager.sync_all_contacts().await
                } else {
                    self.account_manager.sync_account_contacts(Some(acc)).await
                }
            } else {
                self.account_manager.sync_all_contacts().await
            };

            match synced_result {
                Ok(count) => {
                    let res = serde_json::json!({ "success": true, "synced": count });
                    (
                        "200 OK",
                        "application/json",
                        serde_json::to_vec(&res).unwrap(),
                    )
                }
                Err(e) => (
                    "500 Internal Error",
                    "application/json",
                    format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                ),
            }
        } else if method == "POST" && path == "/api/messages/send" {
            let (recipient, message, account_id, reply_to_message_id, attachments_list) =
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        let r = val
                            .get("recipient")
                            .or_else(|| val.get("jid"))
                            .or_else(|| val.get("phone"))
                            .or_else(|| val.get("to"))
                            .and_then(|t| t.as_str())
                            .map(ToString::to_string);
                        let m = val
                            .get("message")
                            .or_else(|| val.get("text"))
                            .and_then(|t| t.as_str())
                            .map(ToString::to_string);
                        let a = val
                            .get("account_id")
                            .or_else(|| val.get("account"))
                            .and_then(|t| t.as_str())
                            .map(ToString::to_string);
                        let reply = val
                            .get("reply_to_message_id")
                            .and_then(|t| t.as_str())
                            .map(ToString::to_string);
                        let mut atts = Vec::new();
                        if let Some(arr) = val
                            .get("attachments")
                            .or_else(|| val.get("files"))
                            .and_then(|v| v.as_array())
                        {
                            for item in arr {
                                atts.push(item.clone());
                            }
                        } else if let Some(att) = val.get("attachment").or_else(|| val.get("file"))
                        {
                            if !att.is_null() {
                                atts.push(att.clone());
                            }
                        }
                        (r, m, a, reply, atts)
                    } else {
                        (None, None, None, None, Vec::new())
                    }
                } else {
                    (None, None, None, None, Vec::new())
                };

            let msg_text = message.as_deref().unwrap_or("");
            if let Some(rec) = recipient {
                if !msg_text.trim().is_empty() || !attachments_list.is_empty() {
                    let target_jid = if rec.contains('@') {
                        rec
                    } else if let Some((_, jid)) = crate::pacing::normalize_phone_number(&rec) {
                        jid
                    } else {
                        rec
                    };

                    match self
                        .account_manager
                        .get_account(account_id.as_deref())
                        .await
                    {
                        Ok(engine) => {
                            if !attachments_list.is_empty() {
                                use base64::Engine;
                                let mut last_msg_id = String::new();
                                for (idx, att_val) in attachments_list.iter().enumerate() {
                                    if idx > 0 {
                                        tokio::time::sleep(std::time::Duration::from_millis(600))
                                            .await;
                                    }
                                    let file_name = att_val
                                        .get("file_name")
                                        .or_else(|| att_val.get("fileName"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("attachment");
                                    let b64 = att_val
                                        .get("file_data")
                                        .or_else(|| att_val.get("fileDataB64"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("");
                                    let mime = att_val
                                        .get("mime_type")
                                        .or_else(|| att_val.get("mimeType"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("application/octet-stream");
                                    let send_as = att_val
                                        .get("send_as")
                                        .or_else(|| att_val.get("sendAs"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("media");
                                    let thumb_b64 = att_val
                                        .get("thumbnail_data")
                                        .or_else(|| att_val.get("thumbnailB64"))
                                        .and_then(|v| v.as_str());

                                    let clean_b64 = if let Some(pos) = b64.find(";base64,") {
                                        &b64[pos + 8..]
                                    } else {
                                        b64
                                    };

                                    let data = match base64::prelude::BASE64_STANDARD
                                        .decode(clean_b64)
                                    {
                                        Ok(d) => d,
                                        Err(e) => {
                                            return (
                                                "400 Bad Request",
                                                "application/json",
                                                format!(
                                                    r#"{{"error":"Failed to decode base64 for attachment #{}: {}"}}"#,
                                                    idx + 1,
                                                    e
                                                )
                                                .into_bytes(),
                                            );
                                        }
                                    };

                                    let thumbnail = thumb_b64.and_then(|tb| {
                                        let clean_tb = if let Some(pos) = tb.find(";base64,") {
                                            &tb[pos + 8..]
                                        } else {
                                            tb
                                        };
                                        base64::prelude::BASE64_STANDARD.decode(clean_tb).ok()
                                    });
                                    let as_document = send_as == "document"
                                        || (!mime.starts_with("image/")
                                            && !mime.starts_with("video/"));
                                    let caption = if idx == 0 && !msg_text.trim().is_empty() {
                                        Some(msg_text)
                                    } else {
                                        None
                                    };

                                    match engine
                                        .send_media_with_reply(
                                            &target_jid,
                                            data,
                                            file_name,
                                            mime,
                                            caption,
                                            thumbnail,
                                            as_document,
                                            if idx == 0 {
                                                reply_to_message_id.as_deref()
                                            } else {
                                                None
                                            },
                                        )
                                        .await
                                    {
                                        Ok(msg_id) => {
                                            last_msg_id = msg_id;
                                        }
                                        Err(e) => {
                                            if let Some(resp) = chat_error_response(&e) {
                                                return resp;
                                            }
                                            return (
                                                "500 Internal Error",
                                                "application/json",
                                                serde_json::to_vec(&serde_json::json!({
                                                    "error": format!(
                                                        "Failed to send attachment #{}: {}",
                                                        idx + 1,
                                                        e
                                                    )
                                                }))
                                                .unwrap_or_default(),
                                            );
                                        }
                                    }
                                }

                                if !last_msg_id.is_empty() {
                                    let res = serde_json::json!({
                                        "success": true,
                                        "message_id": last_msg_id,
                                        "total_sent": attachments_list.len()
                                    });
                                    return (
                                        "200 OK",
                                        "application/json",
                                        serde_json::to_vec(&res).unwrap_or_default(),
                                    );
                                }
                            }
                            match engine
                                .send_text_with_reply(
                                    &target_jid,
                                    msg_text,
                                    reply_to_message_id.as_deref(),
                                )
                                .await
                            {
                                Ok(msg_id) => {
                                    let res = serde_json::json!({ "success": true, "message_id": msg_id });
                                    (
                                        "200 OK",
                                        "application/json",
                                        serde_json::to_vec(&res).unwrap(),
                                    )
                                }
                                Err(e) => chat_error_response(&e).unwrap_or_else(|| {
                                    (
                                        "500 Internal Error",
                                        "application/json",
                                        serde_json::to_vec(
                                            &serde_json::json!({ "error": e.to_string() }),
                                        )
                                        .unwrap_or_default(),
                                    )
                                }),
                            }
                        }
                        Err(e) => (
                            "404 Not Found",
                            "application/json",
                            serde_json::to_vec(&serde_json::json!({ "error": e.to_string() }))
                                .unwrap_or_default(),
                        ),
                    }
                } else {
                    (
                        "400 Bad Request",
                        "application/json",
                        br#"{"error":"Message or attachment required"}"#.to_vec(),
                    )
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Missing recipient"}"#.to_vec(),
                )
            }
        } else if method == "POST" && (path == "/api/campaigns/create" || path == "/api/campaigns")
        {
            if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                    let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let template_body = val
                        .get("template_body")
                        .or_else(|| val.get("template"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("Hello {name}");

                    let account_id =
                        if let Some(arr) = val.get("accounts").and_then(|v| v.as_array()) {
                            let list: Vec<String> = arr
                                .iter()
                                .filter_map(|v| v.as_str().map(ToString::to_string))
                                .collect();
                            if list.is_empty() {
                                "default".to_string()
                            } else {
                                list.join(", ")
                            }
                        } else {
                            val.get("account_id")
                                .or_else(|| val.get("account"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("default")
                                .to_string()
                        };

                    let min_delay = val
                        .get("min_delay_secs")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32)
                        .unwrap_or(20);
                    let max_delay = val
                        .get("max_delay_secs")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32)
                        .unwrap_or(45);

                    let now = now_secs();
                    match self.sidecar.archive().create_campaign(
                        &account_id,
                        name,
                        template_body,
                        None,
                        min_delay,
                        max_delay,
                        None,
                        now,
                    ) {
                        Ok(id) => {
                            // Process initial attachments if passed
                            let mut current_atts = Vec::new();
                            if let Some(arr) = val
                                .get("files")
                                .or_else(|| val.get("attachments"))
                                .and_then(|v| v.as_array())
                            {
                                use base64::Engine;
                                let att_dir = self
                                    .account_manager
                                    .base_data_dir()
                                    .join("attachments")
                                    .join(id.to_string());
                                let _ = std::fs::create_dir_all(&att_dir);

                                for file_obj in arr {
                                    let file_name = file_obj
                                        .get("file_name")
                                        .or_else(|| file_obj.get("fileName"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("attachment.bin");
                                    let b64 = file_obj
                                        .get("file_data")
                                        .or_else(|| file_obj.get("fileDataB64"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("");
                                    let mime_type = file_obj
                                        .get("mime_type")
                                        .or_else(|| file_obj.get("mimeType"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("application/octet-stream");
                                    let send_as = file_obj
                                        .get("send_as")
                                        .or_else(|| file_obj.get("sendAs"))
                                        .and_then(|v| v.as_str())
                                        .map(ToString::to_string);
                                    let thumb_b64 = file_obj
                                        .get("thumbnail_data")
                                        .or_else(|| file_obj.get("thumbnailB64"))
                                        .and_then(|v| v.as_str());

                                    if let Ok(bytes) = base64::prelude::BASE64_STANDARD.decode(b64)
                                    {
                                        let file_path = att_dir.join(file_name);
                                        if std::fs::write(&file_path, &bytes).is_ok() {
                                            let mut thumbnail_path = None;
                                            if let Some(tb) = thumb_b64 {
                                                if let Ok(tb_bytes) =
                                                    base64::prelude::BASE64_STANDARD.decode(tb)
                                                {
                                                    let thumb_path =
                                                        file_path.with_extension("thumb.jpg");
                                                    if std::fs::write(&thumb_path, &tb_bytes)
                                                        .is_ok()
                                                    {
                                                        thumbnail_path = Some(
                                                            thumb_path
                                                                .to_string_lossy()
                                                                .to_string(),
                                                        );
                                                    }
                                                }
                                            }
                                            current_atts.push(crate::archive::CampaignAttachment {
                                                file_name: file_name.to_string(),
                                                file_path: file_path.to_string_lossy().to_string(),
                                                mime_type: mime_type.to_string(),
                                                file_size: bytes.len() as u64,
                                                thumbnail_path,
                                                send_as,
                                            });
                                        }
                                    }
                                }
                            }

                            if !current_atts.is_empty() {
                                let json_str =
                                    serde_json::to_string(&current_atts).unwrap_or_default();
                                let _ = self
                                    .sidecar
                                    .update_campaign_attachment(id, Some(&json_str))
                                    .await;
                            }

                            let res = serde_json::json!({
                                "success": true,
                                "id": id,
                                "campaign_id": id,
                                "name": name,
                                "account_id": account_id
                            });
                            return (
                                "200 OK",
                                "application/json",
                                serde_json::to_vec(&res).unwrap_or_default(),
                            );
                        }
                        Err(e) => {
                            return (
                                "500 Internal Error",
                                "application/json",
                                format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                            );
                        }
                    }
                }
            }
            (
                "400 Bad Request",
                "application/json",
                br#"{"error":"Invalid payload"}"#.to_vec(),
            )
        } else if method == "GET" && path == "/api/campaigns" {
            match self.sidecar.archive().list_campaigns(None, None) {
                Ok(campaigns) => {
                    let json = serde_json::to_vec(&campaigns).unwrap_or_else(|_| b"[]".to_vec());
                    ("200 OK", "application/json", json)
                }
                Err(e) => (
                    "500 Internal Error",
                    "application/json",
                    format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                ),
            }
        } else if method == "GET" && path.starts_with("/api/campaigns/") && path.ends_with("/runs")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/runs");
            if let Ok(id) = id_str.parse::<i64>() {
                match self.sidecar.archive().list_runs_for_campaign(id) {
                    Ok(runs) => {
                        let json = serde_json::to_vec(&runs).unwrap_or_else(|_| b"[]".to_vec());
                        ("200 OK", "application/json", json)
                    }
                    Err(e) => (
                        "500 Internal Error",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "GET"
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/logs")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/logs");
            if let Ok(campaign_id) = id_str.parse::<i64>() {
                let query = query_param(uri, &["query", "q"]);
                let status = query_param(uri, &["status"]);
                let limit = query_param(uri, &["limit"])
                    .and_then(|p| p.parse::<usize>().ok())
                    .unwrap_or(200);
                match self.sidecar.archive().list_logs_for_campaign(
                    campaign_id,
                    query.as_deref(),
                    status.as_deref(),
                    limit,
                ) {
                    Ok(logs) => {
                        let json = serde_json::to_vec(&logs).unwrap_or_else(|_| b"[]".to_vec());
                        ("200 OK", "application/json", json)
                    }
                    Err(e) => (
                        "500 Internal Error",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "GET" && path.starts_with("/api/runs/") && path.ends_with("/logs") {
            let id_str = path
                .trim_start_matches("/api/runs/")
                .trim_end_matches("/logs");
            if let Ok(run_id) = id_str.parse::<i64>() {
                let query = uri.split('?').nth(1).and_then(|q| {
                    q.split('&')
                        .find(|p| p.starts_with("query=") || p.starts_with("q="))
                        .and_then(|p| p.split('=').nth(1))
                        .map(percent_decode_str)
                });
                let status = uri.split('?').nth(1).and_then(|q| {
                    q.split('&')
                        .find(|p| p.starts_with("status="))
                        .and_then(|p| p.split('=').nth(1))
                        .map(percent_decode_str)
                });
                let limit = uri
                    .split('?')
                    .nth(1)
                    .and_then(|q| {
                        q.split('&')
                            .find(|p| p.starts_with("limit="))
                            .and_then(|p| p.split('=').nth(1))
                            .and_then(|p| p.parse::<usize>().ok())
                    })
                    .unwrap_or(200);

                match self.sidecar.archive().list_logs_for_run(
                    run_id,
                    query.as_deref(),
                    status.as_deref(),
                    limit,
                ) {
                    Ok(logs) => {
                        let json = serde_json::to_vec(&logs).unwrap_or_else(|_| b"[]".to_vec());
                        ("200 OK", "application/json", json)
                    }
                    Err(e) => (
                        "500 Internal Error",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "GET"
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/custom-fields")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/custom-fields");
            match id_str.parse::<i64>() {
                Ok(id) => self.campaign_custom_fields_api(id),
                Err(_) => error_response("400 Bad Request", "Invalid ID"),
            }
        } else if method == "POST"
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/duplicate")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/duplicate");
            match id_str.parse::<i64>() {
                Ok(id) => self.duplicate_campaign_api(id, request_str).await,
                Err(_) => error_response("400 Bad Request", "Invalid ID"),
            }
        } else if method == "GET"
            && path.starts_with("/api/campaigns/")
            && !path.trim_start_matches("/api/campaigns/").contains('/')
        {
            let id_str = path.trim_start_matches("/api/campaigns/");
            if let Ok(id) = id_str.parse::<i64>() {
                match self.sidecar.get_campaign_status(id).await {
                    Ok(details) => {
                        let json = serde_json::to_vec(&details).unwrap_or_else(|_| b"{}".to_vec());
                        ("200 OK", "application/json", json)
                    }
                    Err(e) => (
                        "404 Not Found",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if (method == "POST" || method == "PUT")
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/template")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/template");
            if let Ok(id) = id_str.parse::<i64>() {
                let template_text = if let Some(query) = uri.split('?').nth(1) {
                    query
                        .split('&')
                        .find(|pair| {
                            pair.starts_with("template=") || pair.starts_with("template_body=")
                        })
                        .and_then(|pair| {
                            pair.strip_prefix("template=")
                                .or_else(|| pair.strip_prefix("template_body="))
                        })
                        .map(percent_decode_str)
                } else {
                    None
                }
                .or_else(|| {
                    if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                            val.get("template")
                                .or_else(|| val.get("template_body"))
                                .and_then(|t| t.as_str())
                                .map(ToString::to_string)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                });

                if let Some(tpl) = template_text {
                    match self.sidecar.update_campaign_template(id, &tpl).await {
                        Ok(_) => ("200 OK", "application/json", b"{\"success\":true}".to_vec()),
                        Err(e) => (
                            "400 Bad Request",
                            "application/json",
                            format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                        ),
                    }
                } else {
                    (
                        "400 Bad Request",
                        "application/json",
                        br#"{"error":"Missing template parameter"}"#.to_vec(),
                    )
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if (method == "POST" || method == "PUT")
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/rename")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/rename");
            if let Ok(id) = id_str.parse::<i64>() {
                let name = if let Some(query) = uri.split('?').nth(1) {
                    query
                        .split('&')
                        .find(|pair| pair.starts_with("name="))
                        .and_then(|pair| pair.strip_prefix("name="))
                        .map(percent_decode_str)
                } else {
                    None
                }
                .or_else(|| {
                    if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                            val.get("name")
                                .and_then(|t| t.as_str())
                                .map(ToString::to_string)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                });

                if let Some(n) = name {
                    match self.sidecar.rename_campaign(id, &n).await {
                        Ok(_) => ("200 OK", "application/json", b"{\"success\":true}".to_vec()),
                        Err(e) => (
                            "400 Bad Request",
                            "application/json",
                            format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                        ),
                    }
                } else {
                    (
                        "400 Bad Request",
                        "application/json",
                        br#"{"error":"Missing name parameter"}"#.to_vec(),
                    )
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if (method == "POST" || method == "PUT")
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/delay-range")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/delay-range");
            if let Ok(id) = id_str.parse::<i64>() {
                let mut min_delay = None;
                let mut max_delay = None;
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        min_delay = val
                            .get("min_delay_secs")
                            .or_else(|| val.get("min"))
                            .and_then(|v| v.as_u64())
                            .map(|n| n as u32);
                        max_delay = val
                            .get("max_delay_secs")
                            .or_else(|| val.get("max"))
                            .and_then(|v| v.as_u64())
                            .map(|n| n as u32);
                    }
                }
                if min_delay.is_none() || max_delay.is_none() {
                    if let Some(query) = uri.split('?').nth(1) {
                        for pair in query.split('&') {
                            if pair.starts_with("min=") || pair.starts_with("min_delay_secs=") {
                                min_delay =
                                    pair.split('=').nth(1).and_then(|v| v.parse::<u32>().ok());
                            } else if pair.starts_with("max=")
                                || pair.starts_with("max_delay_secs=")
                            {
                                max_delay =
                                    pair.split('=').nth(1).and_then(|v| v.parse::<u32>().ok());
                            }
                        }
                    }
                }
                match (min_delay, max_delay) {
                    (Some(min), Some(max)) => {
                        if min > max {
                            (
                                "400 Bad Request",
                                "application/json",
                                br#"{"error":"min_delay_secs cannot exceed max_delay_secs"}"#
                                    .to_vec(),
                            )
                        } else {
                            match self.sidecar.update_campaign_delay_range(id, min, max).await {
                                Ok(_) => {
                                    ("200 OK", "application/json", b"{\"success\":true}".to_vec())
                                }
                                Err(e) => (
                                    "400 Bad Request",
                                    "application/json",
                                    format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                                ),
                            }
                        }
                    }
                    _ => (
                        "400 Bad Request",
                        "application/json",
                        br#"{"error":"Missing min_delay_secs or max_delay_secs"}"#.to_vec(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if (method == "POST" || method == "PUT")
            && path.starts_with("/api/campaigns/")
            && (path.ends_with("/senders/add") || path.ends_with("/senders/remove"))
        {
            let is_add = path.ends_with("/senders/add");
            let id_str = if is_add {
                path.trim_start_matches("/api/campaigns/")
                    .trim_end_matches("/senders/add")
            } else {
                path.trim_start_matches("/api/campaigns/")
                    .trim_end_matches("/senders/remove")
            };
            if let Ok(id) = id_str.parse::<i64>() {
                let mut account_id = None;
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        account_id = val
                            .get("account_id")
                            .or_else(|| val.get("account"))
                            .and_then(|v| v.as_str())
                            .map(ToString::to_string);
                    }
                }
                if account_id.is_none() {
                    if let Some(query) = uri.split('?').nth(1) {
                        for pair in query.split('&') {
                            if pair.starts_with("account_id=") || pair.starts_with("account=") {
                                account_id = pair.split('=').nth(1).map(percent_decode_str);
                            }
                        }
                    }
                }
                if let Some(acc) = account_id {
                    let result = if is_add {
                        self.sidecar.add_campaign_sender(id, &acc).await
                    } else {
                        self.sidecar.remove_campaign_sender(id, &acc).await
                    };
                    match result {
                        Ok(pool) => (
                            "200 OK",
                            "application/json",
                            format!(r#"{{"success":true,"account_id":"{}"}}"#, pool).into_bytes(),
                        ),
                        Err(e) => {
                            let err_msg = e.to_string();
                            let status = if err_msg.contains("currently active in campaign") {
                                "409 Conflict"
                            } else {
                                "400 Bad Request"
                            };
                            let body = serde_json::to_vec(&serde_json::json!({ "error": err_msg }))
                                .unwrap_or_default();
                            (status, "application/json", body)
                        }
                    }
                } else {
                    (
                        "400 Bad Request",
                        "application/json",
                        br#"{"error":"Missing account_id parameter"}"#.to_vec(),
                    )
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "GET"
            && path.starts_with("/api/campaigns/")
            && (path.ends_with("/attachments/file") || path.ends_with("/attachment/file"))
        {
            let id_opt = path.split('/').nth(3).and_then(|s| s.parse::<i64>().ok());
            if let Some(id) = id_opt {
                if let Ok(Some(campaign)) = self.sidecar.archive().get_campaign(id) {
                    let attachments = crate::archive::parse_campaign_attachments(
                        campaign.attachment_path.as_deref(),
                    );
                    let req_name = uri.split('?').nth(1).and_then(|q| {
                        q.split('&')
                            .find(|p| p.starts_with("name=") || p.starts_with("file="))
                            .and_then(|p| p.split('=').nth(1))
                            .map(percent_decode_str)
                    });
                    let target_att = req_name
                        .as_deref()
                        .and_then(|n| attachments.iter().find(|a| a.file_name == n))
                        .or_else(|| attachments.first());

                    if let Some(att) = target_att {
                        let p = Path::new(&att.file_path);
                        if let Ok(bytes) = std::fs::read(p) {
                            let ext = p
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("")
                                .to_lowercase();
                            let mime = match ext.as_str() {
                                "jpg" | "jpeg" => "image/jpeg",
                                "png" => "image/png",
                                "webp" => "image/webp",
                                "gif" => "image/gif",
                                "mp4" => "video/mp4",
                                "mov" => "video/quicktime",
                                "webm" => "video/webm",
                                "pdf" => "application/pdf",
                                "doc" => "application/msword",
                                "docx" => {
                                    "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                                }
                                "xls" => "application/vnd.ms-excel",
                                "xlsx" => {
                                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                                }
                                "txt" => "text/plain; charset=utf-8",
                                "csv" => "text/csv; charset=utf-8",
                                _ => "application/octet-stream",
                            };
                            return ("200 OK", mime, bytes);
                        }
                    }
                }
            }
            ("404 Not Found", "text/plain", b"File Not Found".to_vec())
        } else if method == "GET"
            && path.starts_with("/api/campaigns/")
            && (path.ends_with("/attachments/thumbnail") || path.ends_with("/attachment/thumbnail"))
        {
            let id_opt = path.split('/').nth(3).and_then(|s| s.parse::<i64>().ok());
            if let Some(id) = id_opt {
                if let Ok(Some(campaign)) = self.sidecar.archive().get_campaign(id) {
                    let attachments = crate::archive::parse_campaign_attachments(
                        campaign.attachment_path.as_deref(),
                    );
                    let req_name = uri.split('?').nth(1).and_then(|q| {
                        q.split('&')
                            .find(|p| p.starts_with("name=") || p.starts_with("file="))
                            .and_then(|p| p.split('=').nth(1))
                            .map(percent_decode_str)
                    });
                    let target_att = req_name
                        .as_deref()
                        .and_then(|n| attachments.iter().find(|a| a.file_name == n))
                        .or_else(|| attachments.first());

                    if let Some(att) = target_att {
                        if let Some(ref thumb_path) = att.thumbnail_path {
                            let p = Path::new(thumb_path);
                            if let Ok(bytes) = std::fs::read(p) {
                                return ("200 OK", "image/jpeg", bytes);
                            }
                        }
                    }
                }
            }
            (
                "404 Not Found",
                "text/plain",
                b"Thumbnail Not Found".to_vec(),
            )
        } else if method == "GET"
            && path.starts_with("/api/campaigns/")
            && (path.ends_with("/attachments") || path.ends_with("/attachment"))
        {
            let id_opt = path.split('/').nth(3).and_then(|s| s.parse::<i64>().ok());
            if let Some(id) = id_opt {
                if let Ok(Some(campaign)) = self.sidecar.archive().get_campaign(id) {
                    let attachments = crate::archive::parse_campaign_attachments(
                        campaign.attachment_path.as_deref(),
                    );
                    let json_items: Vec<serde_json::Value> = attachments
                        .iter()
                        .map(|a| {
                            serde_json::json!({
                                "file_name": a.file_name,
                                "file_size": a.file_size,
                                "mime_type": a.mime_type,
                                "send_as": a.send_as.as_deref().unwrap_or(if a.mime_type.starts_with("image/") || a.mime_type.starts_with("video/") { "media" } else { "document" }),
                                "url": format!("/api/campaigns/{}/attachments/file?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()),
                                "thumbnail_url": if a.thumbnail_path.is_some() {
                                    Some(format!("/api/campaigns/{}/attachments/thumbnail?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()))
                                } else {
                                    None
                                }
                            })
                        })
                        .collect();

                    let res = serde_json::json!({
                        "attachments": json_items,
                        "attachment": json_items.first()
                    });
                    return (
                        "200 OK",
                        "application/json",
                        serde_json::to_vec(&res).unwrap_or_default(),
                    );
                }
                let res = serde_json::json!({ "attachments": [], "attachment": null });
                return (
                    "200 OK",
                    "application/json",
                    serde_json::to_vec(&res).unwrap_or_default(),
                );
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "POST"
            && path.starts_with("/api/campaigns/")
            && (path.ends_with("/attachments") || path.ends_with("/attachment"))
        {
            let id_opt = path.split('/').nth(3).and_then(|s| s.parse::<i64>().ok());
            if let Some(id) = id_opt {
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        let att_dir = self
                            .account_manager
                            .base_data_dir()
                            .join("attachments")
                            .join(id.to_string());
                        let _ = std::fs::create_dir_all(&att_dir);

                        let current_camp = self.sidecar.archive().get_campaign(id).ok().flatten();
                        let mut current_atts = crate::archive::parse_campaign_attachments(
                            current_camp
                                .as_ref()
                                .and_then(|c| c.attachment_path.as_deref()),
                        );

                        let mut files_to_process = Vec::new();
                        if let Some(arr) = val.get("files").and_then(|v| v.as_array()) {
                            for item in arr {
                                files_to_process.push(item);
                            }
                        } else {
                            files_to_process.push(&val);
                        }

                        use base64::Engine;
                        for file_obj in files_to_process {
                            let file_name = file_obj
                                .get("file_name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("attachment.bin");
                            let file_data_b64 = file_obj
                                .get("file_data")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let mime_type = file_obj
                                .get("mime_type")
                                .and_then(|v| v.as_str())
                                .unwrap_or("application/octet-stream");
                            let thumb_b64 = file_obj.get("thumbnail_data").and_then(|v| v.as_str());

                            if let Ok(bytes) =
                                base64::prelude::BASE64_STANDARD.decode(file_data_b64)
                            {
                                let file_path = att_dir.join(file_name);
                                if std::fs::write(&file_path, &bytes).is_ok() {
                                    let mut thumbnail_path = None;
                                    if let Some(tb) = thumb_b64 {
                                        if let Ok(tb_bytes) =
                                            base64::prelude::BASE64_STANDARD.decode(tb)
                                        {
                                            let thumb_path = file_path.with_extension("thumb.jpg");
                                            if std::fs::write(&thumb_path, &tb_bytes).is_ok() {
                                                thumbnail_path =
                                                    Some(thumb_path.to_string_lossy().to_string());
                                            }
                                        }
                                    }

                                    current_atts.retain(|a| a.file_name != file_name);
                                    let send_as = file_obj
                                        .get("send_as")
                                        .and_then(|v| v.as_str())
                                        .map(ToString::to_string);

                                    current_atts.retain(|a| a.file_name != file_name);
                                    current_atts.push(crate::archive::CampaignAttachment {
                                        file_name: file_name.to_string(),
                                        file_path: file_path.to_string_lossy().to_string(),
                                        mime_type: mime_type.to_string(),
                                        file_size: bytes.len() as u64,
                                        thumbnail_path,
                                        send_as,
                                    });
                                }
                            }
                        }

                        let json_str = serde_json::to_string(&current_atts).unwrap_or_default();
                        let _ = self
                            .sidecar
                            .update_campaign_attachment(id, Some(&json_str))
                            .await;

                        let json_items: Vec<serde_json::Value> = current_atts
                            .iter()
                            .map(|a| {
                                serde_json::json!({
                                    "file_name": a.file_name,
                                    "file_size": a.file_size,
                                    "mime_type": a.mime_type,
                                    "send_as": a.send_as.as_deref().unwrap_or(if a.mime_type.starts_with("image/") || a.mime_type.starts_with("video/") { "media" } else { "document" }),
                                    "url": format!("/api/campaigns/{}/attachments/file?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()),
                                    "thumbnail_url": if a.thumbnail_path.is_some() {
                                        Some(format!("/api/campaigns/{}/attachments/thumbnail?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()))
                                    } else {
                                        None
                                    }
                                })
                            })
                            .collect();

                        let res = serde_json::json!({
                            "success": true,
                            "attachments": json_items
                        });
                        return (
                            "200 OK",
                            "application/json",
                            serde_json::to_vec(&res).unwrap_or_default(),
                        );
                    }
                }
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Failed to upload attachments"}"#.to_vec(),
                )
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "POST"
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/attachments/mode")
        {
            let id_opt = path.split('/').nth(3).and_then(|s| s.parse::<i64>().ok());
            if let Some(id) = id_opt {
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        let file_name = val.get("file_name").and_then(|v| v.as_str()).unwrap_or("");
                        let send_as = val
                            .get("send_as")
                            .and_then(|v| v.as_str())
                            .unwrap_or("media");

                        let current_camp = self.sidecar.archive().get_campaign(id).ok().flatten();
                        let mut current_atts = crate::archive::parse_campaign_attachments(
                            current_camp
                                .as_ref()
                                .and_then(|c| c.attachment_path.as_deref()),
                        );

                        if let Some(pos) =
                            current_atts.iter().position(|a| a.file_name == file_name)
                        {
                            current_atts[pos].send_as = Some(send_as.to_string());
                            let json_str = serde_json::to_string(&current_atts).unwrap_or_default();
                            let _ = self
                                .sidecar
                                .update_campaign_attachment(id, Some(&json_str))
                                .await;

                            let json_items: Vec<serde_json::Value> = current_atts
                                .iter()
                                .map(|a| {
                                    serde_json::json!({
                                        "file_name": a.file_name,
                                        "file_size": a.file_size,
                                        "mime_type": a.mime_type,
                                        "send_as": a.send_as.as_deref().unwrap_or(if a.mime_type.starts_with("image/") || a.mime_type.starts_with("video/") { "media" } else { "document" }),
                                        "url": format!("/api/campaigns/{}/attachments/file?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()),
                                        "thumbnail_url": if a.thumbnail_path.is_some() {
                                            Some(format!("/api/campaigns/{}/attachments/thumbnail?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()))
                                        } else {
                                            None
                                        }
                                    })
                                })
                                .collect();

                            let res = serde_json::json!({
                                "success": true,
                                "attachments": json_items
                            });
                            return (
                                "200 OK",
                                "application/json",
                                serde_json::to_vec(&res).unwrap_or_default(),
                            );
                        }
                    }
                }
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Failed to update mode"}"#.to_vec(),
                )
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "POST"
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/attachments/trim-video")
        {
            let id_opt = path.split('/').nth(3).and_then(|s| s.parse::<i64>().ok());
            if let Some(id) = id_opt {
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        let file_name = val.get("file_name").and_then(|v| v.as_str()).unwrap_or("");
                        let start_time = val
                            .get("start_time")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0);
                        let end_time = val.get("end_time").and_then(|v| v.as_f64()).unwrap_or(30.0);
                        let mute = val.get("mute").and_then(|v| v.as_bool()).unwrap_or(false);
                        let preserve_hd = val
                            .get("preserve_hd")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true);
                        let current_camp = self.sidecar.archive().get_campaign(id).ok().flatten();
                        let mut current_atts = crate::archive::parse_campaign_attachments(
                            current_camp
                                .as_ref()
                                .and_then(|c| c.attachment_path.as_deref()),
                        );

                        if let Some(pos) =
                            current_atts.iter().position(|a| a.file_name == file_name)
                        {
                            let input_path = PathBuf::from(&current_atts[pos].file_path);
                            if input_path.exists() {
                                let ext = input_path
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .unwrap_or("mp4");
                                let trimmed_name = format!("trimmed_{}_{}.{}", id, now_secs(), ext);
                                let output_path = input_path
                                    .parent()
                                    .unwrap_or(Path::new("."))
                                    .join(&trimmed_name);
                                let thumb_path = output_path.with_extension("thumb.jpg");
                                let dur = (end_time - start_time).max(0.5);

                                // Tier 1: Instant stream-copy (0.1s packet copy)
                                let mut copy_cmd = tokio::process::Command::new("ffmpeg");
                                copy_cmd
                                    .arg("-nostdin")
                                    .arg("-y")
                                    .arg("-ss")
                                    .arg(format!("{:.2}", start_time))
                                    .arg("-i")
                                    .arg(&input_path)
                                    .arg("-t")
                                    .arg(format!("{:.2}", dur))
                                    .arg("-c:v")
                                    .arg("copy");
                                if mute {
                                    copy_cmd.arg("-an");
                                } else {
                                    copy_cmd.arg("-c:a").arg("copy");
                                }
                                copy_cmd
                                    .arg("-movflags")
                                    .arg("+faststart")
                                    .arg(&output_path)
                                    .stdin(std::process::Stdio::null())
                                    .stdout(std::process::Stdio::null())
                                    .stderr(std::process::Stdio::null());

                                let mut trim_succeeded = false;
                                if let Ok(Ok(status)) = tokio::time::timeout(
                                    std::time::Duration::from_secs(12),
                                    copy_cmd.status(),
                                )
                                .await
                                {
                                    if status.success() {
                                        let size = std::fs::metadata(&output_path)
                                            .map(|m| m.len())
                                            .unwrap_or(0);
                                        if size > 0 {
                                            trim_succeeded = true;
                                        }
                                    }
                                }

                                // Tier 2: Ultra-fast 30fps CRF 26 rate-controlled encoder if size exceeds 16MB
                                if !trim_succeeded {
                                    let target_kbps =
                                        ((14.5 * 1024.0 * 8.0) / dur).min(3000.0) as u32;
                                    let mut encode_cmd = tokio::process::Command::new("ffmpeg");
                                    encode_cmd
                                        .arg("-nostdin")
                                        .arg("-y")
                                        .arg("-ss")
                                        .arg(format!("{:.2}", start_time))
                                        .arg("-i")
                                        .arg(&input_path)
                                        .arg("-t")
                                        .arg(format!("{:.2}", dur));
                                    if preserve_hd {
                                        encode_cmd
                                            .arg("-c:v")
                                            .arg("libx264")
                                            .arg("-preset")
                                            .arg("ultrafast")
                                            .arg("-crf")
                                            .arg("22")
                                            .arg("-maxrate")
                                            .arg(format!("{}k", target_kbps.max(3500)))
                                            .arg("-bufsize")
                                            .arg(format!("{}k", target_kbps.max(3500) * 2));
                                    } else {
                                        encode_cmd
                                            .arg("-r")
                                            .arg("30")
                                            .arg("-vf")
                                            .arg(SD_VIDEO_SCALE)
                                            .arg("-c:v")
                                            .arg("libx264")
                                            .arg("-preset")
                                            .arg("ultrafast")
                                            .arg("-crf")
                                            .arg("26")
                                            .arg("-maxrate")
                                            .arg(format!("{}k", target_kbps))
                                            .arg("-bufsize")
                                            .arg(format!("{}k", target_kbps * 2));
                                    }
                                    if mute {
                                        encode_cmd.arg("-an");
                                    } else {
                                        encode_cmd.arg("-c:a").arg("aac").arg("-b:a").arg("96k");
                                    }
                                    encode_cmd
                                        .arg("-movflags")
                                        .arg("+faststart")
                                        .arg(&output_path)
                                        .stdin(std::process::Stdio::null())
                                        .stdout(std::process::Stdio::null())
                                        .stderr(std::process::Stdio::null());

                                    if let Ok(Ok(status)) = tokio::time::timeout(
                                        std::time::Duration::from_secs(30),
                                        encode_cmd.status(),
                                    )
                                    .await
                                    {
                                        trim_succeeded = status.success();
                                    }
                                }

                                if trim_succeeded {
                                    let mut thumb_cmd = tokio::process::Command::new("ffmpeg");
                                    thumb_cmd
                                        .arg("-nostdin")
                                        .arg("-y")
                                        .arg("-ss")
                                        .arg("0")
                                        .arg("-i")
                                        .arg(&output_path)
                                        .arg("-vframes")
                                        .arg("1")
                                        .arg("-q:v")
                                        .arg("2")
                                        .arg(&thumb_path)
                                        .stdin(std::process::Stdio::null())
                                        .stdout(std::process::Stdio::null())
                                        .stderr(std::process::Stdio::null());
                                    let _ = tokio::time::timeout(
                                        std::time::Duration::from_secs(5),
                                        thumb_cmd.status(),
                                    )
                                    .await;

                                    let new_size = std::fs::metadata(&output_path)
                                        .map(|m| m.len())
                                        .unwrap_or(0);
                                    let _ = std::fs::remove_file(&input_path);
                                    if let Some(ref old_tp) = current_atts[pos].thumbnail_path {
                                        let _ = std::fs::remove_file(old_tp);
                                    }

                                    current_atts[pos].file_name = trimmed_name.clone();
                                    current_atts[pos].file_path =
                                        output_path.to_string_lossy().to_string();
                                    current_atts[pos].file_size = new_size;
                                    current_atts[pos].mime_type = "video/mp4".to_string();
                                    current_atts[pos].thumbnail_path = if thumb_path.exists() {
                                        Some(thumb_path.to_string_lossy().to_string())
                                    } else {
                                        None
                                    };

                                    let json_str =
                                        serde_json::to_string(&current_atts).unwrap_or_default();
                                    let _ = self
                                        .sidecar
                                        .update_campaign_attachment(id, Some(&json_str))
                                        .await;

                                    let json_items: Vec<serde_json::Value> = current_atts
                                        .iter()
                                        .map(|a| {
                                            serde_json::json!({
                                                "file_name": a.file_name,
                                                "file_size": a.file_size,
                                                "mime_type": a.mime_type,
                                                "url": format!("/api/campaigns/{}/attachments/file?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()),
                                                "thumbnail_url": if a.thumbnail_path.is_some() {
                                                    Some(format!("/api/campaigns/{}/attachments/thumbnail?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()))
                                                } else {
                                                    None
                                                }
                                            })
                                        })
                                        .collect();

                                    let res = serde_json::json!({
                                        "success": true,
                                        "attachments": json_items
                                    });
                                    return (
                                        "200 OK",
                                        "application/json",
                                        serde_json::to_vec(&res).unwrap_or_default(),
                                    );
                                }
                            }
                        }
                    }
                }
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Failed to trim video"}"#.to_vec(),
                )
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "POST" && (path == "/api/trim-video" || path == "/api/videos/trim") {
            if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                    let file_name = val
                        .get("file_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("video.mp4");
                    let b64 = val.get("file_data").and_then(|v| v.as_str()).unwrap_or("");
                    let start_time = val
                        .get("start_time")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0);
                    let end_time = val.get("end_time").and_then(|v| v.as_f64()).unwrap_or(30.0);
                    let mute = val.get("mute").and_then(|v| v.as_bool()).unwrap_or(false);
                    let preserve_hd = val
                        .get("preserve_hd")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true);
                    use base64::Engine;
                    let clean_b64 = if let Some(pos) = b64.find(";base64,") {
                        &b64[pos + 8..]
                    } else {
                        b64
                    };
                    if let Ok(data) = base64::prelude::BASE64_STANDARD.decode(clean_b64) {
                        let temp_dir = PathBuf::from("data").join("temp");
                        let _ = std::fs::create_dir_all(&temp_dir);
                        let now = now_secs();
                        let ext = Path::new(file_name)
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("mp4");
                        let input_path =
                            temp_dir.join(format!("dm_in_{}_{}.{}", now, std::process::id(), ext));
                        let output_path =
                            temp_dir.join(format!("dm_out_{}_{}.mp4", now, std::process::id()));
                        let thumb_path =
                            temp_dir.join(format!("dm_thumb_{}_{}.jpg", now, std::process::id()));

                        if std::fs::write(&input_path, &data).is_ok() {
                            let dur = (end_time - start_time).max(0.5);

                            // Tier 1: Instant stream-copy (0.1s packet copy)
                            let mut copy_cmd = tokio::process::Command::new("ffmpeg");
                            copy_cmd
                                .arg("-nostdin")
                                .arg("-y")
                                .arg("-ss")
                                .arg(format!("{:.2}", start_time))
                                .arg("-i")
                                .arg(&input_path)
                                .arg("-t")
                                .arg(format!("{:.2}", dur))
                                .arg("-c:v")
                                .arg("copy");
                            if mute {
                                copy_cmd.arg("-an");
                            } else {
                                copy_cmd.arg("-c:a").arg("copy");
                            }
                            copy_cmd
                                .arg("-movflags")
                                .arg("+faststart")
                                .arg(&output_path)
                                .stdin(std::process::Stdio::null())
                                .stdout(std::process::Stdio::null())
                                .stderr(std::process::Stdio::null());

                            let mut trim_succeeded = false;
                            if let Ok(Ok(status)) = tokio::time::timeout(
                                std::time::Duration::from_secs(12),
                                copy_cmd.status(),
                            )
                            .await
                            {
                                if status.success() {
                                    let size = std::fs::metadata(&output_path)
                                        .map(|m| m.len())
                                        .unwrap_or(0);
                                    if size > 0 {
                                        trim_succeeded = true;
                                    }
                                }
                            }

                            // Tier 2: Ultra-fast 30fps CRF 22/26 rate-controlled encoder if size exceeds 16MB or stream-copy failed
                            if !trim_succeeded {
                                let target_kbps = ((14.5 * 1024.0 * 8.0) / dur).min(3000.0) as u32;
                                let mut encode_cmd = tokio::process::Command::new("ffmpeg");
                                encode_cmd
                                    .arg("-nostdin")
                                    .arg("-y")
                                    .arg("-ss")
                                    .arg(format!("{:.2}", start_time))
                                    .arg("-i")
                                    .arg(&input_path)
                                    .arg("-t")
                                    .arg(format!("{:.2}", dur));
                                if preserve_hd {
                                    encode_cmd
                                        .arg("-c:v")
                                        .arg("libx264")
                                        .arg("-preset")
                                        .arg("ultrafast")
                                        .arg("-crf")
                                        .arg("22")
                                        .arg("-maxrate")
                                        .arg(format!("{}k", target_kbps.max(3500)))
                                        .arg("-bufsize")
                                        .arg(format!("{}k", target_kbps.max(3500) * 2));
                                } else {
                                    encode_cmd
                                        .arg("-r")
                                        .arg("30")
                                        .arg("-vf")
                                        .arg(SD_VIDEO_SCALE)
                                        .arg("-c:v")
                                        .arg("libx264")
                                        .arg("-preset")
                                        .arg("ultrafast")
                                        .arg("-crf")
                                        .arg("26")
                                        .arg("-maxrate")
                                        .arg(format!("{}k", target_kbps))
                                        .arg("-bufsize")
                                        .arg(format!("{}k", target_kbps * 2));
                                }
                                if mute {
                                    encode_cmd.arg("-an");
                                } else {
                                    encode_cmd.arg("-c:a").arg("aac").arg("-b:a").arg("96k");
                                }
                                encode_cmd
                                    .arg("-movflags")
                                    .arg("+faststart")
                                    .arg(&output_path)
                                    .stdin(std::process::Stdio::null())
                                    .stdout(std::process::Stdio::null())
                                    .stderr(std::process::Stdio::null());

                                if let Ok(Ok(status)) = tokio::time::timeout(
                                    std::time::Duration::from_secs(30),
                                    encode_cmd.status(),
                                )
                                .await
                                {
                                    trim_succeeded = status.success();
                                }
                            }

                            if trim_succeeded {
                                // Extract frame thumbnail
                                let mut thumb_cmd = tokio::process::Command::new("ffmpeg");
                                thumb_cmd
                                    .arg("-nostdin")
                                    .arg("-y")
                                    .arg("-ss")
                                    .arg("0")
                                    .arg("-i")
                                    .arg(&output_path)
                                    .arg("-vframes")
                                    .arg("1")
                                    .arg("-q:v")
                                    .arg("2")
                                    .arg(&thumb_path)
                                    .stdin(std::process::Stdio::null())
                                    .stdout(std::process::Stdio::null())
                                    .stderr(std::process::Stdio::null());
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_secs(5),
                                    thumb_cmd.status(),
                                )
                                .await;

                                let new_bytes = std::fs::read(&output_path).unwrap_or_default();
                                let new_b64 = base64::prelude::BASE64_STANDARD.encode(&new_bytes);
                                let thumb_b64 = if thumb_path.exists() {
                                    let tb = std::fs::read(&thumb_path).unwrap_or_default();
                                    Some(base64::prelude::BASE64_STANDARD.encode(&tb))
                                } else {
                                    None
                                };

                                let trimmed_name = format!("trimmed_{}", file_name);
                                let res = serde_json::json!({
                                    "success": true,
                                    "file_data": new_b64,
                                    "file_size": new_bytes.len(),
                                    "thumbnail_data": thumb_b64,
                                    "file_name": trimmed_name
                                });

                                let _ = std::fs::remove_file(&input_path);
                                let _ = std::fs::remove_file(&output_path);
                                let _ = std::fs::remove_file(&thumb_path);

                                return (
                                    "200 OK",
                                    "application/json",
                                    serde_json::to_vec(&res).unwrap_or_default(),
                                );
                            } else {
                                let _ = std::fs::remove_file(&input_path);
                                let _ = std::fs::remove_file(&output_path);
                                let _ = std::fs::remove_file(&thumb_path);
                            }
                        }
                    }
                }
            }
            (
                "400 Bad Request",
                "application/json",
                br#"{"error":"Failed to trim video"}"#.to_vec(),
            )
        } else if method == "POST"
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/attachments/capture-frame")
        {
            let id_opt = path.split('/').nth(3).and_then(|s| s.parse::<i64>().ok());
            if let Some(id) = id_opt {
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        let file_name = val.get("file_name").and_then(|v| v.as_str()).unwrap_or("");
                        let frame_time = val
                            .get("frame_time")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0);
                        let as_photo = val
                            .get("as_photo")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);

                        let current_camp = self.sidecar.archive().get_campaign(id).ok().flatten();
                        let mut current_atts = crate::archive::parse_campaign_attachments(
                            current_camp
                                .as_ref()
                                .and_then(|c| c.attachment_path.as_deref()),
                        );

                        if let Some(pos) =
                            current_atts.iter().position(|a| a.file_name == file_name)
                        {
                            let input_path = PathBuf::from(&current_atts[pos].file_path);
                            if input_path.exists() {
                                let frame_name = if as_photo {
                                    format!("frame_{}_{}.jpg", id, now_secs())
                                } else {
                                    format!("{}.thumb.jpg", file_name)
                                };
                                let frame_path = input_path
                                    .parent()
                                    .unwrap_or(Path::new("."))
                                    .join(&frame_name);
                                use base64::Engine;
                                let mut frame_saved = false;
                                if let Some(b64) = val.get("image_data").and_then(|v| v.as_str()) {
                                    let raw_b64 = b64.split(',').nth(1).unwrap_or(b64);
                                    if let Ok(bytes) =
                                        base64::prelude::BASE64_STANDARD.decode(raw_b64)
                                    {
                                        if std::fs::write(&frame_path, &bytes).is_ok() {
                                            frame_saved = true;
                                        }
                                    }
                                }

                                if !frame_saved {
                                    let mut cmd = tokio::process::Command::new("ffmpeg");
                                    cmd.arg("-nostdin")
                                        .arg("-y")
                                        .arg("-ss")
                                        .arg(format!("{:.2}", frame_time))
                                        .arg("-i")
                                        .arg(&input_path)
                                        .arg("-vframes")
                                        .arg("1")
                                        .arg("-q:v")
                                        .arg("2")
                                        .arg(&frame_path)
                                        .stdin(std::process::Stdio::null())
                                        .stdout(std::process::Stdio::null())
                                        .stderr(std::process::Stdio::null());
                                    if let Ok(Ok(status)) = tokio::time::timeout(
                                        std::time::Duration::from_secs(8),
                                        cmd.status(),
                                    )
                                    .await
                                    {
                                        frame_saved = status.success();
                                    }
                                }

                                if frame_saved {
                                    let frame_size = std::fs::metadata(&frame_path)
                                        .map(|m| m.len())
                                        .unwrap_or(0);
                                    if as_photo {
                                        current_atts.push(crate::archive::CampaignAttachment {
                                            file_name: frame_name.clone(),
                                            file_path: frame_path.to_string_lossy().to_string(),
                                            mime_type: "image/jpeg".to_string(),
                                            file_size: frame_size,
                                            thumbnail_path: None,
                                            send_as: Some("media".to_string()),
                                        });
                                    } else {
                                        current_atts[pos].thumbnail_path =
                                            Some(frame_path.to_string_lossy().to_string());
                                    }

                                    let json_str =
                                        serde_json::to_string(&current_atts).unwrap_or_default();
                                    let _ = self
                                        .sidecar
                                        .update_campaign_attachment(id, Some(&json_str))
                                        .await;

                                    let json_items: Vec<serde_json::Value> = current_atts
                                            .iter()
                                            .map(|a| {
                                                serde_json::json!({
                                                    "file_name": a.file_name,
                                                    "file_size": a.file_size,
                                                    "mime_type": a.mime_type,
                                                    "url": format!("/api/campaigns/{}/attachments/file?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()),
                                                    "thumbnail_url": if a.thumbnail_path.is_some() {
                                                        Some(format!("/api/campaigns/{}/attachments/thumbnail?name={}&v={}", id, percent_encode_str(&a.file_name), now_secs()))
                                                    } else {
                                                        None
                                                    }
                                                })
                                            })
                                            .collect();

                                    let res = serde_json::json!({
                                        "success": true,
                                        "attachments": json_items
                                    });
                                    return (
                                        "200 OK",
                                        "application/json",
                                        serde_json::to_vec(&res).unwrap_or_default(),
                                    );
                                }
                            }
                        }
                    }
                }
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Failed to capture frame"}"#.to_vec(),
                )
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if method == "DELETE"
            && path.starts_with("/api/campaigns/")
            && (path.ends_with("/attachments") || path.ends_with("/attachment"))
        {
            let id_opt = path.split('/').nth(3).and_then(|s| s.parse::<i64>().ok());
            if let Some(id) = id_opt {
                let req_name = uri.split('?').nth(1).and_then(|q| {
                    q.split('&')
                        .find(|p| p.starts_with("name=") || p.starts_with("file="))
                        .and_then(|p| p.split('=').nth(1))
                        .map(percent_decode_str)
                });

                let current_camp = self.sidecar.archive().get_campaign(id).ok().flatten();
                let mut current_atts = crate::archive::parse_campaign_attachments(
                    current_camp
                        .as_ref()
                        .and_then(|c| c.attachment_path.as_deref()),
                );

                if let Some(ref name_to_del) = req_name {
                    if let Some(pos) = current_atts
                        .iter()
                        .position(|a| a.file_name == *name_to_del)
                    {
                        let att = current_atts.remove(pos);
                        let _ = std::fs::remove_file(&att.file_path);
                        if let Some(ref tp) = att.thumbnail_path {
                            let _ = std::fs::remove_file(tp);
                        }
                    }
                    if current_atts.is_empty() {
                        let _ = self.sidecar.update_campaign_attachment(id, None).await;
                    } else {
                        let json_str = serde_json::to_string(&current_atts).unwrap_or_default();
                        let _ = self
                            .sidecar
                            .update_campaign_attachment(id, Some(&json_str))
                            .await;
                    }
                } else {
                    let att_dir = self
                        .account_manager
                        .base_data_dir()
                        .join("attachments")
                        .join(id.to_string());
                    let _ = std::fs::remove_dir_all(&att_dir);
                    let _ = self.sidecar.update_campaign_attachment(id, None).await;
                }

                (
                    "200 OK",
                    "application/json",
                    br#"{"success":true}"#.to_vec(),
                )
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if (method == "POST" || method == "DELETE")
            && path.starts_with("/api/campaigns/")
            && (path.ends_with("/recipients/delete")
                || (method == "DELETE" && path.ends_with("/recipients")))
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/recipients/delete")
                .trim_end_matches("/recipients");
            if let Ok(id) = id_str.parse::<i64>() {
                let mut ids: Vec<i64> = Vec::new();
                if let Some(body_start) = request_str.split("\r\n\r\n").nth(1) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body_start) {
                        if let Some(arr) = val
                            .get("recipient_ids")
                            .or_else(|| val.get("ids"))
                            .and_then(|v| v.as_array())
                        {
                            for item in arr {
                                if let Some(n) = item.as_i64() {
                                    ids.push(n);
                                }
                            }
                        } else if let Some(arr) = val.as_array() {
                            for item in arr {
                                if let Some(n) = item.as_i64() {
                                    ids.push(n);
                                }
                            }
                        }
                        if let Some(n) = val
                            .get("recipient_id")
                            .or_else(|| val.get("id"))
                            .and_then(|v| v.as_i64())
                        {
                            if !ids.contains(&n) {
                                ids.push(n);
                            }
                        }
                    }
                }
                if ids.is_empty() {
                    if let Some(query) = uri.split('?').nth(1) {
                        if let Some(raw_ids) = query
                            .split('&')
                            .find(|p| {
                                p.starts_with("ids=")
                                    || p.starts_with("recipient_ids=")
                                    || p.starts_with("id=")
                                    || p.starts_with("recipient_id=")
                            })
                            .and_then(|p| p.split('=').nth(1))
                        {
                            for part in raw_ids.split(',') {
                                if let Ok(n) = part.parse::<i64>() {
                                    ids.push(n);
                                }
                            }
                        }
                    }
                }
                if ids.is_empty() {
                    return (
                        "400 Bad Request",
                        "application/json",
                        br#"{"error":"No recipient IDs provided to delete"}"#.to_vec(),
                    );
                }
                match self.sidecar.delete_campaign_recipients(id, &ids).await {
                    Ok(deleted) => (
                        "200 OK",
                        "application/json",
                        format!(r#"{{"success":true,"deleted":{}}}"#, deleted).into_bytes(),
                    ),
                    Err(e) => (
                        "400 Bad Request",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if (method == "POST" || method == "GET")
            && path.starts_with("/api/campaigns/")
            && path.contains("/recipients/")
            && path.ends_with("/resend")
        {
            let rest = path.trim_start_matches("/api/campaigns/");
            let mut parts = rest.split('/');
            let camp_id_str = parts.next().unwrap_or("");
            let _recipients_kw = parts.next();
            let rec_id_str = parts.next().unwrap_or("");

            if let (Ok(camp_id), Ok(rec_id)) =
                (camp_id_str.parse::<i64>(), rec_id_str.parse::<i64>())
            {
                match self.sidecar.resend_recipient(camp_id, rec_id).await {
                    Ok(_) => (
                        "200 OK",
                        "application/json",
                        format!(
                            r#"{{"success":true,"campaign_id":{},"recipient_id":{}}}"#,
                            camp_id, rec_id
                        )
                        .into_bytes(),
                    ),
                    Err(e) => (
                        "400 Bad Request",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid campaign or recipient ID"}"#.to_vec(),
                )
            }
        } else if (method == "POST" || method == "PUT")
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/recipients")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/recipients");
            match id_str.parse::<i64>() {
                Ok(id) => self.add_campaign_recipients_api(id, request_str).await,
                Err(_) => error_response("400 Bad Request", "Invalid ID"),
            }
        } else if method == "GET"
            && path.starts_with("/api/campaigns/")
            && path.ends_with("/recipients")
        {
            let id_str = path
                .trim_start_matches("/api/campaigns/")
                .trim_end_matches("/recipients");
            if let Ok(id) = id_str.parse::<i64>() {
                let query = uri.split('?').nth(1).and_then(|q| {
                    q.split('&')
                        .find(|p| p.starts_with("query=") || p.starts_with("q="))
                        .and_then(|p| p.split('=').nth(1))
                        .map(percent_decode_str)
                });
                let status = uri.split('?').nth(1).and_then(|q| {
                    q.split('&')
                        .find(|p| p.starts_with("status="))
                        .and_then(|p| p.split('=').nth(1))
                        .map(percent_decode_str)
                });
                let limit = uri
                    .split('?')
                    .nth(1)
                    .and_then(|q| {
                        q.split('&')
                            .find(|p| p.starts_with("limit="))
                            .and_then(|p| p.split('=').nth(1))
                            .and_then(|p| p.parse::<usize>().ok())
                    })
                    .unwrap_or(50);
                let offset = uri
                    .split('?')
                    .nth(1)
                    .and_then(|q| {
                        q.split('&')
                            .find(|p| p.starts_with("offset="))
                            .and_then(|p| p.split('=').nth(1))
                            .and_then(|p| p.parse::<usize>().ok())
                    })
                    .unwrap_or(0);

                match self
                    .sidecar
                    .list_campaign_recipients(
                        id,
                        query.as_deref(),
                        status.as_deref(),
                        limit,
                        offset,
                    )
                    .await
                {
                    Ok(recipients) => {
                        let json =
                            serde_json::to_vec(&recipients).unwrap_or_else(|_| b"[]".to_vec());
                        ("200 OK", "application/json", json)
                    }
                    Err(e) => (
                        "500 Internal Error",
                        "application/json",
                        format!(r#"{{"error":"{}"}}"#, e).into_bytes(),
                    ),
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Invalid ID"}"#.to_vec(),
                )
            }
        } else if (method == "POST" || method == "GET") && path.starts_with("/api/control/") {
            let segments: Vec<&str> = path
                .trim_start_matches("/api/control/")
                .split('/')
                .collect();
            if segments.len() >= 2 {
                if let Ok(id) = segments[0].parse::<i64>() {
                    let action = segments[1];
                    match self.sidecar.control_campaign(id, action).await {
                        Ok(_) => (
                            "200 OK",
                            "application/json",
                            format!(r#"{{"success":true,"id":{},"action":"{}"}}"#, id, action)
                                .into_bytes(),
                        ),
                        Err(e) => {
                            let err_msg = e.to_string();
                            let status = if err_msg.contains("currently active in campaign") {
                                "409 Conflict"
                            } else {
                                "400 Bad Request"
                            };
                            let body = serde_json::to_vec(&serde_json::json!({ "error": err_msg }))
                                .unwrap_or_default();
                            (status, "application/json", body)
                        }
                    }
                } else {
                    (
                        "400 Bad Request",
                        "application/json",
                        br#"{"error":"Invalid ID"}"#.to_vec(),
                    )
                }
            } else {
                (
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"Missing parameters"}"#.to_vec(),
                )
            }
        } else {
            ("404 Not Found", "text/plain", b"Not Found".to_vec())
        }
    }
}

type ApiResponse = (&'static str, &'static str, Vec<u8>);

impl WebDashboard {
    /// `/api/chats[/search | /:account_id/:jid[/messages[/:message_id/(media|preview|receipts)]
    /// | /history/sync | /read | /unread | /avatar | /avatar-image]]` for group (`…@g.us`) and
    /// personal chats. `media?quality=sd` serves the standard file of a photo or video sent in HD.
    async fn route_chats(
        &self,
        method: &str,
        uri: &str,
        path: &str,
        request_str: &str,
    ) -> ApiResponse {
        let rest = path.trim_start_matches("/api/chats").trim_matches('/');
        let segments: Vec<String> = rest
            .split('/')
            .filter(|s| !s.is_empty())
            .map(percent_decode_str)
            .collect();
        let refresh = query_param(uri, &["refresh"])
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        if let [only] = segments.as_slice()
            && only == "search"
        {
            if method != "GET" {
                return error_response("405 Method Not Allowed", "Method not allowed");
            }
            return self.search_chat_messages(uri).await;
        }
        let [account_id, jid, tail @ ..] = segments.as_slice() else {
            if !segments.is_empty() {
                return error_response("404 Not Found", "Not Found");
            }
            if method != "GET" {
                return error_response("405 Method Not Allowed", "Method not allowed");
            }
            let kind = match chat_kind_param(uri) {
                Ok(kind) => kind,
                Err(response) => return response,
            };
            let account_id = query_param(uri, &["account_id", "account"]);
            let query = query_param(uri, &["query", "q"]);
            return match self
                .account_manager
                .list_chats(account_id.as_deref(), kind, query.as_deref(), refresh)
                .await
            {
                Ok(list) => json_response("200 OK", &serde_json::json!(list)),
                Err(e) => error_response("500 Internal Server Error", &e.to_string()),
            };
        };
        if chat_kind(jid).is_none() {
            return error_response(
                "400 Bad Request",
                "Invalid chat JID (expected …@g.us, …@s.whatsapp.net or …@lid)",
            );
        }
        // A LID chat already merged into the person's phone-number chat lives under that.
        let jid = &self
            .account_manager
            .resolve_chat_jid(account_id, jid)
            .await
            .unwrap_or_else(|| jid.clone());
        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
        match (method, tail.as_slice()) {
            ("GET", []) => match self
                .account_manager
                .chat_detail(account_id, jid, refresh)
                .await
            {
                Ok(detail) => json_response("200 OK", &serde_json::json!(detail)),
                Err(e) => chat_error_response(&e)
                    .unwrap_or_else(|| error_response("500 Internal Server Error", &e.to_string())),
            },
            ("GET", ["messages", message_id, kind @ ("media" | "preview")]) => {
                // `quality=sd`: the standard file of a photo or video sent in HD.
                let quality = match query_param(uri, &["quality"]).as_deref().map(str::trim) {
                    None | Some("" | "hd") => MediaQuality::Hd,
                    Some("sd") => MediaQuality::Sd,
                    Some(_) => {
                        return error_response(
                            "400 Bad Request",
                            "Invalid quality (expected hd or sd)",
                        );
                    }
                };
                match self
                    .account_manager
                    .chat_media(account_id, jid, message_id, *kind == "preview", quality)
                    .await
                {
                    Ok((bytes, mime)) => ("200 OK", static_mime(&mime), bytes),
                    Err(e) => chat_error_response(&e).unwrap_or_else(|| {
                        error_response("500 Internal Server Error", &e.to_string())
                    }),
                }
            }
            ("GET", ["messages", message_id, "receipts"]) => {
                match self
                    .sidecar
                    .archive()
                    .message_receipts(account_id, jid, message_id)
                {
                    Ok(Some(receipts)) => json_response("200 OK", &serde_json::json!(receipts)),
                    Ok(None) => error_response("404 Not Found", "No own message with this id"),
                    Err(e) => archive_error_response(e),
                }
            }
            ("POST", ["messages", message_id, "delete"]) => {
                let body = request_json(request_str).unwrap_or_default();
                let Some(scope) = body
                    .get("scope")
                    .and_then(|v| v.as_str())
                    .and_then(DeleteScope::parse)
                else {
                    return error_response("400 Bad Request", "scope must be 'everyone' or 'me'");
                };
                match self
                    .account_manager
                    .delete_chat_message(account_id, jid, message_id, scope)
                    .await
                {
                    Ok(deletion) => json_response("200 OK", &serde_json::json!(deletion)),
                    Err(e) => chat_error_response(&e).unwrap_or_else(|| {
                        error_response("500 Internal Server Error", &e.to_string())
                    }),
                }
            }
            ("POST", ["messages", message_id, "edit"]) => {
                let body = request_json(request_str).unwrap_or_default();
                let Some(text) = body.get("text").and_then(|v| v.as_str()) else {
                    return error_response("400 Bad Request", "text must be a string");
                };
                match self
                    .account_manager
                    .edit_chat_message(account_id, jid, message_id, text)
                    .await
                {
                    Ok(message) => {
                        json_response("200 OK", &serde_json::json!({ "message": message }))
                    }
                    Err(e) => chat_error_response(&e).unwrap_or_else(|| {
                        error_response("500 Internal Server Error", &e.to_string())
                    }),
                }
            }
            ("POST", [action @ ("read" | "unread")]) => match self
                .account_manager
                .mark_chat_read(account_id, jid, *action == "read")
                .await
            {
                Ok(outcome) => json_response("200 OK", &serde_json::json!(outcome)),
                Err(e) => chat_error_response(&e)
                    .unwrap_or_else(|| error_response("500 Internal Server Error", &e.to_string())),
            },
            ("POST", ["setting"]) => {
                let body = request_json(request_str).unwrap_or_default();
                let Some(action) = body
                    .get("action")
                    .and_then(|v| v.as_str())
                    .and_then(crate::whatsapp::ChatSettingAction::parse)
                else {
                    return error_response(
                        "400 Bad Request",
                        "Invalid chat setting action",
                    );
                };
                let duration_seconds = body
                    .get("duration_seconds")
                    .and_then(json_i64)
                    .and_then(|n| u64::try_from(n).ok());
                match self
                    .account_manager
                    .apply_chat_setting(account_id, jid, action, duration_seconds)
                    .await
                {
                    Ok(()) => json_response("200 OK", &serde_json::json!({ "success": true })),
                    Err(e) => chat_error_response(&e).unwrap_or_else(|| {
                        error_response("500 Internal Server Error", &e.to_string())
                    }),
                }
            }
            ("POST", ["messages", message_id, "action"]) => {
                let body = request_json(request_str).unwrap_or_default();
                let action = body
                    .get("action")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .trim();
                let res: Result<serde_json::Value> = match action {
                    "react" => {
                        let emoji = body.get("emoji").and_then(|v| v.as_str()).unwrap_or("");
                        if emoji.trim().is_empty() {
                            return error_response("400 Bad Request", "emoji is required for react");
                        }
                        self.account_manager
                            .react_chat_message(account_id, jid, message_id, emoji.trim())
                            .await
                            .map(|()| serde_json::json!({ "success": true, "emoji": emoji.trim() }))
                    }
                    "unreact" => self
                        .account_manager
                        .react_chat_message(account_id, jid, message_id, "")
                        .await
                        .map(|()| serde_json::json!({ "success": true })),
                    "star" => self
                        .account_manager
                        .star_chat_message(account_id, jid, message_id, true)
                        .await
                        .map(|()| serde_json::json!({ "success": true })),
                    "unstar" => self
                        .account_manager
                        .star_chat_message(account_id, jid, message_id, false)
                        .await
                        .map(|()| serde_json::json!({ "success": true })),
                    "pin" => {
                        let duration_seconds = body
                            .get("duration_seconds")
                            .and_then(json_i64)
                            .and_then(|n| u64::try_from(n).ok());
                        self.account_manager
                            .pin_chat_message(account_id, jid, message_id, duration_seconds)
                            .await
                            .map(|secs| {
                                serde_json::json!({ "success": true, "duration_seconds": secs })
                            })
                    }
                    "unpin" => self
                        .account_manager
                        .unpin_chat_message(account_id, jid, message_id)
                        .await
                        .map(|()| serde_json::json!({ "success": true })),
                    _ => return error_response("400 Bad Request", "Invalid message action"),
                };
                match res {
                    Ok(val) => json_response("200 OK", &val),
                    Err(e) => chat_error_response(&e).unwrap_or_else(|| {
                        error_response("500 Internal Server Error", &e.to_string())
                    }),
                }
            }
            ("POST", ["members"]) => {
                let body = request_json(request_str).unwrap_or_default();
                let Some(action) = body
                    .get("action")
                    .and_then(|v| v.as_str())
                    .and_then(crate::whatsapp::GroupMemberAction::parse)
                else {
                    return error_response(
                        "400 Bad Request",
                        "action must be add, remove, promote, demote, or leave",
                    );
                };
                let member_ids: Vec<String> = body
                    .get("member_ids")
                    .and_then(|v| v.as_array())
                    .map(|items| items.iter().filter_map(json_string).collect())
                    .unwrap_or_default();
                match self
                    .account_manager
                    .manage_group_members(account_id, jid, action, &member_ids)
                    .await
                {
                    Ok(outcomes) => json_response(
                        "200 OK",
                        &serde_json::json!({ "outcomes": outcomes }),
                    ),
                    Err(e) => chat_error_response(&e).unwrap_or_else(|| {
                        error_response("500 Internal Server Error", &e.to_string())
                    }),
                }
            }
            ("GET", ["messages"]) => {
                let bound = |name: &str| match query_param(uri, &[name]) {
                    Some(raw) if !raw.trim().is_empty() => raw.trim().parse::<i64>().map(Some),
                    _ => Ok(None),
                };
                let (Ok(before), Ok(after), Ok(around_ms), Ok(changed_since)) = (
                    bound("before"),
                    bound("after"),
                    bound("around_ms"),
                    bound("changed_since"),
                ) else {
                    return error_response(
                        "400 Bad Request",
                        "Invalid before, after, around_ms or changed_since timestamp",
                    );
                };
                let around_id = query_param(uri, &["around"])
                    .map(|id| id.trim().to_string())
                    .filter(|id| !id.is_empty());
                let limit = match query_param(uri, &["limit"]) {
                    Some(raw) if !raw.trim().is_empty() => match raw.trim().parse::<usize>() {
                        Ok(limit) => limit.clamp(1, 200),
                        Err(_) => return error_response("400 Bad Request", "Invalid limit"),
                    },
                    _ => 50,
                };
                let around = match (around_id.as_deref(), around_ms) {
                    (Some(_), Some(_)) => {
                        return error_response(
                            "400 Bad Request",
                            "Use either around or around_ms, not both",
                        );
                    }
                    (Some(id), None) => Some(MessageAround::MessageId(id)),
                    (None, Some(ms)) => Some(MessageAround::Time(ms)),
                    (None, None) => None,
                };
                let archive = self.sidecar.archive();
                if let Some(since) = changed_since {
                    if around.is_some() || before.is_some() || after.is_some() {
                        return error_response(
                            "400 Bad Request",
                            "changed_since cannot be combined with around, around_ms, before or after",
                        );
                    }
                    return match archive.list_chat_message_changes(account_id, jid, since) {
                        Ok(changes) => json_response("200 OK", &serde_json::json!(changes)),
                        Err(e) => archive_error_response(e),
                    };
                }
                let page = match around {
                    Some(_) if before.is_some() || after.is_some() => {
                        return error_response(
                            "400 Bad Request",
                            "around and around_ms cannot be combined with before or after",
                        );
                    }
                    Some(around) => {
                        archive.list_chat_messages_around(account_id, jid, around, limit)
                    }
                    None => archive.list_chat_messages(account_id, jid, before, after, limit),
                };
                match page {
                    Ok(page) => json_response("200 OK", &serde_json::json!(page)),
                    Err(e) => archive_error_response(e),
                }
            }
            ("POST", ["history", "sync"]) => {
                let body = request_json(request_str).unwrap_or_default();
                let count = match body.get("count") {
                    None | Some(serde_json::Value::Null) => 50,
                    Some(value) => match json_i64(value) {
                        Some(count) if (1..=200).contains(&count) => count as i32,
                        _ => {
                            return error_response(
                                "400 Bad Request",
                                "count must be between 1 and 200",
                            );
                        }
                    },
                };
                match self
                    .account_manager
                    .request_chat_history(account_id, jid, count)
                    .await
                {
                    Ok(anchor) => json_response(
                        "202 Accepted",
                        &serde_json::json!({
                            "requested": true,
                            "anchor_message_id": anchor.message_id,
                            "anchor_timestamp_ms": anchor.timestamp_ms,
                        }),
                    ),
                    Err(e) => chat_error_response(&e)
                        .unwrap_or_else(|| error_response("502 Bad Gateway", &e.to_string())),
                }
            }
            ("GET", ["avatar"]) => {
                let avatar = self
                    .account_manager
                    .chat_avatar_url(account_id, jid, false)
                    .await
                    .unwrap_or(None);
                json_response(
                    "200 OK",
                    &serde_json::json!({ "jid": jid, "avatar_url": avatar }),
                )
            }
            ("GET", ["avatar-image"]) => {
                // A cached URL that stopped loading has expired: look it up once more.
                for refresh in [false, true] {
                    let Some(url) = self
                        .account_manager
                        .chat_avatar_url(account_id, jid, refresh)
                        .await
                        .unwrap_or(None)
                    else {
                        break;
                    };
                    // The tree requests many avatars at once: download off the async workers.
                    let image = tokio::task::spawn_blocking(move || {
                        let mut bytes = Vec::new();
                        let mut resp = ureq::get(&url).call().ok()?;
                        resp.body_mut().as_reader().read_to_end(&mut bytes).ok()?;
                        Some(bytes)
                    })
                    .await;
                    if let Ok(Some(bytes)) = image {
                        return ("200 OK", "image/jpeg", bytes);
                    }
                }
                ("404 Not Found", "text/plain", b"Avatar not found".to_vec())
            }
            _ => error_response("404 Not Found", "Not Found"),
        }
    }

    /// `/api/contact-groups[/:id[/members[/delete]]]`
    fn route_contact_groups(&self, method: &str, path: &str, request_str: &str) -> ApiResponse {
        let archive = self.sidecar.archive();
        let rest = path
            .trim_start_matches("/api/contact-groups")
            .trim_matches('/');
        let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        let Some((id_segment, tail)) = segments.split_first() else {
            return match method {
                "GET" => match archive.list_contact_groups() {
                    Ok(groups) => json_response("200 OK", &serde_json::json!({ "groups": groups })),
                    Err(e) => archive_error_response(e),
                },
                "POST" => {
                    let body = request_json(request_str).unwrap_or_default();
                    let name = body
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let description = body.get("description").and_then(|v| v.as_str());
                    let color = body.get("color").and_then(|v| v.as_str());
                    match archive.create_contact_group(name, description, color, now_secs()) {
                        Ok(group) => json_response(
                            "200 OK",
                            &serde_json::json!({ "success": true, "group": group }),
                        ),
                        Err(e) => archive_error_response(e),
                    }
                }
                _ => error_response("405 Method Not Allowed", "Method not allowed"),
            };
        };
        let Ok(group_id) = id_segment.parse::<i64>() else {
            return error_response("400 Bad Request", "Invalid group ID");
        };

        match (method, tail) {
            ("GET", []) => match archive.get_contact_group(group_id) {
                Ok(Some(group)) => json_response("200 OK", &serde_json::json!({ "group": group })),
                Ok(None) => error_response(
                    "404 Not Found",
                    &format!("Contact group #{group_id} not found"),
                ),
                Err(e) => archive_error_response(e),
            },
            ("PUT" | "PATCH", []) => {
                let body = request_json(request_str).unwrap_or_default();
                let name = body.get("name").and_then(|v| v.as_str());
                // `"description": null` clears the description; `"color": null` (or "") goes
                // back to the automatic color.
                let description = body
                    .get("description")
                    .map(|v| v.as_str().unwrap_or_default());
                let color = body.get("color").map(|v| v.as_str().unwrap_or_default());
                match archive.update_contact_group(group_id, name, description, color, now_secs()) {
                    Ok(group) => json_response(
                        "200 OK",
                        &serde_json::json!({ "success": true, "group": group }),
                    ),
                    Err(e) => archive_error_response(e),
                }
            }
            ("DELETE", []) => match archive.delete_contact_group(group_id) {
                Ok(()) => json_response("200 OK", &serde_json::json!({ "success": true })),
                Err(e) => archive_error_response(e),
            },
            ("POST", ["members"]) | ("DELETE", ["members"]) | ("POST", ["members", "delete"]) => {
                let body = request_json(request_str).unwrap_or_default();
                let contact_ids: Vec<String> = body
                    .get("contact_ids")
                    .and_then(|v| v.as_array())
                    .map(|items| items.iter().filter_map(json_string).collect())
                    .unwrap_or_default();
                if contact_ids.is_empty() {
                    return error_response("400 Bad Request", "No contact_ids provided");
                }
                let adding = method == "POST" && tail.len() == 1;
                let result = if adding {
                    archive.add_contacts_to_group(group_id, &contact_ids, now_secs())
                } else {
                    archive.remove_contacts_from_group(group_id, &contact_ids, now_secs())
                };
                match result {
                    Ok(change) => json_response(
                        "200 OK",
                        &serde_json::json!({
                            "success": true,
                            (if adding { "added" } else { "removed" }): change.changed,
                            "unresolved": change.unresolved,
                        }),
                    ),
                    Err(e) => archive_error_response(e),
                }
            }
            _ => error_response("404 Not Found", "Not Found"),
        }
    }

    /// `POST /api/contacts/delete` (or `DELETE /api/contacts`) with `{ "contact_ids": [...] }`
    fn delete_contacts_api(&self, request_str: &str) -> ApiResponse {
        let body = request_json(request_str).unwrap_or_default();
        let contact_ids: Vec<String> = body
            .get("contact_ids")
            .and_then(|v| v.as_array())
            .map(|items| items.iter().filter_map(json_string).collect())
            .unwrap_or_default();
        if contact_ids.is_empty() {
            return error_response("400 Bad Request", "No contact_ids provided");
        }
        match self.sidecar.archive().delete_contacts(&contact_ids) {
            Ok(deletion) => json_response(
                "200 OK",
                &serde_json::json!({
                    "success": true,
                    "deleted": deletion.deleted,
                    "unresolved": deletion.unresolved,
                }),
            ),
            Err(e) => archive_error_response(e),
        }
    }

    /// `POST /api/contacts/import`
    fn import_contacts_api(&self, request_str: &str) -> ApiResponse {
        let Some(body) = request_json(request_str) else {
            return error_response("400 Bad Request", "Request body must be JSON");
        };
        let Some(items) = body.get("contacts").and_then(|v| v.as_array()) else {
            return error_response("400 Bad Request", "'contacts' must be an array");
        };
        let entries: Vec<crate::archive::ContactImportEntry> = items
            .iter()
            .map(|item| crate::archive::ContactImportEntry {
                phone_number: item
                    .get("phone_number")
                    .or_else(|| item.get("phone"))
                    .and_then(json_string)
                    .unwrap_or_default(),
                name: item.get("name").and_then(json_string),
            })
            .collect();
        let group_id = match body.get("group_id").filter(|v| !v.is_null()) {
            Some(v) => match json_i64(v) {
                Some(id) => Some(id),
                None => return error_response("400 Bad Request", "Invalid group_id"),
            },
            None => None,
        };
        let options = crate::archive::ContactImportOptions {
            default_country_code: body.get("default_country_code").and_then(json_string),
            account_id: body.get("account_id").and_then(json_string),
            group_id,
            new_group_name: body.get("new_group_name").and_then(json_string),
        };
        match self
            .sidecar
            .archive()
            .import_contacts(&entries, &options, now_secs())
        {
            Ok(result) => json_response(
                "200 OK",
                &serde_json::json!({
                    "success": true,
                    "imported": result.imported,
                    "invalid": result.invalid,
                    "group": result.group,
                }),
            ),
            Err(e) => archive_error_response(e),
        }
    }

    /// `GET /api/campaigns/:id/custom-fields`
    fn campaign_custom_fields_api(&self, campaign_id: i64) -> ApiResponse {
        let archive = self.sidecar.archive();
        match archive.get_campaign(campaign_id) {
            Ok(Some(_)) => {}
            Ok(None) => {
                return error_response(
                    "404 Not Found",
                    &format!("Campaign #{campaign_id} not found"),
                );
            }
            Err(e) => return archive_error_response(e),
        }
        match archive.campaign_custom_field_keys(campaign_id) {
            Ok(fields) => json_response("200 OK", &serde_json::json!({ "fields": fields })),
            Err(e) => archive_error_response(e),
        }
    }

    /// `GET /api/chats/search?q=…[&account_id=…&kind=…&jid=…&sort=…&limit=…&offset=…]`:
    /// full-text search over stored messages, best match first, or newest first with
    /// `sort=recent`.
    async fn search_chat_messages(&self, uri: &str) -> ApiResponse {
        let kind = match chat_kind_param(uri) {
            Ok(kind) => kind,
            Err(response) => return response,
        };
        let sort = match query_param(uri, &["sort"]).filter(|s| !s.trim().is_empty()) {
            None => MessageSearchSort::default(),
            Some(raw) => match MessageSearchSort::parse(&raw) {
                Some(sort) => sort,
                None => {
                    return error_response(
                        "400 Bad Request",
                        "sort must be 'relevance' or 'recent'",
                    );
                }
            },
        };
        let number = |name: &str, default: usize| match query_param(uri, &[name]) {
            Some(raw) if !raw.trim().is_empty() => raw.trim().parse::<usize>().ok(),
            _ => Some(default),
        };
        let (Some(limit), Some(offset)) = (number("limit", 30), number("offset", 0)) else {
            return error_response("400 Bad Request", "Invalid limit or offset");
        };
        let account_id = query_param(uri, &["account_id", "account"])
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty() && a != "all");
        let jid = query_param(uri, &["jid"])
            .map(|j| j.trim().to_string())
            .filter(|j| !j.is_empty());
        // A LID chat already merged into the person's phone-number chat lives under that.
        let jid = match (&account_id, jid) {
            (Some(account_id), Some(jid)) => Some(
                self.account_manager
                    .resolve_chat_jid(account_id, &jid)
                    .await
                    .unwrap_or(jid),
            ),
            (_, jid) => jid,
        };
        let query = query_param(uri, &["q"]).unwrap_or_default();
        match self.sidecar.archive().search_chat_messages(
            &query,
            account_id.as_deref(),
            kind,
            jid.as_deref(),
            sort,
            limit.clamp(1, 100),
            offset,
        ) {
            Ok(page) => json_response("200 OK", &serde_json::json!(page)),
            Err(e) => archive_error_response(e),
        }
    }

    /// `POST /api/campaigns/:id/duplicate` with `{ "include_recipients": bool, "name"?: string }`.
    async fn duplicate_campaign_api(&self, campaign_id: i64, request_str: &str) -> ApiResponse {
        let body = request_json(request_str).unwrap_or_default();
        let Some(include_recipients) = body.get("include_recipients").and_then(|v| v.as_bool())
        else {
            return error_response(
                "400 Bad Request",
                "include_recipients (true or false) is required",
            );
        };
        let name = body.get("name").and_then(|v| v.as_str());
        match self
            .sidecar
            .duplicate_campaign(campaign_id, name, include_recipients)
            .await
        {
            Ok(campaign) => json_response(
                "200 OK",
                &serde_json::json!({ "success": true, "id": campaign.id, "campaign": campaign }),
            ),
            Err(e) => archive_error_response(e),
        }
    }

    /// `GET|POST /api/accounts/:id/profile`: read or update the account's own WhatsApp profile.
    async fn profile_api(
        &self,
        method: &str,
        account_id: &str,
        request_str: &str,
    ) -> ApiResponse {
        let res = match method {
            "GET" => self.account_manager.get_profile(Some(account_id)).await,
            "POST" => {
                let body = request_json(request_str).unwrap_or_default();
                let action = body
                    .get("action")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .trim();
                match action {
                    "set_name" => {
                        let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
                        self.account_manager
                            .set_profile_name(Some(account_id), text)
                            .await
                    }
                    "set_about" => {
                        let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
                        self.account_manager
                            .set_profile_about(Some(account_id), text)
                            .await
                    }
                    "set_photo" => {
                        use base64::Engine as _;
                        let Some(b64) = body.get("photo_b64").and_then(|v| v.as_str()) else {
                            return error_response(
                                "400 Bad Request",
                                "photo_b64 is required for set_photo",
                            );
                        };
                        let Ok(bytes) = base64::prelude::BASE64_STANDARD.decode(b64) else {
                            return error_response("400 Bad Request", "Invalid photo_b64 payload");
                        };
                        self.account_manager
                            .set_profile_photo(Some(account_id), bytes)
                            .await
                    }
                    "remove_photo" => {
                        self.account_manager
                            .remove_profile_photo(Some(account_id))
                            .await
                    }
                    _ => return error_response("400 Bad Request", "Invalid profile action"),
                }
            }
            _ => return error_response("405 Method Not Allowed", "Method not allowed"),
        };
        match res {
            Ok(summary) => json_response("200 OK", &serde_json::json!(summary)),
            Err(e) => chat_error_response(&e)
                .unwrap_or_else(|| error_response("500 Internal Server Error", &e.to_string())),
        }
    }

    /// `PUT /api/accounts/:id/link-history` with `{ "days": n }` sets the history the phone is
    /// asked for when the number is linked: `{ "days", "linked" }`, where `linked` means it
    /// applies at the next link after a pairing reset.
    async fn link_history_api(
        &self,
        method: &str,
        account_id: &str,
        request_str: &str,
    ) -> ApiResponse {
        if method != "PUT" {
            return error_response("405 Method Not Allowed", "Method not allowed");
        }
        let days = request_json(request_str)
            .and_then(|body| body.get("days").and_then(json_i64))
            .and_then(|d| u32::try_from(d).ok());
        let Some(days) = days else {
            return error_response("400 Bad Request", "days must be a whole number of days");
        };
        match self
            .account_manager
            .set_link_history_days(account_id, days)
            .await
        {
            Ok(link) => json_response("200 OK", &serde_json::json!(link)),
            Err(e) => match chat_error_response(&e) {
                Some(response) => response,
                None => error_response("500 Internal Server Error", &e.to_string()),
            },
        }
    }

    /// `POST /api/accounts/:id/history/full-sync` with `{ "from"?: unix seconds, "days"?: n }`
    /// asks the phone for a full history sync (202 with the request); `GET` reads the latest
    /// request. Both answer `{ "request": … }`.
    async fn full_history_sync_api(
        &self,
        method: &str,
        account_id: &str,
        request_str: &str,
    ) -> ApiResponse {
        let result = match method {
            "GET" => self
                .account_manager
                .latest_full_history_sync(account_id)
                .map(|request| ("200 OK", serde_json::json!({ "request": request }))),
            "POST" => {
                let body = request_json(request_str).unwrap_or_default();
                let number = |key: &str| match body.get(key) {
                    None | Some(serde_json::Value::Null) => Ok(None),
                    Some(value) => json_i64(value).filter(|n| *n > 0).map(Some).ok_or(()),
                };
                let Ok(from) = number("from") else {
                    return error_response(
                        "400 Bad Request",
                        "from must be a unix timestamp in seconds",
                    );
                };
                let max = crate::whatsapp::MAX_FULL_SYNC_DAYS;
                let days = match number("days") {
                    Ok(days) if days.is_none_or(|d| d <= i64::from(max)) => days,
                    _ => {
                        return error_response(
                            "400 Bad Request",
                            &format!("days must be between 1 and {max}"),
                        );
                    }
                };
                self.account_manager
                    .request_full_history_sync(
                        account_id,
                        from.map(|f| f as u64),
                        days.map(|d| d as u32),
                    )
                    .await
                    .map(|request| ("202 Accepted", serde_json::json!({ "request": request })))
            }
            _ => return error_response("405 Method Not Allowed", "Method not allowed"),
        };
        match result {
            Ok((status, body)) => json_response(status, &body),
            Err(e) => match chat_error_response(&e) {
                Some(response) => response,
                None if e.downcast_ref::<crate::archive::ArchiveError>().is_some() => {
                    archive_error_response(e)
                }
                None => error_response("502 Bad Gateway", &e.to_string()),
            },
        }
    }

    /// `POST|PUT /api/campaigns/:id/recipients`: explicit recipients and/or a whole contact group.
    async fn add_campaign_recipients_api(
        &self,
        campaign_id: i64,
        request_str: &str,
    ) -> ApiResponse {
        let body = request_json(request_str).unwrap_or_default();
        let default_country_code = match body.get("default_country_code").and_then(json_string) {
            Some(raw) if !raw.trim().is_empty() => match crate::pacing::parse_country_code(&raw) {
                Some(code) => Some(code),
                None => {
                    return error_response(
                        "400 Bad Request",
                        &format!(
                            "Invalid default country code '{raw}' (expected 1-3 digits, e.g. 62)"
                        ),
                    );
                }
            },
            _ => None,
        };

        let mut recipients: Vec<crate::archive::NewRecipient> = Vec::new();
        let mut invalid: Vec<crate::archive::InvalidPhoneEntry> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let items = body.get("recipients").and_then(|v| v.as_array());
        for (row, item) in items.into_iter().flatten().enumerate() {
            let phone = item
                .get("phone_number")
                .or_else(|| item.get("phone"))
                .and_then(json_string)
                .unwrap_or_default();
            let jid = item.get("jid").and_then(|v| v.as_str()).unwrap_or_default();
            let display_name = item
                .get("display_name")
                .or_else(|| item.get("name"))
                .and_then(|v| v.as_str())
                .map(ToString::to_string);
            let custom_fields_json = match item.get("custom_fields").filter(|v| !v.is_null()) {
                Some(serde_json::Value::String(s)) => Some(s.clone()),
                Some(other) => Some(other.to_string()),
                None => item
                    .get("custom_fields_json")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string),
            };
            match crate::import::prepare_recipient(
                &phone,
                jid,
                display_name,
                custom_fields_json,
                default_country_code.as_deref(),
            ) {
                Ok(r) => {
                    if seen.insert(r.jid.clone()) {
                        recipients.push(r);
                    }
                }
                Err(reason) => invalid.push(crate::archive::InvalidPhoneEntry {
                    row,
                    phone: if phone.is_empty() {
                        jid.to_string()
                    } else {
                        phone
                    },
                    reason,
                }),
            }
        }

        let archive = self.sidecar.archive();
        let group_id = match (
            body.get("group_id").filter(|v| !v.is_null()),
            body.get("group_name").and_then(json_string),
        ) {
            (Some(v), _) => match json_i64(v) {
                Some(id) => Some(id),
                None => return error_response("400 Bad Request", "Invalid group_id"),
            },
            (None, Some(name)) if !name.trim().is_empty() => {
                match archive.find_contact_group_by_name(&name) {
                    Ok(Some(group)) => Some(group.id),
                    Ok(None) => {
                        return error_response(
                            "404 Not Found",
                            &format!("Contact group '{}' not found", name.trim()),
                        );
                    }
                    Err(e) => return archive_error_response(e),
                }
            }
            _ => None,
        };
        if let Some(gid) = group_id {
            match archive.group_members_as_recipients(gid) {
                Ok(members) => {
                    recipients.extend(members.into_iter().filter(|r| seen.insert(r.jid.clone())))
                }
                Err(e) => return archive_error_response(e),
            }
        }

        match self
            .sidecar
            .add_campaign_recipients(campaign_id, &recipients)
            .await
        {
            Ok(outcome) => json_response(
                "200 OK",
                &serde_json::json!({
                    "success": true,
                    "added": outcome.added,
                    "invalid": invalid,
                    "seeded": outcome.seeded,
                }),
            ),
            Err(e) => error_response("400 Bad Request", &e.to_string()),
        }
    }
}

/// Maps typed chat errors: offline 409, no anchor 422, send blocked 403 (with `reason`), not
/// found 404, fetch failed 502, a delete or edit WhatsApp does not allow (`not_allowed`) or no
/// longer allows (`too_old`) 409, an invalid request 400. `None` for any other error.
fn chat_error_response(err: &anyhow::Error) -> Option<ApiResponse> {
    use crate::whatsapp::ChatError;
    let group_err = err.downcast_ref::<ChatError>()?;
    let error = group_err.to_string();
    let code = group_err.code();
    let coded =
        |status| json_response(status, &serde_json::json!({ "error": error, "code": code }));
    Some(match group_err {
        ChatError::Offline | ChatError::NotAllowed(_) | ChatError::TooOld(_) => {
            coded("409 Conflict")
        }
        ChatError::NoAnchor => coded("422 Unprocessable Entity"),
        ChatError::Invalid(_) => coded("400 Bad Request"),
        ChatError::SendBlocked(reason) => json_response(
            "403 Forbidden",
            &serde_json::json!({ "error": error, "code": code, "reason": reason.as_str() }),
        ),
        ChatError::NotFound(_) => error_response("404 Not Found", &error),
        ChatError::FetchFailed(_) => error_response("502 Bad Gateway", &error),
        ChatError::NotSupported(_) => coded("501 Not Implemented"),
    })
}

/// The `Content-Type` for a stored attachment's MIME type (responses need a static string).
fn static_mime(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim() {
        "image/jpeg" => "image/jpeg",
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        "image/gif" => "image/gif",
        "video/mp4" => "video/mp4",
        "video/3gpp" => "video/3gpp",
        "video/quicktime" => "video/quicktime",
        "video/webm" => "video/webm",
        "audio/ogg" => "audio/ogg",
        "audio/mpeg" => "audio/mpeg",
        "audio/mp4" => "audio/mp4",
        "application/pdf" => "application/pdf",
        other if other.starts_with("image/") => "image/jpeg",
        other if other.starts_with("video/") => "video/mp4",
        _ => "application/octet-stream",
    }
}

/// The optional `link_history_days` of an account add or pairing reset body; a 400 response
/// when it is not a whole number of days (the range is checked by the account manager).
fn link_history_days_param(request_str: &str) -> Result<Option<u32>, ApiResponse> {
    let value = request_json(request_str).and_then(|body| body.get("link_history_days").cloned());
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => json_i64(&value)
            .and_then(|d| u32::try_from(d).ok())
            .map(Some)
            .ok_or_else(|| {
                error_response(
                    "400 Bad Request",
                    "link_history_days must be a whole number of days",
                )
            }),
    }
}

/// The JSON request body (everything after the header block), if it parses.
fn request_json(request_str: &str) -> Option<serde_json::Value> {
    let (_, body) = request_str.split_once("\r\n\r\n")?;
    serde_json::from_str(body.trim_end_matches('\0')).ok()
}

/// The optional `kind` query parameter (`group` or `personal`); a 400 response for others.
fn chat_kind_param(uri: &str) -> Result<Option<ChatKind>, ApiResponse> {
    match query_param(uri, &["kind"]).filter(|k| !k.trim().is_empty()) {
        None => Ok(None),
        Some(raw) => ChatKind::parse(&raw)
            .map(Some)
            .ok_or_else(|| error_response("400 Bad Request", "kind must be 'group' or 'personal'")),
    }
}

/// First query-string value among `names`, percent-decoded.
fn query_param(uri: &str, names: &[&str]) -> Option<String> {
    let (_, query) = uri.split_once('?')?;
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        names.contains(&key).then(|| percent_decode_str(value))
    })
}

/// A JSON string, or a number rendered as text (spreadsheet cells often arrive as numbers).
fn json_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn json_i64(value: &serde_json::Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
}

fn json_response(status: &'static str, value: &serde_json::Value) -> ApiResponse {
    (
        status,
        "application/json",
        serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec()),
    )
}

fn error_response(status: &'static str, message: &str) -> ApiResponse {
    json_response(status, &serde_json::json!({ "error": message }))
}

/// Maps typed archive errors to 404 / 409 / 400 and anything else to 500.
fn archive_error_response(err: anyhow::Error) -> ApiResponse {
    use crate::archive::ArchiveError;
    let status = match err.downcast_ref::<ArchiveError>() {
        Some(ArchiveError::NotFound(_)) => "404 Not Found",
        Some(ArchiveError::Conflict(_)) => "409 Conflict",
        Some(ArchiveError::Invalid(_)) => "400 Bad Request",
        None => "500 Internal Server Error",
    };
    error_response(status, &err.to_string())
}
fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn percent_decode_str(input: &str) -> String {
    let replaced = input.replace('+', " ");
    let mut bytes = Vec::new();
    let mut chars = replaced.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let h1 = chars.next();
            let h2 = chars.next();
            if let (Some(c1), Some(c2)) = (h1, h2) {
                let hex_str = format!("{}{}", c1, c2);
                if let Ok(b) = u8::from_str_radix(&hex_str, 16) {
                    bytes.push(b);
                    continue;
                }
            }
        }
        let mut b = [0u8; 4];
        let s = c.encode_utf8(&mut b);
        bytes.extend_from_slice(s.as_bytes());
    }
    String::from_utf8_lossy(&bytes).to_string()
}

pub fn percent_encode_str(input: &str) -> String {
    let mut encoded = String::new();
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{:02X}", b));
        }
    }
    encoded
}
fn get_content_type(path: &str) -> &'static str {
    if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if path.ends_with(".js") {
        "application/javascript; charset=utf-8"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".ico") {
        "image/x-icon"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".woff2") {
        "font/woff2"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::Archive;
    use serde_json::{Value, json};

    async fn dashboard() -> (WebDashboard, Archive, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path().join("archive.db")).unwrap();
        let account_manager = AccountManager::init(dir.path().to_path_buf(), archive.clone())
            .await
            .unwrap();
        let (sidecar, _worker) = SidecarHandle::new(archive.clone(), account_manager.clone());
        let web = WebDashboard::new(
            account_manager,
            Arc::new(sidecar),
            0,
            dir.path().to_path_buf(),
        );
        (web, archive, dir)
    }

    /// Routes a request in-process, exactly as the TCP loop does.
    async fn call(
        web: &WebDashboard,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (String, Value) {
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let request = format!(
            "{method} {uri} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let (status, _, bytes) = web.route_request(method, uri, &request).await;
        (
            status.to_string(),
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn test_contact_group_routes() {
        let (web, _archive, _dir) = dashboard().await;

        let (status, created) = call(
            &web,
            "POST",
            "/api/contact-groups",
            Some(json!({ "name": "VIP", "description": "Top buyers" })),
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(created["success"], true);
        assert_eq!(created["group"]["member_count"], 0);
        let id = created["group"]["id"].as_i64().unwrap();

        let (status, dup) = call(
            &web,
            "POST",
            "/api/contact-groups",
            Some(json!({ "name": "vip" })),
        )
        .await;
        assert_eq!(status, "409 Conflict");
        assert!(dup["error"].as_str().unwrap().contains("already exists"));
        let (status, _) = call(
            &web,
            "POST",
            "/api/contact-groups",
            Some(json!({ "name": " " })),
        )
        .await;
        assert_eq!(status, "400 Bad Request");
        call(
            &web,
            "POST",
            "/api/contact-groups",
            Some(json!({ "name": "alpha" })),
        )
        .await;

        let (status, list) = call(&web, "GET", "/api/contact-groups", None).await;
        assert_eq!(status, "200 OK");
        let names: Vec<&str> = list["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["alpha", "VIP"]);

        let group_uri = format!("/api/contact-groups/{id}");
        let (status, renamed) = call(
            &web,
            "PUT",
            &group_uri,
            Some(json!({ "name": "Gold", "description": null })),
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(renamed["group"]["name"], "Gold");
        assert_eq!(renamed["group"]["description"], Value::Null);
        let (status, _) = call(
            &web,
            "PUT",
            "/api/contact-groups/999",
            Some(json!({ "name": "x" })),
        )
        .await;
        assert_eq!(status, "404 Not Found");
        let (status, _) = call(
            &web,
            "PUT",
            "/api/contact-groups/abc",
            Some(json!({ "name": "x" })),
        )
        .await;
        assert_eq!(status, "400 Bad Request");

        let members_uri = format!("/api/contact-groups/{id}/members");
        let (status, added) = call(
            &web,
            "POST",
            &members_uri,
            Some(json!({ "contact_ids": ["+62 812-3456-789", 447911123456_i64, "nope"] })),
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(added["added"], 2);
        assert_eq!(added["unresolved"], json!(["nope"]));
        let (status, _) = call(
            &web,
            "POST",
            &members_uri,
            Some(json!({ "contact_ids": [] })),
        )
        .await;
        assert_eq!(status, "400 Bad Request");

        let (status, filtered) = call(
            &web,
            "GET",
            &format!("/api/contacts?group_id={id}&limit=10"),
            None,
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(filtered["total"], 2);
        assert_eq!(
            filtered["contacts"][0]["groups"],
            json!([{ "id": id, "name": "Gold" }])
        );
        let (status, _) = call(&web, "GET", "/api/contacts?group_id=abc", None).await;
        assert_eq!(status, "400 Bad Request");

        let (status, removed) = call(
            &web,
            "DELETE",
            &members_uri,
            Some(json!({ "contact_ids": ["+628123456789"] })),
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(removed["removed"], 1);
        let (status, removed) = call(
            &web,
            "POST",
            &format!("{members_uri}/delete"),
            Some(json!({ "contact_ids": ["447911123456@s.whatsapp.net"] })),
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(removed["removed"], 1);

        call(
            &web,
            "POST",
            &members_uri,
            Some(json!({ "contact_ids": ["+628123456789"] })),
        )
        .await;
        let (status, deleted) = call(&web, "DELETE", &group_uri, None).await;
        assert_eq!(status, "200 OK");
        assert_eq!(deleted, json!({ "success": true }));
        let (status, _) = call(&web, "DELETE", &group_uri, None).await;
        assert_eq!(status, "404 Not Found");

        // Contacts survive the group deletion and carry no stale tags.
        let (_, all) = call(&web, "GET", "/api/contacts", None).await;
        assert_eq!(all["total"], 2);
        assert!(
            all["contacts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["groups"] == json!([]))
        );

        // Deleting contacts: both route forms, unknown refs reported, empty body rejected.
        let (status, res) = call(
            &web,
            "POST",
            "/api/contacts/delete",
            Some(json!({ "contact_ids": ["+62 812-3456-789", "nope"] })),
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(res["deleted"], 1);
        assert_eq!(res["unresolved"], json!(["nope"]));
        let (status, res) = call(
            &web,
            "DELETE",
            "/api/contacts",
            Some(json!({ "contact_ids": ["447911123456@s.whatsapp.net"] })),
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(res["deleted"], 1);
        let (status, _) = call(&web, "POST", "/api/contacts/delete", Some(json!({}))).await;
        assert_eq!(status, "400 Bad Request");
        let (_, all) = call(&web, "GET", "/api/contacts", None).await;
        assert_eq!(all["total"], 0);
    }

    #[tokio::test]
    async fn test_contacts_import_route() {
        let (web, archive, _dir) = dashboard().await;
        archive.add_managed_account("sales", 1).unwrap();

        let (status, res) = call(
            &web,
            "POST",
            "/api/contacts/import",
            Some(json!({
                "contacts": [
                    { "phone_number": "0812-3456-789", "name": "Budi" },
                    { "phone_number": "12" },
                    { "phone_number": 447911123456_i64, "name": "Olivia" },
                ],
                "default_country_code": "62",
                "account_id": "sales",
                "new_group_name": "Webinar 2026",
            })),
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(res["imported"], 2);
        assert_eq!(res["invalid"][0]["row"], 1);
        assert_eq!(res["invalid"][0]["phone"], "12");
        assert_eq!(res["group"]["name"], "Webinar 2026");
        assert_eq!(res["group"]["member_count"], 2);

        let budi = archive.get_contact("+628123456789").unwrap().unwrap();
        assert_eq!(budi.full_name.as_deref(), Some("Budi"));
        let (_, sales) = call(&web, "GET", "/api/contacts?account_id=sales", None).await;
        assert_eq!(sales["total"], 2);
        let (status, counts) = call(&web, "GET", "/api/contacts/accounts", None).await;
        assert_eq!(status, "200 OK");
        assert_eq!(
            counts,
            json!({ "accounts": [{ "account_id": "sales", "contact_count": 2 }] })
        );

        let group_id = res["group"]["id"].as_i64().unwrap();
        for (body, expected) in [
            (
                json!({ "contacts": [], "group_id": group_id, "new_group_name": "X" }),
                "400 Bad Request",
            ),
            (
                json!({ "contacts": [], "new_group_name": "webinar 2026" }),
                "409 Conflict",
            ),
            (
                json!({ "contacts": [], "account_id": "ghost" }),
                "404 Not Found",
            ),
            (json!({ "contacts": [], "group_id": 999 }), "404 Not Found"),
            (
                json!({ "contacts": [], "default_country_code": "abc" }),
                "400 Bad Request",
            ),
            (json!({ "phone_numbers": [] }), "400 Bad Request"),
        ] {
            let (status, res) = call(&web, "POST", "/api/contacts/import", Some(body)).await;
            assert_eq!(status, expected, "{res}");
        }
    }

    #[tokio::test]
    async fn test_campaign_recipient_routes_seed_and_queue_groups() {
        let (web, archive, _dir) = dashboard().await;
        archive.add_managed_account("sales", 1).unwrap();
        let campaign_id = archive
            .create_campaign("sales", "Promo", "Hi {{name}}", None, 10, 20, None, 1)
            .unwrap();
        let group = archive
            .create_contact_group("Leads", None, None, 1)
            .unwrap();
        archive
            .add_contacts_to_group(group.id, &["+14155552671".to_string()], 1)
            .unwrap();

        let uri = format!("/api/campaigns/{campaign_id}/recipients");
        let (status, res) = call(
            &web,
            "POST",
            &uri,
            Some(json!({
                "recipients": [
                    { "phone_number": "0812-3456-789", "display_name": "Budi", "custom_fields": { "invoice_no": "INV-1" } },
                    { "phone_number": "bad" },
                    { "phone_number": "+447911123456", "custom_fields_json": "{\"company\":\"ACME\"}" },
                ],
                "default_country_code": "62",
                "group_name": "leads",
            })),
        )
        .await;
        assert_eq!(status, "200 OK", "{res}");
        assert_eq!(res["added"], 3);
        assert_eq!(res["seeded"], 2);
        assert_eq!(res["invalid"][0]["row"], 1);
        assert_eq!(res["invalid"][0]["reason"], "Phone number contains letters");

        let queued = archive
            .list_recipients_for_campaign(campaign_id, None, None, 10, 0)
            .unwrap();
        assert_eq!(queued.len(), 3);
        assert_eq!(
            queued[0].custom_fields_json.as_deref(),
            Some(r#"{"invoice_no":"INV-1"}"#)
        );
        let (_, sales) = call(&web, "GET", "/api/contacts?account_id=sales", None).await;
        assert_eq!(sales["total"], 3);

        let (status, fields) = call(
            &web,
            "GET",
            &format!("/api/campaigns/{campaign_id}/custom-fields"),
            None,
        )
        .await;
        assert_eq!(status, "200 OK");
        assert_eq!(fields, json!({ "fields": ["company", "invoice_no"] }));
        let (status, _) = call(&web, "GET", "/api/campaigns/999/custom-fields", None).await;
        assert_eq!(status, "404 Not Found");

        // Group-only add (no recipients array) dedupes against the queue.
        let (status, res) = call(&web, "PUT", &uri, Some(json!({ "group_id": group.id }))).await;
        assert_eq!(status, "200 OK");
        assert_eq!(res["added"], 0);

        let (status, _) = call(&web, "POST", &uri, Some(json!({ "group_name": "missing" }))).await;
        assert_eq!(status, "404 Not Found");
        let (status, _) = call(&web, "POST", &uri, Some(json!({ "group_id": 999 }))).await;
        assert_eq!(status, "404 Not Found");
        let (status, _) = call(
            &web,
            "POST",
            &uri,
            Some(json!({ "recipients": [], "default_country_code": "0" })),
        )
        .await;
        assert_eq!(status, "400 Bad Request");
    }

    #[tokio::test]
    async fn test_group_chat_routes() {
        use crate::archive::{
            ChatMessageRow, Contact, GroupChatMetadata, GroupChatOverview, GroupChatParticipantRow,
            MessageOrigin, MessageStatus, ReceiptKind,
        };

        let (web, archive, _dir) = dashboard().await;
        // A managed account without a running engine: disconnected, served from the cache.
        archive.add_managed_account("work", 1).unwrap();
        let jid = "120363000000000001@g.us";
        let meta = GroupChatMetadata {
            overview: GroupChatOverview {
                jid: jid.to_string(),
                subject: Some("Family".to_string()),
                participant_count: Some(2),
                ..Default::default()
            },
            description: Some("Weekend plans".to_string()),
            creator: Some("628111@s.whatsapp.net".to_string()),
            self_role: Some("member"),
            ..Default::default()
        };
        let participant = |jid: &str, phone: &str, role| GroupChatParticipantRow {
            jid: jid.to_string(),
            phone_number: Some(phone.to_string()),
            role,
        };
        archive
            .replace_group_chat_metadata(
                "work",
                &meta,
                &[
                    participant("628222@s.whatsapp.net", "+628222", "member"),
                    participant("628111@s.whatsapp.net", "+628111", "superadmin"),
                ],
                now_secs(),
            )
            .unwrap();
        archive
            .upsert_contact(&Contact {
                id: "628111@s.whatsapp.net".to_string(),
                full_name: Some("Budi".to_string()),
                first_name: None,
                push_name: None,
                phone_number: Some("+628111".to_string()),
                avatar_url: None,
                updated_at: 1,
                groups: Vec::new(),
            })
            .unwrap();
        let message = |id: &str, ts: i64, thumbnail: Option<Vec<u8>>| ChatMessageRow {
            chat_jid: jid.to_string(),
            message_id: id.to_string(),
            sender_jid: Some("628111@s.whatsapp.net".to_string()),
            push_name: Some("budi".to_string()),
            from_me: false,
            timestamp_ms: ts,
            kind: if thumbnail.is_some() { "image" } else { "text" },
            body: Some(format!("hello {id}")),
            file_name: None,
            mime_type: None,
            thumbnail,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            raw: None,
            origin: MessageOrigin::Live,
            status: None,
            receipts: Vec::new(),
            child_of: None,
            deleted: None,
            edited_ms: None,
        };
        archive
            .insert_chat_messages(
                "work",
                &[
                    message("m1", 1_000, None),
                    message("m2", 2_000, Some(vec![1, 2, 3])),
                ],
            )
            .unwrap();

        let (status, list) = call(&web, "GET", "/api/chats?refresh=1", None).await;
        assert_eq!(status, "200 OK");
        assert_eq!(list["total"], 1);
        assert_eq!(list["refresh_errors"], json!([]));
        let group = &list["chats"][0];
        assert_eq!(group["kind"], "group");
        assert_eq!(group["account_id"], "work");
        assert_eq!(group["subject"], "Family");
        assert_eq!(group["self_role"], "member");
        assert_eq!(group["message_count"], 2);
        assert_eq!(group["last_message_at"], 2_000);
        assert_eq!(group["left_at"], Value::Null);
        assert_eq!(group["unread_count"], 2);
        assert_eq!(group["marked_unread"], false);
        assert_eq!(group["read_upto_ms"], Value::Null);
        let (_, other) = call(&web, "GET", "/api/chats?account_id=sales", None).await;
        assert_eq!(other["total"], 0);

        let base = format!("/api/chats/work/{}", percent_encode_str(jid));
        let (status, _) = call(
            &web,
            "GET",
            &format!("{base}/messages/m2/media?quality=4k"),
            None,
        )
        .await;
        assert_eq!(status, "400 Bad Request");
        let (status, detail) = call(&web, "GET", &base, None).await;
        assert_eq!(status, "200 OK", "{detail}");
        assert_eq!(detail["jid"], jid);
        assert_eq!(detail["kind"], "group");
        assert_eq!(detail["connected"], false);
        assert_eq!(detail["send_block_reason"], "offline");
        assert_eq!(detail["fetch_error"], Value::Null);
        assert_eq!(detail["description"], "Weekend plans");
        assert_eq!(detail["creator_name"], "Budi");
        assert_eq!(detail["creator_phone"], "+628111");
        assert!(detail["metadata_fetched_at"].is_i64());
        let participants = detail["participants"].as_array().unwrap();
        assert_eq!(participants.len(), 2);
        assert_eq!(participants[0]["role"], "superadmin");
        assert_eq!(participants[0]["display_name"], "Budi");
        assert_eq!(participants[1]["display_name"], Value::Null);
        let (status, _) = call(
            &web,
            "GET",
            "/api/chats/work/120363999999999999%40g.us",
            None,
        )
        .await;
        assert_eq!(status, "404 Not Found");
        let (status, _) = call(&web, "GET", "/api/chats/work/628111", None).await;
        assert_eq!(status, "400 Bad Request");

        let (status, page) = call(&web, "GET", &format!("{base}/messages?limit=1"), None).await;
        assert_eq!(status, "200 OK");
        assert_eq!(page["has_more"], true);
        let newest = &page["messages"][0];
        assert_eq!(newest["message_id"], "m2");
        assert_eq!(newest["kind"], "image");
        assert_eq!(newest["thumbnail"], "data:image/jpeg;base64,AQID");
        assert_eq!(newest["sender_name"], "Budi");
        assert_eq!(newest["sender_phone"], "+628111");
        assert_eq!(newest["origin"], "live");
        assert_eq!(newest["status"], Value::Null);
        assert_eq!(newest["receipts"], Value::Null);
        assert!(page["now_ms"].as_i64().unwrap() > 0);
        let (_, older) = call(&web, "GET", &format!("{base}/messages?before=2000"), None).await;
        assert_eq!(older["messages"][0]["message_id"], "m1");
        assert_eq!(older["has_more"], false);
        let (_, newer) = call(&web, "GET", &format!("{base}/messages?after=1000"), None).await;
        assert_eq!(newer["messages"].as_array().unwrap().len(), 1);
        let (status, _) = call(&web, "GET", &format!("{base}/messages?limit=x"), None).await;
        assert_eq!(status, "400 Bad Request");
        assert!(!page.as_object().unwrap().contains_key("anchor_id"));

        let (status, around) = call(
            &web,
            "GET",
            &format!("{base}/messages?around=m1&limit=1"),
            None,
        )
        .await;
        assert_eq!(status, "200 OK", "{around}");
        assert_eq!(around["messages"][0]["message_id"], "m1");
        assert_eq!(around["anchor_id"], around["messages"][0]["id"]);
        assert_eq!(around["has_more_before"], false);
        assert_eq!(around["has_more_after"], true);
        let (_, by_time) = call(
            &web,
            "GET",
            &format!("{base}/messages?around_ms=1500&limit=2"),
            None,
        )
        .await;
        assert_eq!(by_time["messages"][0]["message_id"], "m2");
        assert_eq!(by_time["anchor_id"], by_time["messages"][1]["id"]);
        let (status, missing) =
            call(&web, "GET", &format!("{base}/messages?around=nope"), None).await;
        assert_eq!(status, "404 Not Found");
        assert_eq!(missing["error"], "Message not found");
        for query in [
            "around=m1&before=2000",
            "around=m1&around_ms=1",
            "around_ms=x",
        ] {
            let (status, _) = call(&web, "GET", &format!("{base}/messages?{query}"), None).await;
            assert_eq!(status, "400 Bad Request", "{query}");
        }

        let (status, found) = call(&web, "GET", "/api/chats/search?q=hello+m1", None).await;
        assert_eq!(status, "200 OK", "{found}");
        assert_eq!(found["has_more"], false);
        let hit = &found["hits"][0];
        assert_eq!(hit["message_id"], "m1");
        assert_eq!(hit["account_id"], "work");
        assert_eq!(hit["chat_jid"], jid);
        assert_eq!(hit["chat_kind"], "group");
        assert_eq!(hit["chat_title"], "Family");
        assert_eq!(hit["sender_name"], "Budi");
        assert_eq!(hit["snippet"], "\u{2}hello\u{3} \u{2}m1\u{3}");
        let (_, paged) = call(&web, "GET", "/api/chats/search?q=hello&limit=1", None).await;
        assert_eq!(paged["hits"].as_array().unwrap().len(), 1);
        assert_eq!(paged["has_more"], true);
        let in_chat = format!(
            "/api/chats/search?q=hello&account_id=work&jid={}",
            percent_encode_str(jid)
        );
        let (_, scoped) = call(&web, "GET", &in_chat, None).await;
        assert_eq!(scoped["hits"].as_array().unwrap().len(), 2);
        let (status, recent) = call(&web, "GET", &format!("{in_chat}&sort=recent"), None).await;
        assert_eq!(status, "200 OK", "{recent}");
        assert_eq!(recent["hits"][0]["message_id"], "m2");
        assert_eq!(recent["hits"][1]["message_id"], "m1");
        let (status, _) = call(&web, "GET", &format!("{in_chat}&sort=relevance"), None).await;
        assert_eq!(status, "200 OK");
        let (_, personal) =
            call(&web, "GET", "/api/chats/search?q=hello&kind=personal", None).await;
        assert_eq!(personal["hits"], json!([]));
        for uri in [
            "/api/chats/search",
            "/api/chats/search?q=h",
            "/api/chats/search?q=hello&kind=channel",
            "/api/chats/search?q=hello&limit=x",
            "/api/chats/search?q=hello&sort=oldest",
        ] {
            let (status, _) = call(&web, "GET", uri, None).await;
            assert_eq!(status, "400 Bad Request", "{uri}");
        }
        let (status, _) = call(&web, "POST", "/api/chats/search?q=hello", None).await;
        assert_eq!(status, "405 Method Not Allowed");

        let sync = format!("{base}/history/sync");
        let (status, res) = call(&web, "POST", &sync, Some(json!({ "count": 10 }))).await;
        assert_eq!(status, "409 Conflict");
        assert_eq!(res["code"], "offline");
        let (status, _) = call(&web, "POST", &sync, Some(json!({ "count": 500 }))).await;
        assert_eq!(status, "400 Bad Request");
        let ghost = format!("/api/chats/ghost/{}/history/sync", percent_encode_str(jid));
        let (status, _) = call(&web, "POST", &ghost, None).await;
        assert_eq!(status, "404 Not Found");

        // Own messages show their ticks; a `changed_since` poll gets the ones that changed.
        let (_, before) = call(&web, "GET", &format!("{base}/messages?limit=1"), None).await;
        let mut own = message("o1", 3_000, None);
        own.from_me = true;
        own.origin = MessageOrigin::Sent;
        own.status = Some(MessageStatus::Sent);
        archive.insert_chat_messages("work", &[own]).unwrap();
        archive
            .apply_member_receipts(
                "work",
                jid,
                "628222@s.whatsapp.net",
                &["o1".to_string()],
                ReceiptKind::Read,
                4_000,
            )
            .unwrap();
        let (status, changes) = call(
            &web,
            "GET",
            &format!("{base}/messages?changed_since={}", before["now_ms"]),
            None,
        )
        .await;
        assert_eq!(status, "200 OK", "{changes}");
        assert_eq!(changes["messages"].as_array().unwrap().len(), 1);
        let own = &changes["messages"][0];
        assert_eq!(own["message_id"], "o1");
        assert_eq!(own["status"], "read");
        assert_eq!(
            own["receipts"],
            json!({ "delivered": 1, "read": 1, "played": 0, "total": 1 })
        );
        assert!(changes["now_ms"].as_i64() >= before["now_ms"].as_i64());
        for query in [
            "changed_since=1&before=5",
            "changed_since=1&around=o1",
            "changed_since=x",
        ] {
            let (status, _) = call(&web, "GET", &format!("{base}/messages?{query}"), None).await;
            assert_eq!(status, "400 Bad Request", "{query}");
        }

        let (status, receipts) =
            call(&web, "GET", &format!("{base}/messages/o1/receipts"), None).await;
        assert_eq!(status, "200 OK", "{receipts}");
        assert_eq!(receipts["message_id"], "o1");
        assert_eq!(receipts["total"], 1);
        assert_eq!(
            receipts["members"],
            json!([{
                "jid": "628222@s.whatsapp.net",
                "phone": "+628222",
                "name": null,
                "delivered_ms": null,
                "read_ms": 4_000,
                "played_ms": null,
            }])
        );
        for message_id in ["m1", "nope"] {
            let (status, res) = call(
                &web,
                "GET",
                &format!("{base}/messages/{message_id}/receipts"),
                None,
            )
            .await;
            assert_eq!(status, "404 Not Found", "{message_id}");
            assert!(res["error"].is_string());
        }

        // Marking read or unread needs the account online; nothing changes without it.
        for action in ["read", "unread"] {
            let (status, res) = call(&web, "POST", &format!("{base}/{action}"), None).await;
            assert_eq!(status, "409 Conflict", "{action}");
            assert_eq!(res["code"], "offline");
            let ghost = format!("/api/chats/ghost/{}/{action}", percent_encode_str(jid));
            let (status, _) = call(&web, "POST", &ghost, None).await;
            assert_eq!(status, "404 Not Found", "{action}");
        }
        // The own message read the chat up to it; neither offline action changed it.
        let (_, list) = call(&web, "GET", "/api/chats", None).await;
        let group = &list["chats"][0];
        assert_eq!(group["unread_count"], 0);
        assert_eq!(group["read_upto_ms"], 3_000);
        assert_eq!(group["marked_unread"], false);
    }

    #[tokio::test]
    async fn test_personal_chat_routes() {
        use crate::archive::{
            ChatMessageRow, Contact, GroupChatOverview, MessageOrigin, MessageStatus,
        };

        let (web, archive, _dir) = dashboard().await;
        archive.add_managed_account("work", 1).unwrap();
        let budi = "628111@s.whatsapp.net";
        let siti = "628222@s.whatsapp.net";
        archive
            .sync_group_chat_overviews(
                "work",
                &[GroupChatOverview {
                    jid: "120363000000000001@g.us".to_string(),
                    subject: Some("Family".to_string()),
                    ..Default::default()
                }],
                1,
            )
            .unwrap();
        archive
            .upsert_contact(&Contact {
                id: budi.to_string(),
                full_name: Some("Budi".to_string()),
                first_name: None,
                push_name: None,
                phone_number: Some("+628111".to_string()),
                avatar_url: None,
                updated_at: 1,
                groups: Vec::new(),
            })
            .unwrap();
        let vip = archive.create_contact_group("VIP", None, None, 1).unwrap();
        archive
            .add_contacts_to_group(vip.id, &[budi.to_string()], 1)
            .unwrap();
        let message = |chat: &str, id: &str, ts: i64, origin: MessageOrigin| ChatMessageRow {
            chat_jid: chat.to_string(),
            message_id: id.to_string(),
            sender_jid: Some(chat.to_string()),
            push_name: None,
            from_me: origin == MessageOrigin::Sent,
            timestamp_ms: ts,
            kind: "text",
            body: Some(format!("hello {id}")),
            file_name: None,
            mime_type: None,
            thumbnail: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            raw: None,
            origin,
            status: (origin == MessageOrigin::Sent).then_some(MessageStatus::Sent),
            receipts: Vec::new(),
            child_of: None,
            deleted: None,
            edited_ms: None,
        };
        archive
            .insert_chat_messages(
                "work",
                &[
                    // What a campaign sent, then the reply.
                    message(budi, "c1", 1_000, MessageOrigin::Sent),
                    message(budi, "r1", 2_000, MessageOrigin::Live),
                    message(siti, "s1", 3_000, MessageOrigin::Live),
                ],
            )
            .unwrap();

        let (status, all) = call(&web, "GET", "/api/chats", None).await;
        assert_eq!(status, "200 OK");
        assert_eq!(all["total"], 3);
        let kinds: Vec<&str> = all["chats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["group", "personal", "personal"]);

        let (status, personal) = call(&web, "GET", "/api/chats?kind=personal", None).await;
        assert_eq!(status, "200 OK");
        assert_eq!(personal["total"], 2);
        assert_eq!(personal["refresh_errors"], json!([]));
        assert_eq!(
            personal["chats"][0],
            json!({
                "kind": "personal",
                "account_id": "work",
                "jid": siti,
                "phone_number": "+628222",
                "name": null,
                "avatar_url": null,
                "last_message_at": 3_000,
                "message_count": 1,
                "updated_at": personal["chats"][0]["updated_at"],
                "unread_count": 1,
                "marked_unread": false,
                "read_upto_ms": null,
            })
        );
        assert_eq!(personal["chats"][1]["name"], "Budi");
        let (_, groups) = call(&web, "GET", "/api/chats?kind=group", None).await;
        assert_eq!(groups["total"], 1);
        assert_eq!(groups["chats"][0]["kind"], "group");
        let (_, found) = call(&web, "GET", "/api/chats?kind=personal&query=bud", None).await;
        assert_eq!(found["total"], 1);
        let (status, _) = call(&web, "GET", "/api/chats?kind=channel", None).await;
        assert_eq!(status, "400 Bad Request");

        let base = format!("/api/chats/work/{}", percent_encode_str(budi));
        let (status, detail) = call(&web, "GET", &base, None).await;
        assert_eq!(status, "200 OK", "{detail}");
        assert_eq!(detail["kind"], "personal");
        assert_eq!(detail["name"], "Budi");
        assert_eq!(detail["phone_number"], "+628111");
        assert_eq!(detail["message_count"], 2);
        assert_eq!(
            detail["contact_groups"],
            json!([{ "id": vip.id, "name": "VIP", "color": null }])
        );
        assert_eq!(detail["connected"], false);
        assert_eq!(detail["send_block_reason"], "offline");

        let (_, page) = call(&web, "GET", &format!("{base}/messages"), None).await;
        let origins: Vec<(&str, &str)> = page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["message_id"].as_str().unwrap(),
                    m["origin"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(origins, [("r1", "live"), ("c1", "sent")]);
        assert_eq!(page["messages"][1]["status"], "sent");
        assert_eq!(page["messages"][1]["receipts"], Value::Null);
        // The campaign message read the chat up to it: only the reply is unread.
        assert_eq!(personal["chats"][1]["unread_count"], 1);
        assert_eq!(personal["chats"][1]["read_upto_ms"], 1_000);
        let (status, receipts) =
            call(&web, "GET", &format!("{base}/messages/c1/receipts"), None).await;
        assert_eq!(status, "200 OK");
        assert_eq!(receipts["total"], 1);
        assert_eq!(receipts["members"], json!([]));
        let (status, res) = call(&web, "POST", &format!("{base}/read"), None).await;
        assert_eq!(status, "409 Conflict");
        assert_eq!(res["code"], "offline");
        let (status, res) = call(&web, "POST", &format!("{base}/history/sync"), None).await;
        assert_eq!(status, "409 Conflict");
        assert_eq!(res["code"], "offline");

        // A person with nothing stored yet still has an empty chat.
        let (status, empty) =
            call(&web, "GET", "/api/chats/work/628333%40s.whatsapp.net", None).await;
        assert_eq!(status, "200 OK");
        assert_eq!(empty["message_count"], 0);
        assert_eq!(empty["last_message_at"], Value::Null);
        for (uri, expected) in [
            ("/api/chats/work/status%40broadcast", "400 Bad Request"),
            ("/api/chats/work/1234%40broadcast", "400 Bad Request"),
            ("/api/chats/work/1%40newsletter", "400 Bad Request"),
            ("/api/chats/ghost/628111%40s.whatsapp.net", "404 Not Found"),
        ] {
            let (status, _) = call(&web, "GET", uri, None).await;
            assert_eq!(status, expected, "{uri}");
        }
    }

    #[tokio::test]
    async fn test_message_delete_and_edit_routes() {
        use crate::archive::{
            ChatMessageRow, GroupChatMetadata, GroupChatOverview, MessageOrigin, MessageStatus,
        };

        let (web, archive, _dir) = dashboard().await;
        // A managed account without a running engine: offline.
        archive.add_managed_account("work", 1).unwrap();
        let member_of = "120363000000000001@g.us";
        let admin_of = "120363000000000002@g.us";
        for (jid, role) in [(member_of, "member"), (admin_of, "admin")] {
            let meta = GroupChatMetadata {
                overview: GroupChatOverview {
                    jid: jid.to_string(),
                    subject: Some("Family".to_string()),
                    participant_count: Some(2),
                    ..Default::default()
                },
                self_role: Some(role),
                ..Default::default()
            };
            archive
                .replace_group_chat_metadata("work", &meta, &[], now_secs())
                .unwrap();
        }
        let now = now_secs() * 1000;
        let message = |chat: &str, id: &str, ts: i64, from_me: bool| ChatMessageRow {
            chat_jid: chat.to_string(),
            message_id: id.to_string(),
            sender_jid: Some(
                if from_me {
                    "628999@s.whatsapp.net"
                } else {
                    "628111@s.whatsapp.net"
                }
                .to_string(),
            ),
            push_name: None,
            from_me,
            timestamp_ms: ts,
            kind: "text",
            body: Some(format!("hello {id}")),
            file_name: None,
            mime_type: None,
            thumbnail: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            raw: None,
            origin: if from_me {
                MessageOrigin::Sent
            } else {
                MessageOrigin::Live
            },
            status: from_me.then_some(MessageStatus::Sent),
            receipts: Vec::new(),
            child_of: None,
            deleted: None,
            edited_ms: None,
        };
        archive
            .insert_chat_messages(
                "work",
                &[
                    message(member_of, "theirs", now, false),
                    // Sent three days ago: past both windows.
                    message(member_of, "old", now - 72 * 3600 * 1000, true),
                    message(member_of, "own", now, true),
                    message(admin_of, "member_wrote", now, false),
                ],
            )
            .unwrap();
        let base = format!("/api/chats/work/{}", percent_encode_str(member_of));
        let post = |path: String, body: Value| {
            let web = &web;
            async move { call(web, "POST", &path, Some(body)).await }
        };
        let delete = |id: &str, scope: &str| {
            post(
                format!("{base}/messages/{id}/delete"),
                json!({ "scope": scope }),
            )
        };
        let edit = |id: &str, body: Value| post(format!("{base}/messages/{id}/edit"), body);

        for scope in ["everyone", "me"] {
            let (status, _) = delete("nope", scope).await;
            assert_eq!(status, "404 Not Found", "{scope}");
        }
        let (status, _) = delete("own", "all").await;
        assert_eq!(status, "400 Bad Request");
        for (id, code) in [("theirs", "not_allowed"), ("old", "too_old")] {
            let (status, res) = delete(id, "everyone").await;
            assert_eq!(
                (status.as_str(), res["code"].as_str()),
                ("409 Conflict", Some(code))
            );
            assert!(res["error"].is_string());
        }
        // Allowed: the account is needed online, as for sending.
        for (id, scope) in [("own", "everyone"), ("theirs", "me"), ("old", "me")] {
            let (status, res) = delete(id, scope).await;
            assert_eq!(status, "409 Conflict", "{id} {scope}");
            assert_eq!(res["code"], "offline", "{id} {scope}");
        }
        // An admin may delete other members' messages for everyone.
        let (status, res) = call(
            &web,
            "POST",
            &format!(
                "/api/chats/work/{}/messages/member_wrote/delete",
                percent_encode_str(admin_of)
            ),
            Some(json!({ "scope": "everyone" })),
        )
        .await;
        assert_eq!(
            (status.as_str(), &res["code"]),
            ("409 Conflict", &json!("offline"))
        );
        let (_, detail) = call(
            &web,
            "GET",
            &format!("/api/chats/work/{}", percent_encode_str(admin_of)),
            None,
        )
        .await;
        assert_eq!(detail["is_admin"], true);
        let (_, detail) = call(&web, "GET", &base, None).await;
        assert_eq!(detail["is_admin"], false);

        let (status, res) = edit("own", json!({ "text": "  " })).await;
        assert_eq!(
            (status.as_str(), &res["code"]),
            ("400 Bad Request", &json!("invalid"))
        );
        let (status, _) = edit("own", json!({})).await;
        assert_eq!(status, "400 Bad Request");
        let (status, _) = edit("nope", json!({ "text": "hi" })).await;
        assert_eq!(status, "404 Not Found");
        for (id, code) in [
            ("theirs", "not_allowed"),
            ("old", "too_old"),
            ("own", "offline"),
        ] {
            let (status, res) = edit(id, json!({ "text": "fixed" })).await;
            assert_eq!(
                (status.as_str(), res["code"].as_str()),
                ("409 Conflict", Some(code))
            );
        }
        let ghost = format!(
            "/api/chats/ghost/{}/messages/own/delete",
            percent_encode_str(member_of)
        );
        let (status, _) = call(&web, "POST", &ghost, Some(json!({ "scope": "me" }))).await;
        assert_eq!(status, "404 Not Found");

        // Nothing changed; polls carry the removed rows, none here.
        let (_, page) = call(&web, "GET", &format!("{base}/messages"), None).await;
        for m in page["messages"].as_array().unwrap() {
            assert_eq!(m["deleted"], Value::Null);
            assert_eq!(m["edited_ms"], Value::Null);
            assert!(m["body"].is_string());
        }
        let (_, changes) = call(
            &web,
            "GET",
            &format!("{base}/messages?changed_since=0"),
            None,
        )
        .await;
        assert_eq!(changes["removed"], json!([]));
    }

    #[tokio::test]
    async fn test_duplicate_campaign_route_copies_attachment_files() {
        let (web, archive, dir) = dashboard().await;
        let id = archive
            .create_campaign("default", "Promo", "Hi {name}", None, 20, 45, None, 1000)
            .unwrap();
        let att_dir = dir.path().join("attachments").join(id.to_string());
        std::fs::create_dir_all(&att_dir).unwrap();
        let photo = att_dir.join("promo.jpg");
        std::fs::write(&photo, b"photo").unwrap();
        std::fs::write(photo.with_extension("thumb.jpg"), b"thumb").unwrap();
        let attachments = serde_json::to_string(&[crate::archive::CampaignAttachment {
            file_name: "promo.jpg".into(),
            file_path: photo.to_string_lossy().into_owned(),
            mime_type: "image/jpeg".into(),
            file_size: 5,
            thumbnail_path: Some(
                photo
                    .with_extension("thumb.jpg")
                    .to_string_lossy()
                    .into_owned(),
            ),
            send_as: Some("document".into()),
        }])
        .unwrap();
        archive
            .update_campaign_attachment(id, Some(&attachments), 1000)
            .unwrap();
        let uri = format!("/api/campaigns/{id}/duplicate");

        let (status, res) = call(&web, "POST", &uri, Some(json!({}))).await;
        assert_eq!(status, "400 Bad Request", "{res}");

        let (status, res) = call(
            &web,
            "POST",
            &uri,
            Some(json!({ "include_recipients": false, "name": "Promo B" })),
        )
        .await;
        assert_eq!(status, "200 OK", "{res}");
        let copy_id = res["id"].as_i64().unwrap();
        assert_ne!(copy_id, id);
        assert_eq!(res["campaign"]["name"], "Promo B");
        assert_eq!(res["campaign"]["status"], "draft");

        let copied = crate::archive::parse_campaign_attachments(
            archive
                .get_campaign(copy_id)
                .unwrap()
                .unwrap()
                .attachment_path
                .as_deref(),
        );
        assert_eq!(copied.len(), 1);
        let copy_dir = dir.path().join("attachments").join(copy_id.to_string());
        assert!(std::path::Path::new(&copied[0].file_path).starts_with(&copy_dir));
        assert_eq!(copied[0].send_as.as_deref(), Some("document"));
        assert_eq!(std::fs::read(&copied[0].file_path).unwrap(), b"photo");
        assert_eq!(
            std::fs::read(copied[0].thumbnail_path.as_ref().unwrap()).unwrap(),
            b"thumb"
        );
        // The copy owns its file: removing it leaves the original's in place.
        std::fs::remove_file(&copied[0].file_path).unwrap();
        assert!(photo.exists());

        let (status, _) = call(
            &web,
            "POST",
            "/api/campaigns/999/duplicate",
            Some(json!({ "include_recipients": true })),
        )
        .await;
        assert_eq!(status, "404 Not Found");

        let (status, res) = call(&web, "POST", &format!("/api/control/{id}/send_new"), None).await;
        assert_eq!(status, "400 Bad Request");
        assert!(res["error"].as_str().unwrap().contains("draft"), "{res}");
    }

    #[tokio::test]
    async fn test_full_history_sync_routes() {
        let (web, archive, _dir) = dashboard().await;
        archive.add_managed_account("sales", 1).unwrap();
        let uri = "/api/accounts/sales/history/full-sync";

        let (status, res) = call(&web, "GET", uri, None).await;
        assert_eq!(status, "200 OK", "{res}");
        assert_eq!(res, json!({ "request": null }));
        let (status, _) = call(&web, "GET", "/api/accounts/ghost/history/full-sync", None).await;
        assert_eq!(status, "404 Not Found");

        for body in [
            json!({ "days": 0 }),
            json!({ "days": 4000 }),
            json!({ "days": "a month" }),
            json!({ "from": -5 }),
        ] {
            let (status, res) = call(&web, "POST", uri, Some(body.clone())).await;
            assert_eq!(status, "400 Bad Request", "{body}: {res}");
        }
        // A managed account without a running engine is offline.
        let (status, res) = call(&web, "POST", uri, Some(json!({ "days": 90 }))).await;
        assert_eq!(status, "409 Conflict", "{res}");
        assert_eq!(res["code"], "offline");

        // The latest request, as the phone answered it.
        archive
            .begin_full_history_sync("sales", "REQ1", None, Some(90), now_secs() * 1000)
            .unwrap();
        archive
            .record_full_history_sync_answer(
                "sales",
                "REQ1",
                crate::archive::FullSyncResponse::NotBusiness,
                now_secs() * 1000,
            )
            .unwrap();
        let (status, res) = call(&web, "GET", uri, None).await;
        assert_eq!(status, "200 OK", "{res}");
        let request = &res["request"];
        assert_eq!(request["request_id"], "REQ1");
        assert_eq!(request["days"], 90);
        assert_eq!(request["state"], "answered");
        assert_eq!(request["response"], "not_business");
        assert_eq!(request["messages_received"], 0);
        assert!(
            request["message"]
                .as_str()
                .unwrap()
                .contains("WhatsApp Business")
        );

        let (status, _) = call(&web, "DELETE", uri, None).await;
        assert_eq!(status, "405 Method Not Allowed");
    }

    #[tokio::test]
    async fn test_link_history_route() {
        let (web, archive, _dir) = dashboard().await;
        archive.add_managed_account("sales", 1).unwrap();
        let uri = "/api/accounts/sales/link-history";

        for body in [
            json!({ "days": 0 }),
            json!({ "days": 3651 }),
            json!({ "days": "two years" }),
            json!({}),
        ] {
            let (status, res) = call(&web, "PUT", uri, Some(body.clone())).await;
            assert_eq!(status, "400 Bad Request", "{body}: {res}");
        }
        assert_eq!(archive.link_history_days("sales").unwrap(), None);

        // An account without a running engine is not linked; its next pairing carries it.
        let (status, res) = call(&web, "PUT", uri, Some(json!({ "days": 1825 }))).await;
        assert_eq!(status, "200 OK", "{res}");
        assert_eq!(res, json!({ "days": 1825, "linked": false }));
        assert_eq!(archive.link_history_days("sales").unwrap(), Some(1825));

        let (status, _) = call(
            &web,
            "PUT",
            "/api/accounts/ghost/link-history",
            Some(json!({ "days": 730 })),
        )
        .await;
        assert_eq!(status, "404 Not Found");
        let (status, _) = call(&web, "GET", uri, None).await;
        assert_eq!(status, "405 Method Not Allowed");

        // Adding or re-pairing an account refuses a period outside 1..=3650 days before
        // touching it.
        for (uri, body) in [
            (
                "/api/accounts",
                json!({ "account_id": "fresh", "link_history_days": 0 }),
            ),
            (
                "/api/accounts",
                json!({ "account_id": "fresh", "link_history_days": "a lot" }),
            ),
            (
                "/api/accounts/sales/reset-pairing",
                json!({ "link_history_days": 5000 }),
            ),
        ] {
            let (status, res) = call(&web, "POST", uri, Some(body.clone())).await;
            assert_eq!(status, "400 Bad Request", "{uri} {body}: {res}");
        }
        assert!(
            !archive
                .get_managed_accounts()
                .unwrap()
                .contains(&"fresh".to_string())
        );
        assert_eq!(archive.link_history_days("sales").unwrap(), Some(1825));
    }

    #[tokio::test]
    async fn test_history_progress_route() {
        let (web, archive, _dir) = dashboard().await;
        archive.add_managed_account("sales", 1).unwrap();
        let uri = "/api/accounts/sales/history/progress";

        let (status, res) = call(&web, "GET", uri, None).await;
        assert_eq!(status, "200 OK", "{res}");
        assert_eq!(res, json!({ "progress": null }));

        let now = now_secs() * 1000;
        archive
            .record_history_sync_part("sales", Some(40), 345, now)
            .unwrap();
        let (status, res) = call(&web, "GET", uri, None).await;
        assert_eq!(status, "200 OK", "{res}");
        let progress = &res["progress"];
        assert_eq!(progress["state"], "receiving");
        assert_eq!(progress["progress"], 40);
        assert_eq!(progress["parts"], 1);
        assert_eq!(progress["messages"], 345);

        let (status, _) = call(&web, "GET", "/api/accounts/ghost/history/progress", None).await;
        assert_eq!(status, "404 Not Found");
        let (status, _) = call(&web, "POST", uri, None).await;
        assert_eq!(status, "405 Method Not Allowed");
    }

    #[tokio::test]
    async fn test_campaign_recipients_and_logs_routes_not_shadowed() {
        let (web, archive, _dir) = dashboard().await;
        let id = archive
            .create_campaign("default", "Test", "Hi", None, 10, 20, None, 1)
            .unwrap();

        // Ensure nested GET /api/campaigns/:id/* routes are not shadowed by GET /api/campaigns/:id.
        let (status, res) = call(&web, "GET", &format!("/api/campaigns/{id}/recipients?limit=5&offset=0"), None).await;
        assert_eq!(status, "200 OK", "{res}");
        assert!(res.is_array(), "{res}");

        let (status, res) = call(&web, "GET", &format!("/api/campaigns/{id}/logs?limit=5"), None).await;
        assert_eq!(status, "200 OK", "{res}");
        assert!(res.is_array(), "{res}");

        let (status, res) = call(
            &web,
            "POST",
            &format!("/api/campaigns/{id}/delay-range"),
            Some(json!({ "min_delay_secs": 5, "max_delay_secs": 15 })),
        )
        .await;
        assert_eq!(status, "200 OK", "{res}");
    }
}
