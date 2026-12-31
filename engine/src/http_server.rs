//! The two small web servers inside Beam.
//!
//! * The window's own API, on 127.0.0.1. Any web page open in a browser can also send
//!   requests there, so every request needs the secret cookie that only the app window has,
//!   and must name this server as its host.
//! * The phone page behind the QR code, open to the local network. Its address holds a
//!   random secret. It is plain HTTP: a phone would reject our certificate.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::airdrop::AirDropHandle;
use crate::chooser;
use crate::embedded_assets;
use crate::files::{self, PartFile};
use crate::identity;
use crate::lan_engine;
use crate::mcp;
use crate::state::{
    AutoAcceptMode, DiscoverMode, HistoryEntry, Parcel, SharedState, StagedFile, TransferView, now_ms,
    classify_device, clean_label, random_hex, spool_dir,
};
use crate::thumb;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum UiAction {
    AnswerIncoming {
        id: String,
        accept: bool,
        #[serde(default)]
        trust_sender: bool,
    },
    Send {
        peer_id: String,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        urls: Vec<String>,
        /// Alone, without files or links.
        #[serde(default)]
        text: Option<String>,
        /// An AI agent asks. It reaches trusted computers only.
        #[serde(default)]
        agent: bool,
    },
    /// Looks for a computer at an address and, if one answers, keeps announcing us there.
    AddAddress {
        address: String,
    },
    RemoveAddress {
        address: String,
    },
    /// Takes a finished transfer off the screen.
    Dismiss {
        id: String,
    },
    Scan,
    SetSettings {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        mode: Option<DiscoverMode>,
        #[serde(default)]
        auto_accept: Option<AutoAcceptMode>,
        #[serde(default)]
        theme: Option<String>,
        #[serde(default)]
        language: Option<String>,
        #[serde(default)]
        airdrop: Option<bool>,
        /// The folder for received files, or "" for the usual Downloads.
        #[serde(default)]
        save_dir: Option<String>,
    },
    ToggleTrust {
        key: String,
        name: String,
        trusted: bool,
    },
    StageFiles {
        paths: Vec<String>,
    },
    RemoveStaged {
        id: String,
    },
    ClearHistory,
    CancelTransfer {
        id: String,
    },
    /// The person compared the six digits while sending, and they match.
    ConfirmSend {
        id: String,
    },
    RenewTurbo,
    /// Sends again what did not arrive.
    Retry {
        id: String,
    },
    /// Lets the person pick the folder for received files, where the window can't ask itself.
    ChooseFolder,
    Quit,
    OpenPath {
        path: String,
    },
    RevealPath {
        path: String,
    },
    OpenDownloads,
}

pub async fn start_servers(
    state: SharedState,
    airdrop: AirDropHandle,
    root: Option<PathBuf>,
    ui_listener: TcpListener,
    turbo_port: u16,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> io::Result<(u16, u16)> {
    let actual_ui_port = ui_listener.local_addr()?.port();

    let turbo_listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, turbo_port)).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await?,
    };
    let actual_turbo_port = turbo_listener.local_addr()?.port();
    {
        state.lock().turbo_port = actual_turbo_port;
    }

    let st1 = state.clone();
    let ad1 = airdrop.clone();
    let root1 = root.clone();
    let mut stop1 = shutdown.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop1.changed() => return,
                res = ui_listener.accept() => {
                    if let Ok((stream, _)) = res {
                        let st = st1.clone();
                        let ad = ad1.clone();
                        let root = root1.clone();
                        tokio::spawn(async move {
                            let _ = serve_desktop_conn(stream, actual_ui_port, st, ad, root).await;
                        });
                    }
                }
            }
        }
    });

    let st2 = state.clone();
    let mut stop2 = shutdown;
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop2.changed() => return,
                res = turbo_listener.accept() => {
                    if let Ok((stream, peer_addr)) = res {
                        let st = st2.clone();
                        let root = root.clone();
                        tokio::spawn(async move {
                            let _ = serve_turbo_conn(stream, peer_addr, st, root).await;
                        });
                    }
                }
            }
        }
    });

    Ok((actual_ui_port, actual_turbo_port))
}

struct ParsedHead {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    /// `None` if the request doesn't say how long its body is.
    content_length: Option<u64>,
    leftover: Vec<u8>,
}

impl ParsedHead {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map(String::as_str).unwrap_or("")
    }
    fn cookie(&self, name: &str) -> Option<&str> {
        self.header("cookie").split(';').find_map(|c| {
            let (k, v) = c.trim().split_once('=')?;
            (k == name).then_some(v)
        })
    }
}

const HEAD_TIME: Duration = Duration::from_secs(15);
/// How long an upload or download may stand still before it counts as broken.
const STALL_TIME: Duration = Duration::from_secs(45);
const CHUNK: usize = 256 << 10;
/// How many seconds a program may wait for a letter before it asks again.
const LONGEST_WAIT: u64 = 25;
/// How much an agent is given to read in one go, in bytes.
const LETTERS_AT_ONCE: usize = 60_000;

fn stalled() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "stalled")
}

/// Compares secrets without giving away how much of a guess was right.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

async fn read_http_head(stream: &mut TcpStream) -> io::Result<ParsedHead> {
    tokio::time::timeout(HEAD_TIME, read_http_head_inner(stream)).await.map_err(|_| stalled())?
}

async fn read_http_head_inner(stream: &mut TcpStream) -> io::Result<ParsedHead> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = find_double_crlf(&buf) {
            break pos;
        }
        if buf.len() > 64 * 1024 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "header too large"));
        }
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };

    let head_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head_str.lines();
    let req_line = lines
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "empty request"))?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_uppercase();
    let raw_target = parts.next().unwrap_or("/");
    let (raw_path, raw_query) = raw_target.split_once('?').unwrap_or((raw_target, ""));

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_length = headers.get("content-length").and_then(|v| v.parse().ok());

    Ok(ParsedHead {
        method,
        path: percent_decode(raw_path),
        query: parse_query(raw_query),
        headers,
        content_length,
        leftover: buf[header_end + 4..].to_vec(),
    })
}

fn find_double_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_query(q: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn read_small_body(stream: &mut TcpStream, head: &ParsedHead) -> io::Result<Vec<u8>> {
    let len = head.content_length.unwrap_or(0);
    if len > 8 * 1024 * 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
    }
    let len = len as usize;
    let mut body = head.leftover.clone();
    while body.len() < len {
        let mut tmp = vec![0u8; (len - body.len()).min(16384)];
        let n = tokio::time::timeout(HEAD_TIME, stream.read(&mut tmp)).await.map_err(|_| stalled())??;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(len);
    Ok(body)
}

/// Saves a request's body as a file in `dir`. Anything short of the whole body is an error,
/// and leaves no file behind.
async fn save_body(
    stream: &mut TcpStream,
    head: &ParsedHead,
    total: u64,
    dir: &Path,
    name: &str,
    mut progress: impl FnMut(u64),
) -> io::Result<PathBuf> {
    let mut out = PartFile::create(dir, name).await?;
    let take = (head.leftover.len() as u64).min(total) as usize;
    out.write_all(&head.leftover[..take]).await?;
    let mut received = take as u64;
    let mut buf = vec![0u8; CHUNK];
    while received < total {
        let want = (total - received).min(CHUNK as u64) as usize;
        let n = tokio::time::timeout(STALL_TIME, stream.read(&mut buf[..want]))
            .await
            .map_err(|_| stalled())??;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        out.write_all(&buf[..n]).await?;
        received += n as u64;
        progress(received);
    }
    out.finish().await
}

/// One of the window's own files: from `root` if there is one, else the copy built in.
async fn asset(root: &Option<PathBuf>, name: &str, built_in: &[u8]) -> Vec<u8> {
    if let Some(root) = root
        && let Ok(bytes) = tokio::fs::read(root.join(name)).await
    {
        return bytes;
    }
    built_in.to_vec()
}

/// Sends one of our two pages. Only the page's own script, marked with a fresh random
/// number, may run: a name from the network can never become code.
async fn send_page(stream: &mut TcpStream, html: &[u8], extra: &str) -> io::Result<()> {
    let nonce = random_hex(16);
    let html = String::from_utf8_lossy(html).replace("<script", &format!("<script nonce=\"{nonce}\""));
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'nonce-{nonce}'; \
         style-src 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
         Cache-Control: no-store\r\n{extra}Connection: close\r\n\r\n",
        html.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(html.as_bytes()).await?;
    stream.flush().await
}

/// Whether a request to the local API comes from Beam's own window.
fn from_our_window(head: &ParsedHead, port: u16, token: &str) -> bool {
    let ours = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    // A page elsewhere can point its own domain name at 127.0.0.1; its host gives it away.
    if !ours.iter().any(|h| h == head.header("host")) {
        return false;
    }
    let origin = head.header("origin");
    if !origin.is_empty() && !ours.iter().any(|h| origin == format!("http://{h}")) {
        return false;
    }
    head.cookie(&cookie_name(port)).is_some_and(|c| same_secret(c, token))
}

/// Cookies ignore the port, so two copies of Beam would overwrite each other's.
fn cookie_name(port: u16) -> String {
    format!("beam_{port}")
}

async fn send_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

async fn send_json(stream: &mut TcpStream, status: &str, val: &serde_json::Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    send_response(stream, status, "application/json; charset=utf-8", &bytes).await
}

async fn send_error(stream: &mut TcpStream, status: &str, code: &str) -> io::Result<()> {
    send_json(stream, status, &serde_json::json!({ "ok": false, "error": code })).await
}

/// Shows whoever knows the key that we know it too, without giving it away.
fn proof(key: &str, port: u16, ask: &str) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes());
    let tag = ring::hmac::sign(&key, format!("beam {port} {ask}").as_bytes());
    tag.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Counts a request for as long as it takes, so that an engine that a command started doesn't
/// close in the middle of an answer.
struct OpenRequest(SharedState);

impl OpenRequest {
    fn new(state: &SharedState) -> Self {
        state.lock().open_requests += 1;
        Self(state.clone())
    }
}

impl Drop for OpenRequest {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.open_requests -= 1;
        s.last_request = Instant::now();
    }
}

async fn serve_desktop_conn(
    mut stream: TcpStream,
    port: u16,
    state: SharedState,
    airdrop: AirDropHandle,
    root: Option<PathBuf>,
) -> io::Result<()> {
    let _ = stream.set_nodelay(true);
    let head = read_http_head(&mut stream).await?;
    let token = { state.lock().ui_token.clone() };

    // The app opens "/?key=SECRET" once. The key moves into a cookie that no other site can
    // send or read, and out of the address.
    if head.method == "GET" && head.path == "/" && let Some(key) = head.query.get("key") {
        if !same_secret(key, &token) {
            return send_response(&mut stream, "403 Forbidden", "text/plain", b"Open Beam from its icon.").await;
        }
        let answer = format!(
            "HTTP/1.1 303 See Other\r\nLocation: /\r\nSet-Cookie: {}={token}; Path=/; HttpOnly; SameSite=Strict\r\n\
             Referrer-Policy: no-referrer\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            cookie_name(port)
        );
        stream.write_all(answer.as_bytes()).await?;
        return stream.flush().await;
    }
    // Another program may ask who answers here, before it tells us anything.
    if head.method == "GET" && head.path == "/hello" {
        let proof = proof(&token, port, head.query.get("ask").map(String::as_str).unwrap_or_default());
        return send_response(&mut stream, "200 OK", "text/plain", proof.as_bytes()).await;
    }
    if !from_our_window(&head, port, &token) {
        send_response(&mut stream, "403 Forbidden", "text/plain", b"Open Beam from its icon.").await?;
        // Windows throws the answer away if the connection closes with something still unread.
        stream.shutdown().await?;
        let mut rest = [0; 4096];
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            for _ in 0..16 {
                if !matches!(stream.read(&mut rest).await, Ok(1..)) {
                    break;
                }
            }
        })
        .await;
        return Ok(());
    }

    let _open = OpenRequest::new(&state);
    match (head.method.as_str(), head.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => {
            let html = asset(&root, "ui/desktop.html", embedded_assets::DESKTOP_HTML).await;
            send_page(&mut stream, &html, "").await
        }
        ("GET", "/assets/beam.svg") => {
            let svg = asset(&root, "assets/beam.svg", embedded_assets::BEAM_SVG).await;
            send_response(&mut stream, "200 OK", "image/svg+xml", &svg).await
        }
        ("GET", "/assets/qrcode.min.js") => {
            let js = asset(&root, "assets/qrcode.min.js", embedded_assets::QRCODE_JS).await;
            send_response(&mut stream, "200 OK", "application/javascript; charset=utf-8", &js).await
        }
        ("GET", "/glass.js") => {
            let js = asset(&root, "ui/glass.js", embedded_assets::GLASS_JS).await;
            send_response(&mut stream, "200 OK", "application/javascript; charset=utf-8", &js).await
        }
        ("GET", p) if p.starts_with("/assets/devices/") => {
            let fname = Path::new(&p["/assets/devices/".len()..])
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if let Some((ct, bytes)) = embedded_assets::get_device_asset(fname) {
                let bytes = asset(&root, &format!("assets/devices/{fname}"), bytes).await;
                send_response(&mut stream, "200 OK", ct, &bytes).await
            } else {
                send_response(&mut stream, "404 Not Found", "text/plain", b"Not Found").await
            }
        }
        ("GET", "/api/state") => {
            let snap = state.snapshot();
            let val = serde_json::to_value(snap).unwrap_or(serde_json::Value::Null);
            send_json(&mut stream, "200 OK", &val).await
        }
        // The whole of a text, of which the state holds only the beginning.
        ("GET", "/api/text") => {
            let id = head.query.get("id").cloned().unwrap_or_default();
            let text = state.lock().texts.get(&id).cloned();
            match text {
                Some(t) => send_response(&mut stream, "200 OK", "text/plain; charset=utf-8", t.as_bytes()).await,
                None => send_response(&mut stream, "404 Not Found", "text/plain", b"Not Found").await,
            }
        }
        // What arrived for AI agents: at once, or when something comes within "wait" seconds.
        ("GET", "/api/letters") => {
            let number = |name: &str| head.query.get(name).and_then(|v| v.parse::<u64>().ok());
            let (mut after, wait) = (number("after").unwrap_or(0), number("wait").unwrap_or(0).min(LONGEST_WAIT));
            let run = state.lock().letters_run.clone();
            // The numbers of an engine that ran before mean nothing here.
            if head.query.get("run").is_some_and(|r| *r != run) {
                after = 0;
            }
            let mut mail = state.mail.subscribe();
            let until = tokio::time::Instant::now() + Duration::from_secs(wait);
            let (letters, more) = loop {
                let found = state.letters_after(after, LETTERS_AT_ONCE);
                if !found.0.is_empty() {
                    break found;
                }
                let mut byte = [0];
                tokio::select! {
                    news = tokio::time::timeout_at(until, mail.changed()) => if news.is_err() { break found },
                    // It asks for nothing more, so this means that it left. What comes now is
                    // for whoever asks next.
                    _ = stream.read(&mut byte) => return Ok(()),
                }
            };
            let last = letters.last().map_or(after, |l| l.n);
            let answer = serde_json::json!({ "run": run, "last": last, "more": more, "letters": letters });
            send_json(&mut stream, "200 OK", &answer).await?;
            state.letters_seen(&letters);
            Ok(())
        }
        ("GET", "/api/agents") => {
            let trusted: Vec<String> = state.lock().contacts.values().cloned().collect();
            let answer = serde_json::json!({ "command": mcp::add_command(), "trusted": trusted });
            send_json(&mut stream, "200 OK", &answer).await
        }
        ("GET", "/api/letter") => {
            let id = head.query.get("id").cloned().unwrap_or_default();
            match state.letter(&id) {
                Some(l) => send_json(&mut stream, "200 OK", &serde_json::json!(l)).await,
                None => send_error(&mut stream, "404 Not Found", "letter_gone").await,
            }
        }
        ("GET", "/api/events") => {
            let sse_head = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream; charset=utf-8\r\n",
                "Cache-Control: no-cache\r\n",
                "Connection: keep-alive\r\n\r\n"
            );
            stream.write_all(sse_head.as_bytes()).await?;
            let mut rx = state.events_tx.subscribe();
            // Immediate initial snapshot
            let init = serde_json::to_string(&serde_json::json!({
                "type": "state",
                "data": state.snapshot(),
            }))
            .unwrap_or_default();
            stream
                .write_all(format!("data: {init}\n\n").as_bytes())
                .await?;
            stream.flush().await?;

            let mut keepalive = tokio::time::interval(Duration::from_secs(12));
            loop {
                tokio::select! {
                    _ = keepalive.tick() => {
                        if stream.write_all(b": keepalive\n\n").await.is_err() {
                            return Ok(());
                        }
                        let _ = stream.flush().await;
                    }
                    msg = rx.recv() => {
                        match msg {
                            Ok(json_line) => {
                                if stream.write_all(format!("data: {json_line}\n\n").as_bytes()).await.is_err() {
                                    return Ok(());
                                }
                                let _ = stream.flush().await;
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                let snap = serde_json::to_string(&serde_json::json!({
                                    "type": "state",
                                    "data": state.snapshot(),
                                })).unwrap_or_default();
                                if stream.write_all(format!("data: {snap}\n\n").as_bytes()).await.is_err() {
                                    return Ok(());
                                }
                                let _ = stream.flush().await;
                            }
                            Err(_) => return Ok(()),
                        }
                    }
                }
            }
        }
        // A window without access to real file paths (Edge, Chrome) hands files over here,
        // then names the returned paths in one action.
        ("POST", "/api/browser-upload") => {
            let name = head.query.get("name").cloned().unwrap_or_default();
            let Some(total) = head.content_length else {
                return send_error(&mut stream, "411 Length Required", "no_length").await;
            };
            // A folder of its own keeps the file's exact name.
            let dir = private_spool_dir().await?;
            match save_body(&mut stream, &head, total, &dir, &name, |_| {}).await {
                Ok(path) => {
                    let path = path.display().to_string();
                    send_json(&mut stream, "200 OK", &serde_json::json!({ "ok": true, "path": path })).await
                }
                Err(e) => {
                    let _ = tokio::fs::remove_dir_all(&dir).await;
                    send_error(&mut stream, "500 Internal Server Error", &e.to_string()).await
                }
            }
        }
        ("POST", "/api/action") => {
            let body = read_small_body(&mut stream, &head).await?;
            let parsed: Result<UiAction, _> = serde_json::from_slice(&body);
            match parsed {
                Ok(act) => match handle_action(&state, &airdrop, act).await {
                    Ok(msg) => {
                        send_json(
                            &mut stream,
                            "200 OK",
                            &serde_json::json!({ "ok": true, "message": msg }),
                        )
                        .await
                    }
                    Err(err) => {
                        send_json(
                            &mut stream,
                            "400 Bad Request",
                            &serde_json::json!({ "ok": false, "error": err }),
                        )
                        .await
                    }
                },
                Err(e) => {
                    send_json(
                        &mut stream,
                        "400 Bad Request",
                        &serde_json::json!({ "ok": false, "error": e.to_string() }),
                    )
                    .await
                }
            }
        }
        _ => send_response(&mut stream, "404 Not Found", "text/plain", b"Not Found").await,
    }
}

/// Apple's AirDrop takes files and links only, so a text goes to it as a text file.
async fn text_as_file(state: &SharedState, text: &str) -> io::Result<PathBuf> {
    if text.trim().is_empty() {
        return Err(io::Error::other("nothing_to_send"));
    }
    let dir = private_spool_dir().await?;
    let path = dir.join(lan_engine::text_file_name(&state.lock().language));
    tokio::fs::write(&path, text).await?;
    Ok(path)
}

/// A text is on the disk only while AirDrop needs it there.
async fn remove_when_done(state: SharedState, transfer: Option<String>, file: PathBuf) {
    let going = |id: &str| {
        let s = state.lock();
        s.transfers.iter().any(|t| t.id == id && matches!(t.status.as_str(), "asking" | "transferring"))
    };
    while transfer.as_deref().is_some_and(going) {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    if let Some(dir) = file.parent() {
        let _ = tokio::fs::remove_dir_all(dir).await;
    }
}

/// A new folder that only this user can open, for something on its way out.
async fn private_spool_dir() -> io::Result<PathBuf> {
    let dir = spool_dir().join(random_hex(8));
    tokio::fs::create_dir_all(&dir).await?;
    #[cfg(unix)]
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(dir)
}

async fn send_parcel(state: &SharedState, airdrop: &AirDropHandle, parcel: Parcel) -> Result<String, String> {
    let kept = parcel.clone();
    let Parcel { peer_id, mut paths, urls, text, agent } = parcel;
    let peer = state.lock().peers.get(&peer_id).cloned().ok_or("peer_gone")?;
    let sent = if peer.transport == "airdrop" {
        // AirDrop proves only a name.
        if agent {
            return Err("not_trusted".into());
        }
        let words = match text {
            Some(text) => Some(text_as_file(state, &text).await.map_err(|e| e.to_string())?),
            None => None,
        };
        paths.extend(words.clone());
        let sent = airdrop.send_to_peer(peer, paths, urls).await;
        if let Some(file) = words {
            if let Ok(id) = &sent
                && let Some(t) = state.lock().transfers.iter_mut().find(|t| t.id == *id)
            {
                t.as_file = true;
            }
            tokio::spawn(remove_when_done(state.clone(), sent.clone().ok(), file));
        }
        sent
    } else {
        lan_engine::send(state.clone(), peer, paths, urls, text, agent).await
    };
    if let Ok(id) = &sent {
        state.keep_parcel(id, kept);
    }
    sent
}

async fn handle_action(
    state: &SharedState,
    airdrop: &AirDropHandle,
    action: UiAction,
) -> Result<String, String> {
    match action {
        UiAction::AnswerIncoming {
            id,
            accept,
            trust_sender,
        } => {
            if state.answer(&id, accept, trust_sender) {
                Ok("ok".into())
            } else {
                Err("prompt_gone".into())
            }
        }
        UiAction::Send {
            peer_id,
            paths,
            urls,
            text,
            agent,
        } => {
            let paths = paths.into_iter().map(PathBuf::from).collect();
            send_parcel(state, airdrop, Parcel { peer_id, paths, urls, text, agent }).await
        }
        UiAction::AddAddress { address } => lan_engine::add_address(state, &address).await,
        UiAction::RemoveAddress { address } => {
            if lan_engine::remove_address(state, &address) { Ok("ok".into()) } else { Err("address_gone".into()) }
        }
        UiAction::Dismiss { id } => {
            if state.dismiss(&id) { Ok("ok".into()) } else { Err("transfer_gone".into()) }
        }
        UiAction::Scan => {
            state.scan_trigger.notify_one();
            Ok("ok".into())
        }
        UiAction::SetSettings {
            name,
            mode,
            auto_accept,
            theme,
            language,
            airdrop: airdrop_on,
            save_dir,
        } => {
            if let Some(dir) = save_dir {
                state.choose_folder((!dir.is_empty()).then(|| PathBuf::from(dir)))?;
            }
            state.change_settings(name.as_deref(), mode, auto_accept, theme, language);
            if let Some(on) = airdrop_on {
                airdrop.switch(on).await?;
            }
            Ok("ok".into())
        }
        UiAction::ToggleTrust { key, name, trusted } => {
            if state.trust_device(&key, &name, trusted) {
                Ok("ok".into())
            } else {
                Err("cannot_trust".into())
            }
        }
        UiAction::StageFiles { paths } => {
            {
                let mut s = state.lock();
                for p_str in paths {
                    let p = PathBuf::from(&p_str);
                    if let Ok(meta) = std::fs::metadata(&p)
                        && meta.is_file()
                    {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "file".into());
                        s.staged.push(StagedFile {
                            id: random_hex(5),
                            name,
                            size: meta.len(),
                            path: p,
                        });
                    }
                }
            }
            state.broadcast_state();
            Ok("ok".into())
        }
        UiAction::RemoveStaged { id } => {
            {
                let mut s = state.lock();
                if id == "*" {
                    s.staged.clear();
                } else {
                    s.staged.retain(|f| f.id != id);
                }
            }
            state.broadcast_state();
            Ok("ok".into())
        }
        UiAction::ClearHistory => {
            state.clear_history();
            Ok("ok".into())
        }
        UiAction::CancelTransfer { id } => {
            if state.cancel(&id) { Ok("ok".into()) } else { Err("transfer_gone".into()) }
        }
        UiAction::ConfirmSend { id } => {
            if state.confirm_send(&id) { Ok("ok".into()) } else { Err("transfer_gone".into()) }
        }
        UiAction::RenewTurbo => {
            state.renew_turbo();
            Ok("ok".into())
        }
        UiAction::Retry { id } => {
            let parcel = {
                let s = state.lock();
                let ready = s.transfers.iter().any(|t| t.id == id && t.can_retry);
                s.parcels.get(&id).filter(|_| ready).cloned().ok_or("transfer_gone")?
            };
            let sent = send_parcel(state, airdrop, parcel).await?;
            state.dismiss(&id);
            Ok(sent)
        }
        UiAction::ChooseFolder => {
            let (lang, now) = {
                let s = state.lock();
                (s.language.clone(), s.save_dir())
            };
            let Some(dir) = tokio::task::spawn_blocking(move || chooser::folder(&lang, &now))
                .await
                .map_err(|e| e.to_string())??
            else {
                return Ok("cancelled".into());
            };
            state.choose_folder(Some(dir))?;
            Ok("ok".into())
        }
        UiAction::Quit => {
            state.quit.notify_one();
            Ok("ok".into())
        }
        UiAction::OpenPath { path } => {
            let (is_file, is_link) = on_screen(state, &path);
            if is_link && (path.starts_with("https://") || path.starts_with("http://")) {
                open_system_target(&path);
            } else if is_file {
                let p = Path::new(&path);
                if !p.exists() {
                    return Err("file_gone".into());
                }
                // Never start a program that someone just sent: show where it is instead.
                if files::runs_code(p) {
                    reveal_in_file_manager(p);
                    return Err("program_not_opened".into());
                }
                open_system_target(&path);
            } else {
                return Err("file_gone".into());
            }
            Ok("ok".into())
        }
        UiAction::RevealPath { path } => {
            if !on_screen(state, &path).0 || !Path::new(&path).exists() {
                return Err("file_gone".into());
            }
            reveal_in_file_manager(Path::new(&path));
            Ok("ok".into())
        }
        UiAction::OpenDownloads => {
            let dir = { state.lock().save_dir() };
            open_system_target(&dir.display().to_string());
            Ok("ok".into())
        }
    }
}

/// Whether `target` is a file, or a link, of a transfer that Beam itself made. Nothing else
/// can be opened through the API.
fn on_screen(state: &SharedState, target: &str) -> (bool, bool) {
    let s = state.lock();
    let has = |v: &Vec<String>| v.iter().any(|x| x == target);
    (
        s.history.iter().any(|h| has(&h.paths)) || s.transfers.iter().any(|t| has(&t.saved_paths)),
        s.history.iter().any(|h| has(&h.urls)) || s.transfers.iter().any(|t| has(&t.urls)),
    )
}

fn open_system_target(target: &str) {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let _ = opener::open(target);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    spawn_and_forget(std::process::Command::new("xdg-open").arg(target));
}

/// Starts a helper program and collects it when it ends, so none stays behind as a zombie.
#[cfg(not(target_os = "windows"))]
fn spawn_and_forget(cmd: &mut std::process::Command) {
    if let Ok(mut child) = cmd.spawn() {
        std::thread::spawn(move || child.wait());
    }
}

fn reveal_in_file_manager(path: &Path) {
    #[cfg(target_os = "macos")]
    spawn_and_forget(std::process::Command::new("/usr/bin/open").arg("-R").arg(path));
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Explorer wants the quotes around the path alone. A Windows path can't hold one.
        // By its full path: Windows would first look beside Beam, where received files may be.
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let _ = std::process::Command::new(Path::new(&windows).join("explorer.exe"))
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Ok(abs) = std::path::absolute(path)
            && let Ok(uri) = url::Url::from_file_path(&abs)
        {
            let shown = std::process::Command::new("gdbus")
                .args(["call", "--session", "--dest", "org.freedesktop.FileManager1"])
                .args(["--object-path", "/org/freedesktop/FileManager1"])
                .args(["--method", "org.freedesktop.FileManager1.ShowItems"])
                .arg(format!("[\"{}\"]", uri.as_str().replace('\'', "%27")))
                .arg("")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if shown {
                return;
            }
        }
        spawn_and_forget(std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)));
    }
}

async fn serve_turbo_conn(
    mut stream: TcpStream,
    peer_addr: SocketAddr,
    state: SharedState,
    root: Option<PathBuf>,
) -> io::Result<()> {
    let _ = stream.set_nodelay(true);
    let head = read_http_head(&mut stream).await?;

    if head.path == "/assets/beam.svg" {
        let svg = asset(&root, "assets/beam.svg", embedded_assets::BEAM_SVG).await;
        return send_response(&mut stream, "200 OK", "image/svg+xml", &svg).await;
    }

    // "/drop/SECRET/rest"
    let (token, sub) = match head.path.strip_prefix("/drop/") {
        Some(rest) => match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        },
        None => ("", ""),
    };
    let allowed = {
        let mut s = state.lock();
        let ok = s.mode != DiscoverMode::Off && same_secret(token, &s.turbo_token);
        if ok {
            s.turbo_used = Instant::now();
        }
        ok
    };
    if !allowed {
        return send_response(
            &mut stream,
            "403 Forbidden",
            "text/plain; charset=utf-8",
            b"Invalid or expired Beam QR session. Scan the active QR code in Beam.",
        )
        .await;
    }

    match (head.method.as_str(), sub) {
        ("GET", "") | ("GET", "/") => {
            let html = asset(&root, "ui/mobile.html", embedded_assets::MOBILE_HTML).await;
            send_page(&mut stream, &html, "").await
        }
        ("GET", "/staged") => {
            let (dev_name, staged) = {
                let s = state.lock();
                (s.device_name.clone(), s.staged.clone())
            };
            send_json(
                &mut stream,
                "200 OK",
                &serde_json::json!({
                    "device_name": dev_name,
                    "staged": staged,
                }),
            )
            .await
        }
        ("GET", s) if s.starts_with("/download/") => {
            let fid = &s["/download/".len()..];
            let found = {
                state.lock()
                    .staged
                    .iter()
                    .find(|f| f.id == fid)
                    .map(|f| (f.name.clone(), f.size, f.path.clone()))
            };
            let Some((name, size, path)) = found else {
                return send_response(&mut stream, "404 Not Found", "text/plain", b"File not found")
                    .await;
            };
            let (Ok(mut file), Ok(meta)) =
                (tokio::fs::File::open(&path).await, tokio::fs::metadata(&path).await)
            else {
                return send_response(&mut stream, "404 Not Found", "text/plain", b"File not found")
                    .await;
            };
            // The file may have changed since it was queued.
            let size = if meta.is_file() { meta.len() } else { size };
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\n\
                 Content-Disposition: {}\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
                attachment(&name)
            );
            stream.write_all(hdr.as_bytes()).await?;
            let mut buf = vec![0u8; CHUNK];
            let mut left = size;
            while left > 0 {
                let want = left.min(CHUNK as u64) as usize;
                let n = file.read(&mut buf[..want]).await?;
                if n == 0 {
                    break;
                }
                tokio::time::timeout(STALL_TIME, stream.write_all(&buf[..n]))
                    .await
                    .map_err(|_| stalled())??;
                left -= n as u64;
                state.lock().turbo_used = Instant::now();
            }
            stream.flush().await
        }
        ("POST", "/upload") => {
            let file_name = head
                .query
                .get("name")
                .cloned()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "turbo-upload.bin".into());
            let Some(total) = head.content_length else {
                return send_error(&mut stream, "411 Length Required", "no_length").await;
            };
            let file_name = files::safe_name(&file_name);
            let sender_label = head
                .query
                .get("sender")
                .and_then(|s| clean_label(s))
                .unwrap_or_else(|| format!("Phone · {}", peer_addr.ip()));
            let device_kind = classify_device(&sender_label, "").to_string();
            let download_dir = { state.lock().save_dir() };

            let tid = format!("turbo-{}", random_hex(5));
            {
                let mut s = state.lock();
                s.transfers.insert(
                    0,
                    TransferView {
                        id: tid.clone(),
                        peer_id: None,
                        direction: "receive".into(),
                        peer_name: sender_label.clone(),
                        peer_model: "QR".into(),
                        device_kind: device_kind.clone(),
                        transport: "turbo".into(),
                        status: "transferring".into(),
                        bytes_done: 0,
                        bytes_total: total,
                        speed_bps: 0,
                        current_file: file_name.clone(),
                        summary: file_name.clone(),
                        thumbnail: None,
                        saved_paths: Vec::new(),
                        urls: Vec::new(),
                        text: None,
                        as_file: false,
                        error: None,
                        code: None,
                        needs_confirm: false,
                        can_retry: false,
                        agent: false,
                        agents_there: false,
                        started_ms: now_ms(),
                        updated_ms: now_ms(),
                        started_at: Instant::now(),
                        last_sample_at: Instant::now(),
                        last_sample_bytes: 0,
                    },
                );
            }
            state.broadcast_state();

            let cancel = state.cancellable(&tid);
            let mut last_emit = Instant::now();
            let saved = tokio::select! {
                r = save_body(&mut stream, &head, total, &download_dir, &file_name, |received| {
                    if last_emit.elapsed() >= Duration::from_millis(100) {
                        last_emit = Instant::now();
                        state.update_transfer_progress(&tid, received, Some(total), Some(&file_name));
                    }
                }) => r,
                _ = cancel.notified() => {
                    state.end_transfer(&tid, "cancelled", None);
                    return send_error(&mut stream, "409 Conflict", "cancelled").await;
                }
            };
            let dest = match saved {
                Ok(d) => d,
                Err(e) => {
                    let code = match e.kind() {
                        io::ErrorKind::StorageFull => "disk_full",
                        io::ErrorKind::PermissionDenied => "no_permission",
                        io::ErrorKind::TimedOut => "stalled",
                        _ => "interrupted",
                    };
                    state.end_transfer(&tid, "failed", Some(code.into()));
                    return send_error(&mut stream, "500 Internal Server Error", code).await;
                }
            };
            let received = total;

            let thumb_uri = thumb::make_data_uri(&dest).await;
            let saved_str = dest.display().to_string();
            {
                let mut s = state.lock();
                s.cancels.remove(&tid);
                if let Some(t) = s.transfers.iter_mut().find(|t| t.id == tid) {
                    t.status = "completed".into();
                    t.bytes_done = received;
                    t.bytes_total = received;
                    t.thumbnail = thumb_uri.clone();
                    t.saved_paths = vec![saved_str.clone()];
                    t.updated_ms = now_ms();
                }
            }
            state.record_history(HistoryEntry {
                id: tid,
                direction: "receive".into(),
                peer_name: sender_label,
                peer_model: "QR".into(),
                device_kind: device_kind.clone(),
                transport: "turbo".into(),
                summary: file_name,
                total_bytes: received,
                thumbnail: thumb_uri,
                paths: vec![saved_str.clone()],
                urls: Vec::new(),
                text: None,
                agent: false,
                timestamp_ms: now_ms(),
            });

            send_json(
                &mut stream,
                "200 OK",
                &serde_json::json!({ "ok": true, "bytes": received }),
            )
            .await
        }
        _ => send_response(&mut stream, "404 Not Found", "text/plain", b"Not Found").await,
    }
}

/// A download header that keeps names in Hebrew, or any script, intact.
fn attachment(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|c| if c.is_ascii_graphic() && !matches!(c, '"' | '\\' | '%') || c == ' ' { c } else { '_' })
        .collect();
    let mut encoded = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

/// Held while Beam starts, until others can find it. `None` if it can't be had, which must not
/// keep Beam from starting.
pub async fn start_lock() -> Option<std::fs::File> {
    let dir = crate::state::config_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("start.lock")).ok()?;
    for _ in 0..300 {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock) => tokio::time::sleep(Duration::from_millis(50)).await,
            Err(std::fs::TryLockError::Error(_)) => return None,
        }
    }
    None
}

/// The window address of a copy of Beam that this user already runs. A copy of another version
/// was left running by an update: it is closed, so that the new one takes its place.
pub async fn running_window_url() -> Option<String> {
    let engine = Running::find().await?;
    let port = engine.port;
    if engine.version == env!("CARGO_PKG_VERSION") {
        return Some(window_url(port, &engine.key));
    }
    engine.ask("POST", "/api/action", r#"{"action":"quit"}"#, QUICK).await?;
    for _ in 0..50 {
        if TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    None
}

/// How long a running engine may take for an answer that it has ready.
pub const QUICK: Duration = Duration::from_secs(2);

/// An engine that this user already runs, as another program of theirs reaches it.
pub struct Running {
    port: u16,
    key: String,
    pub version: String,
}

impl Running {
    /// Only a user who can read the session file finds it.
    pub async fn find() -> Option<Self> {
        let text = std::fs::read_to_string(crate::state::session_path()).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        let engine = Self {
            port: u16::try_from(v["port"].as_u64()?).ok()?,
            key: v["key"].as_str()?.into(),
            version: v["version"].as_str().unwrap_or_default().into(),
        };
        // The file may be left over from a crash, and the port may belong to somebody else's
        // program by now. It gets nothing from us before it shows that it knows the key.
        let ask = random_hex(16);
        let (status, answer) = engine.send("GET", &format!("/hello?ask={ask}"), "", QUICK, false).await?;
        if status == 200 && same_secret(&String::from_utf8_lossy(&answer), &proof(&engine.key, engine.port, &ask)) {
            return Some(engine);
        }
        // Beam 3.1 can't show that. It is only ever asked to close.
        let old = engine.version != env!("CARGO_PKG_VERSION");
        (old && engine.ask("GET", "/api/state", "", QUICK).await?.0 == 200).then_some(engine)
    }

    /// Sends one request and returns the status and the body of the answer.
    pub async fn ask(&self, method: &str, path: &str, body: &str, within: Duration) -> Option<(u16, Vec<u8>)> {
        self.send(method, path, body, within, true).await
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: &str,
        within: Duration,
        with_key: bool,
    ) -> Option<(u16, Vec<u8>)> {
        let cookie = if with_key { format!("Cookie: {}={}\r\n", cookie_name(self.port), self.key) } else { String::new() };
        let ask = async {
            let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await.ok()?;
            let req = format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{cookie}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                self.port,
                body.len()
            );
            s.write_all(req.as_bytes()).await.ok()?;
            let mut answer = Vec::new();
            s.read_to_end(&mut answer).await.ok()?;
            let cut = find_double_crlf(&answer)?;
            let status = std::str::from_utf8(answer.get(..12)?).ok()?.strip_prefix("HTTP/1.1 ")?.parse().ok()?;
            Some((status, answer.split_off(cut + 4)))
        };
        tokio::time::timeout(within, ask).await.ok()?
    }
}

pub fn window_url(port: u16, key: &str) -> String {
    format!("http://127.0.0.1:{port}/?key={key}")
}

/// Tells the app windows of this user, and nobody else, how to reach this engine.
pub fn write_session(port: u16, key: &str) -> io::Result<()> {
    let info = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "pid": std::process::id(),
        "port": port,
        "key": key,
        "url": window_url(port, key),
        "cookie": format!("{}={key}", cookie_name(port)),
    });
    identity::write_private(&crate::state::session_path(), info.to_string().as_bytes())
}

/// Removes the session file, unless a newer engine has already written its own.
pub fn remove_session() {
    let path = crate::state::session_path();
    let ours = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|v| v["pid"] == std::process::id());
    if ours {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(pairs: &[(&str, &str)]) -> ParsedHead {
        ParsedHead {
            method: "POST".into(),
            path: "/".into(),
            query: HashMap::new(),
            headers: pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            content_length: None,
            leftover: Vec::new(),
        }
    }

    #[test]
    fn only_our_own_window_gets_in() {
        let ok = [("host", "127.0.0.1:5"), ("cookie", "a=b; beam_5=secret")];
        assert!(from_our_window(&head(&ok), 5, "secret"));
        assert!(!from_our_window(&head(&ok), 5, "other!"));
        for (k, v) in [("host", "evil.example"), ("origin", "https://evil.example"), ("origin", "null")] {
            let mut h = head(&ok);
            h.headers.insert(k.into(), v.into());
            assert!(!from_our_window(&h, 5, "secret"), "{k}: {v}");
        }
        assert!(!from_our_window(&head(&[("host", "127.0.0.1:5")]), 5, "secret"));
    }

    #[test]
    fn download_names_stay_whole_and_cannot_add_headers() {
        let h = attachment("תמונה\r\nX: 1\".jpg");
        assert!(!h.contains('\r') && !h.contains('\n') && h.is_ascii());
        assert!(h.contains("filename*=UTF-8''%D7%AA"));
    }
}
