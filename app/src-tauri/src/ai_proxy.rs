//! Localhost streaming HTTP/1.1 proxy for OpenAI-compatible AI servers (LM Studio, Ollama, vLLM).
//!
//! Why this lives in Rust:
//! 1. WebView2 sends CORS preflight (`OPTIONS`) from `http://tauri.localhost` to `http://localhost:1234`,
//!    which LM Studio rejects with HTTP 400 when its CORS toggle is off.
//! 2. Windows resolves `localhost` to IPv6 `::1` first, causing multi-second stalls before falling back
//!    to `127.0.0.1` when a local server binds IPv4 only.
//! 3. Streaming chunks over a Tauri `Channel` enables smooth real-time token rendering with instant cancel.
//!
//! Security boundary: strictly limited to loopback `http://` hosts (`localhost`, `127.0.0.1`, `::1`).

use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::State;

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_ERROR_BODY_BYTES: usize = 4096;
const MAX_REQUEST_BODY_BYTES: usize = 4 * 1024 * 1024; // 4 MB
const MAX_REQUEST_ID_LEN: usize = 128;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const READ_POLL_TIMEOUT: Duration = Duration::from_millis(400);
const ERROR_BODY_READ_CAP: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct AiStreamRegistry {
    active: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl AiStreamRegistry {
    fn register(&self, request_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        let mut map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = map.insert(request_id.to_string(), Arc::clone(&flag)) {
            prev.store(true, Ordering::Release);
        }
        flag
    }

    pub fn cancel(&self, request_id: &str) {
        let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flag) = map.get(request_id) {
            flag.store(true, Ordering::Release);
        }
    }

    /// Cancels all in-flight local AI streams cleanly (called on application shutdown).
    pub fn cancel_all(&self) {
        let mut map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        for (_, flag) in map.drain() {
            flag.store(true, Ordering::Release);
        }
    }

    fn finish(&self, request_id: &str, flag: &Arc<AtomicBool>) {
        let mut map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(request_id).is_some_and(|existing| Arc::ptr_eq(existing, flag)) {
            map.remove(request_id);
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum AiStreamEvent {
    Status { status: u16, content_type: String },
    Chunk { data: String },
    Done,
    Cancelled,
    Error { message: String, timed_out: bool },
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParsedLocalEndpoint {
    pub host_header: String,
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// Validates and normalizes a local OpenAI-compatible chat endpoint.
/// Accepts `http://localhost:1234`, `http://localhost:1234/v1`, or
/// `http://127.0.0.1:1234/v1/chat/completions`. Rejects non-loopback hosts and non-http schemes.
pub fn parse_local_chat_endpoint(raw: &str) -> Result<ParsedLocalEndpoint, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("AI endpoint URL is empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("AI endpoint URL contains control characters".to_string());
    }
    let parsed = tauri::Url::parse(trimmed).map_err(|e| format!("Invalid AI endpoint URL: {e}"))?;
    if parsed.scheme() != "http" {
        return Err("Local AI proxy only handles http:// loopback endpoints".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Local AI endpoint URL must not include credentials".to_string());
    }
    let host_str = parsed
        .host_str()
        .ok_or_else(|| "AI endpoint URL is missing a hostname".to_string())?;
    let host_lower = host_str.to_ascii_lowercase();
    let is_loopback = matches!(host_lower.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]");
    if !is_loopback {
        return Err(format!("Blocked non-loopback host in local AI proxy: {host_str}"));
    }

    let port = parsed.port().unwrap_or(80);
    let clean_path = parsed.path().trim_end_matches('/');
    let final_path = if clean_path.ends_with("/chat/completions") {
        clean_path.to_string()
    } else if clean_path.is_empty() {
        "/v1/chat/completions".to_string()
    } else {
        format!("{clean_path}/chat/completions")
    };
    let path_with_query = match parsed.query() {
        Some(q) if !q.is_empty() => format!("{final_path}?{q}"),
        _ => final_path,
    };

    let host_header = if parsed.port().is_some() {
        format!("{host_str}:{port}")
    } else {
        host_str.to_string()
    };
    if path_with_query.contains(['\r', '\n']) || host_header.contains(['\r', '\n']) {
        return Err("AI endpoint URL produced invalid HTTP header characters".to_string());
    }

    Ok(ParsedLocalEndpoint {
        host_header,
        host: host_lower,
        port,
        path: path_with_query,
    })
}

fn connect_loopback(ep: &ParsedLocalEndpoint, cancelled: &AtomicBool) -> Result<TcpStream, String> {
    let v4 = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), ep.port);
    let v6 = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), ep.port);

    let addrs: &[SocketAddr] = match ep.host.as_str() {
        "::1" | "[::1]" => &[v6, v4],
        "127.0.0.1" => &[v4],
        // Prefer IPv4 for `localhost` on Windows so LM Studio / Ollama respond immediately.
        _ => &[v4, v6],
    };

    let mut last_err = None;
    for addr in addrs {
        if cancelled.load(Ordering::Acquire) {
            return Err("cancelled".to_string());
        }
        match TcpStream::connect_timeout(addr, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(err),
        }
    }
    Err(format!(
        "Could not connect to {}:{}: {}",
        ep.host,
        ep.port,
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "connection refused".to_string())
    ))
}

fn is_would_block(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

fn read_byte_poll<R: Read>(
    reader: &mut R,
    cancelled: &AtomicBool,
    deadline: &mut Instant,
    inactivity: Duration,
) -> Result<Option<u8>, (String, bool)> {
    let mut b = [0u8; 1];
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err(("cancelled".to_string(), false));
        }
        if Instant::now() >= *deadline {
            return Err(("Request timed out waiting for local AI server".to_string(), true));
        }
        match reader.read(&mut b) {
            Ok(0) => return Ok(None),
            Ok(_) => {
                *deadline = Instant::now() + inactivity;
                return Ok(Some(b[0]));
            }
            Err(ref e) if is_would_block(e) => continue,
            Err(e) => return Err((format!("Read error: {e}"), false)),
        }
    }
}

fn read_line_crlf<R: BufRead>(
    reader: &mut R,
    cancelled: &AtomicBool,
    deadline: &mut Instant,
    inactivity: Duration,
    max_len: usize,
) -> Result<Option<String>, (String, bool)> {
    let mut buf = Vec::new();
    loop {
        let Some(byte) = read_byte_poll(reader, cancelled, deadline, inactivity)? else {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        };
        buf.push(byte);
        if buf.len() > max_len {
            return Err(("HTTP header or chunk line exceeded size limit".to_string(), false));
        }
        if byte == b'\n' {
            break;
        }
    }
    let s = String::from_utf8_lossy(&buf)
        .trim_end_matches(['\r', '\n'])
        .to_string();
    Ok(Some(s))
}

fn read_exact_poll<R: Read>(
    reader: &mut R,
    buf: &mut [u8],
    cancelled: &AtomicBool,
    deadline: &mut Instant,
    inactivity: Duration,
) -> Result<usize, (String, bool)> {
    let mut total = 0;
    while total < buf.len() {
        if cancelled.load(Ordering::Acquire) {
            return Err(("cancelled".to_string(), false));
        }
        if Instant::now() >= *deadline {
            return Err(("Request timed out waiting for local AI response".to_string(), true));
        }
        match reader.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => {
                total += n;
                *deadline = Instant::now() + inactivity;
            }
            Err(ref e) if is_would_block(e) => continue,
            Err(e) => return Err((format!("Read error: {e}"), false)),
        }
    }
    Ok(total)
}

fn flush_utf8_pending(pending: &mut Vec<u8>, force_all: bool, emit: &mut impl FnMut(AiStreamEvent)) {
    if pending.is_empty() {
        return;
    }
    let safe_len = if force_all {
        pending.len()
    } else {
        crate::pty::session::utf8_safe_prefix_len(pending)
    };
    if safe_len == 0 {
        return;
    }
    let chunk: Vec<u8> = pending.drain(..safe_len).collect();
    let text = String::from_utf8_lossy(&chunk).into_owned();
    if !text.is_empty() {
        emit(AiStreamEvent::Chunk { data: text });
    }
}

/// Streams a local HTTP/1.1 chat completion over loopback, invoking `emit` for each event.
/// Separated from `tauri::ipc::Channel` so integration tests can verify streaming, errors,
/// keep-alive error bodies, and cancellation against a real loopback `TcpListener`.
pub fn stream_local_http_with<F: FnMut(AiStreamEvent)>(
    ep: &ParsedLocalEndpoint,
    api_key: Option<&str>,
    body_json: &str,
    inactivity: Duration,
    cancelled: &AtomicBool,
    mut emit: F,
) -> Result<(), (String, bool)> {
    use std::fmt::Write as _;

    if cancelled.load(Ordering::Acquire) {
        return Err(("cancelled".to_string(), false));
    }

    let mut stream = connect_loopback(ep, cancelled).map_err(|m| (m, false))?;
    let _ = stream.set_read_timeout(Some(READ_POLL_TIMEOUT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_nodelay(true);

    let mut req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: text/event-stream, application/json\r\nConnection: close\r\nContent-Length: {}\r\n",
        ep.path,
        ep.host_header,
        body_json.len()
    );
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        // Strip CR/LF to prevent header injection.
        let clean_key: String = key.chars().filter(|&c| c != '\r' && c != '\n').collect();
        let _ = write!(req, "Authorization: Bearer {clean_key}\r\n");
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .and_then(|_| stream.write_all(body_json.as_bytes()))
        .and_then(|_| stream.flush())
        .map_err(|e| (format!("Failed to send request to local AI server: {e}"), false))?;

    let mut reader = BufReader::new(stream);
    let mut deadline = Instant::now() + inactivity;

    let status_line = read_line_crlf(&mut reader, cancelled, &mut deadline, inactivity, 4096)?
        .ok_or_else(|| ("Local AI server closed the connection without a response".to_string(), false))?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| (format!("Invalid HTTP status line: {status_line}"), false))?;

    let mut header_bytes = status_line.len();
    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    let mut content_type = String::new();

    loop {
        let Some(line) = read_line_crlf(&mut reader, cancelled, &mut deadline, inactivity, 8192)? else {
            break;
        };
        header_bytes += line.len() + 2;
        if header_bytes > MAX_HEADER_BYTES {
            return Err(("HTTP response headers exceeded 64 KB limit".to_string(), false));
        }
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let name_lower = name.trim().to_ascii_lowercase();
            let val = value.trim();
            if name_lower == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            } else if name_lower == "content-length" {
                content_length = val.parse().ok();
            } else if name_lower == "content-type" {
                content_type = val.to_string();
            }
        }
    }

    emit(AiStreamEvent::Status {
        status,
        content_type: content_type.clone(),
    });

    if !(200..300).contains(&status) {
        // Respect Content-Length and cap error-body wait so servers that ignore
        // `Connection: close` on 4xx/5xx responses never stall for the full 90s timeout.
        let target_len = content_length
            .map(|len| len.min(MAX_ERROR_BODY_BYTES))
            .unwrap_or(MAX_ERROR_BODY_BYTES);
        let err_inactivity = inactivity.min(ERROR_BODY_READ_CAP);
        let mut err_deadline = Instant::now() + err_inactivity;
        let mut err_buf = vec![0u8; target_len];
        let n = if target_len == 0 {
            0
        } else if content_length.is_some() {
            read_exact_poll(&mut reader, &mut err_buf, cancelled, &mut err_deadline, err_inactivity)
                .unwrap_or(0)
        } else {
            let mut got = 0;
            while got < err_buf.len()
                && !cancelled.load(Ordering::Acquire)
                && Instant::now() < err_deadline
            {
                match reader.read(&mut err_buf[got..]) {
                    Ok(0) => break,
                    Ok(k) => {
                        got += k;
                        // Stop after receiving the first error snippet when length is unknown.
                        break;
                    }
                    Err(ref e) if is_would_block(e) => continue,
                    Err(_) => break,
                }
            }
            got
        };
        let body_snippet = String::from_utf8_lossy(&err_buf[..n]).trim().to_string();
        return Err((
            if body_snippet.is_empty() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status}: {}", body_snippet.chars().take(240).collect::<String>())
            },
            false,
        ));
    }

    let mut pending_utf8: Vec<u8> = Vec::new();
    if is_chunked {
        loop {
            let Some(size_line) =
                read_line_crlf(&mut reader, cancelled, &mut deadline, inactivity, 1024)?
            else {
                break;
            };
            let hex_part = size_line.split(';').next().unwrap_or("").trim();
            if hex_part.is_empty() {
                continue;
            }
            let chunk_size = usize::from_str_radix(hex_part, 16)
                .map_err(|_| (format!("Malformed HTTP chunk size: {size_line}"), false))?;
            if chunk_size == 0 {
                break;
            }
            let mut remaining = chunk_size;
            let mut buf = [0u8; 4096];
            while remaining > 0 {
                let to_read = remaining.min(buf.len());
                let got = read_exact_poll(
                    &mut reader,
                    &mut buf[..to_read],
                    cancelled,
                    &mut deadline,
                    inactivity,
                )?;
                if got == 0 {
                    break;
                }
                pending_utf8.extend_from_slice(&buf[..got]);
                flush_utf8_pending(&mut pending_utf8, false, &mut emit);
                remaining -= got;
            }
            // Consume trailing CRLF after chunk payload.
            let _ = read_line_crlf(&mut reader, cancelled, &mut deadline, inactivity, 64)?;
        }
    } else if let Some(mut remaining) = content_length {
        let mut buf = [0u8; 4096];
        while remaining > 0 {
            let to_read = remaining.min(buf.len());
            let got = read_exact_poll(
                &mut reader,
                &mut buf[..to_read],
                cancelled,
                &mut deadline,
                inactivity,
            )?;
            if got == 0 {
                break;
            }
            pending_utf8.extend_from_slice(&buf[..got]);
            flush_utf8_pending(&mut pending_utf8, false, &mut emit);
            remaining -= got;
        }
    } else {
        let mut buf = [0u8; 4096];
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(("cancelled".to_string(), false));
            }
            if Instant::now() >= deadline {
                return Err(("Request timed out waiting for local AI server".to_string(), true));
            }
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    deadline = Instant::now() + inactivity;
                    pending_utf8.extend_from_slice(&buf[..n]);
                    flush_utf8_pending(&mut pending_utf8, false, &mut emit);
                }
                Err(ref e) if is_would_block(e) => continue,
                Err(e) => return Err((format!("Read error: {e}"), false)),
            }
        }
    }

    flush_utf8_pending(&mut pending_utf8, true, &mut emit);
    Ok(())
}

#[tauri::command]
pub async fn ai_local_chat_stream(
    registry: State<'_, AiStreamRegistry>,
    request_id: String,
    endpoint: String,
    api_key: Option<String>,
    body_json: String,
    timeout_secs: Option<u64>,
    on_event: Channel<AiStreamEvent>,
) -> Result<(), String> {
    let trimmed_id = request_id.trim();
    if trimmed_id.is_empty() || trimmed_id.len() > MAX_REQUEST_ID_LEN {
        return Err("Invalid AI request_id".to_string());
    }
    if body_json.len() > MAX_REQUEST_BODY_BYTES {
        return Err(format!(
            "AI request payload exceeds maximum size ({} MB)",
            MAX_REQUEST_BODY_BYTES / (1024 * 1024)
        ));
    }
    let parsed = parse_local_chat_endpoint(&endpoint)?;
    let cancel_flag = registry.register(trimmed_id);
    let inactivity = Duration::from_secs(timeout_secs.unwrap_or(90).clamp(10, 300));
    let flag_for_thread = Arc::clone(&cancel_flag);
    let on_event_clone = on_event.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        stream_local_http_with(
            &parsed,
            api_key.as_deref(),
            &body_json,
            inactivity,
            &flag_for_thread,
            |ev| {
                let _ = on_event_clone.send(ev);
            },
        )
    })
    .await;

    registry.finish(trimmed_id, &cancel_flag);

    match res {
        Ok(Ok(())) => {
            let _ = on_event.send(AiStreamEvent::Done);
            Ok(())
        }
        Ok(Err((_, false))) if cancel_flag.load(Ordering::Acquire) => {
            let _ = on_event.send(AiStreamEvent::Cancelled);
            Ok(())
        }
        Ok(Err((message, timed_out))) => {
            let _ = on_event.send(AiStreamEvent::Error { message, timed_out });
            Ok(())
        }
        Err(join_err) => {
            let _ = on_event.send(AiStreamEvent::Error {
                message: format!("AI proxy worker failed: {join_err}"),
                timed_out: false,
            });
            Ok(())
        }
    }
}

#[tauri::command]
pub fn ai_local_chat_cancel(registry: State<'_, AiStreamRegistry>, request_id: String) {
    registry.cancel(&request_id);
}
