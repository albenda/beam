//! Computer-to-computer transfers: discovery by UDP broadcast, files over mutual TLS 1.3.
//!
//! A broadcast says "a device with this id is at this address" and proves nothing. The
//! sender then checks in the TLS handshake that the other side holds the key behind that
//! id, and the receiver learns the sender's id the same way. After the handshake:
//!
//! ```text
//! sender                              receiver
//! hello  {name, commit}        ->
//!                              <-     welcome {nonce}
//! offer  {nonce, files, urls}  ->            (both screens can now show the same 6 digits)
//!                              <-     accept | decline
//!         (the person who sends says that the digits match, unless they did so before)
//! file bytes, back to back     ->
//!                              <-     done
//! ```

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::Notify;
use tokio::time::timeout;
use tokio_rustls::{TlsAcceptor, TlsConnector};

use crate::files::{self, Outgoing, PartFile};
use crate::identity::{self, commitment, pairing_code};
use crate::net;
use crate::state::{
    AutoAcceptMode, DiscoverMode, FileOfferItem, HistoryEntry, IncomingPromptView, PeerEndpoint,
    PendingIncoming, SharedState, TransferView, classify_device, own_kind, clean_label, now_ms, random_hex,
    summarize_files,
};
use crate::thumb;

const DISCOVERY_PORT: u16 = 47820;
const APP_TAG: &str = "beam/3";
const MODEL: &str = "Beam";

const HANDSHAKE_TIME: Duration = Duration::from_secs(10);
const PROMPT_TIME: Duration = Duration::from_secs(60);
/// How long the sender may take to compare the digits after the receiver said yes. The
/// receiver gives up after `STALL_TIME`.
const CONFIRM_TIME: Duration = Duration::from_secs(25);
/// How long a transfer may stand still before it counts as broken.
const STALL_TIME: Duration = Duration::from_secs(30);
const MAX_MESSAGE: u64 = 8 << 20;
const MAX_FILES: usize = 20_000;
const MAX_URLS: usize = 20;
const MAX_PROMPTS: usize = 8;
const MAX_PEERS: usize = 100;
const CHUNK: usize = 256 << 10;

#[derive(Serialize, Deserialize)]
struct Beacon {
    app: String,
    id: String,
    name: String,
    #[serde(default)]
    kind: String,
    port: u16,
    /// Asks for announcements straight to this address. iOS keeps broadcasts from apps.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    direct: bool,
}

/// A device found through Bonjour, the only way an iPhone may look around.
#[derive(Deserialize)]
pub struct Service {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: String,
    /// Where it takes files.
    pub port: u16,
    /// Where it listens for announcements.
    #[serde(default = "discovery_port")]
    pub udp: u16,
    pub ips: Vec<Ipv4Addr>,
}

/// Phones don't broadcast; they announce themselves to each device that Bonjour found.
const PHONE: bool = cfg!(target_os = "ios");

#[derive(Serialize, Deserialize, Clone)]
struct FileInfo {
    name: String,
    size: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Msg {
    Hello {
        name: String,
        commit: String,
    },
    Welcome {
        nonce: String,
    },
    Offer {
        nonce: String,
        #[serde(default)]
        files: Vec<FileInfo>,
        #[serde(default)]
        urls: Vec<String>,
    },
    Accept,
    Decline,
    Done,
}

pub(crate) fn discovery_port() -> u16 {
    std::env::var("BEAM_DISCOVERY_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DISCOVERY_PORT)
}

pub fn start(state: SharedState, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    tokio::spawn(async move {
        let acceptor = match state.identity.server_config() {
            Ok(c) => TlsAcceptor::from(c),
            Err(e) => {
                tracing::error!("cannot set up encryption, computer-to-computer is off: {e}");
                return;
            }
        };
        // A fixed port, so that a firewall can be opened for it. A second user of the same
        // computer gets another one.
        let usual = TcpListener::bind((Ipv4Addr::UNSPECIFIED, discovery_port())).await;
        let listener = match usual {
            Ok(l) => l,
            Err(_) => match TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await {
                Ok(l) => l,
                Err(e) => {
                    tracing::error!("cannot listen on the network: {e}");
                    return;
                }
            },
        };
        let Ok(local_addr) = listener.local_addr() else {
            return;
        };
        state.lock().lan_port = local_addr.port();
        state.broadcast_state();
        tokio::spawn(run_discovery(state.clone(), local_addr.port(), shutdown.clone()));

        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    state.lock().lan_port = 0;
                    return;
                }
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        let (st, acc) = (state.clone(), acceptor.clone());
                        tokio::spawn(async move {
                            if let Err(e) = receive(st, acc, stream).await {
                                tracing::debug!("incoming connection ended: {e}");
                            }
                        });
                    }
                    // Out of file handles, for example. Don't spin.
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                }
            }
        }
    });
}

async fn run_discovery(
    state: SharedState,
    tcp_port: u16,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let udp_port = discovery_port();
    #[cfg(not(target_os = "ios"))]
    let mut bonjour = crate::bonjour::Advert::new();
    let sock = match make_broadcast_udp(udp_port).and_then(UdpSocket::from_std) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("cannot look for other computers (UDP {udp_port}): {e}");
            return;
        }
    };

    let mut tick = tokio::time::interval(Duration::from_millis(1800));
    let mut buf = [0u8; 2048];
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                // Say goodbye, so that others drop us at once.
                announce(&state, &sock, udp_port, 0).await;
                #[cfg(not(target_os = "ios"))]
                bonjour.stop();
                return;
            }
            _ = tick.tick() => {
                let off = state.lock().mode == DiscoverMode::Off;
                announce(&state, &sock, udp_port, if off { 0 } else { tcp_port }).await;
                #[cfg(not(target_os = "ios"))]
                bonjour.update(&state, if off { 0 } else { tcp_port });
                state.housekeeping();
            }
            recv = sock.recv_from(&mut buf) => {
                // Windows reports an earlier send's failure here; that isn't fatal.
                let Ok((n, from)) = recv else { continue };
                if let Ok(b) = serde_json::from_slice::<Beacon>(&buf[..n])
                    && note_beacon(&state, b, from)
                {
                    state.broadcast_state();
                }
            }
        }
    }
}

async fn announce(state: &SharedState, sock: &UdpSocket, udp_port: u16, tcp_port: u16) {
    let (beacon, direct) = {
        let s = state.lock();
        let mut direct: Vec<SocketAddr> = s.peers.values().filter_map(|p| p.direct_addr).collect();
        direct.extend(s.found.values().flatten());
        direct.sort();
        direct.dedup();
        let beacon = Beacon {
            app: APP_TAG.into(),
            id: s.my_id.clone(),
            name: s.device_name.clone(),
            kind: own_kind().into(),
            port: tcp_port,
            direct: PHONE,
        };
        (beacon, direct)
    };
    if let Ok(bytes) = serde_json::to_vec(&beacon) {
        if !PHONE {
            for ip in net::broadcast_targets() {
                let _ = sock.send_to(&bytes, SocketAddr::new(IpAddr::V4(ip), udp_port)).await;
            }
        }
        for to in direct {
            let _ = sock.send_to(&bytes, to).await;
        }
    }
}

/// Records what a broadcast claims. Returns whether the screen should change.
fn note_beacon(state: &SharedState, b: Beacon, from: SocketAddr) -> bool {
    if b.app != APP_TAG || !identity::is_fingerprint(&b.id) {
        return false;
    }
    let mut s = state.lock();
    if b.id == s.my_id {
        return false;
    }
    let key = format!("lan:{}", b.id);
    if b.port == 0 {
        // A goodbye proves nothing either. At least it must come from where the device is, or
        // anyone could hide it and take its place on the screen.
        let same_place = s.peers.get(&key).and_then(|p| p.lan_addr).is_some_and(|a| a.ip() == from.ip());
        return same_place && s.peers.remove(&key).is_some();
    }
    if !s.peers.contains_key(&key) && s.peers.len() >= MAX_PEERS {
        return false;
    }
    let name = clean_label(&b.name).unwrap_or_else(|| MODEL.into());
    let trusted = s.contacts.contains_key(&key);
    let old = s.peers.insert(
        key.clone(),
        PeerEndpoint {
            trusted,
            device_kind: match b.kind.as_str() {
                "mac" | "macbook" | "iphone" | "ipad" => b.kind.clone(),
                _ => classify_device(&name, "").into(),
            },
            id: key,
            name: name.clone(),
            model: MODEL.into(),
            transport: "lan".into(),
            last_seen_ms: now_ms(),
            last_seen: Instant::now(),
            airdrop_addr: None,
            airdrop_mac: None,
            airdrop_flags: 0,
            lan_addr: Some(SocketAddr::new(from.ip(), b.port)),
            direct_addr: b.direct.then_some(from),
        },
    );
    old.is_none_or(|o| o.name != name)
}

/// Shows a device that Bonjour found, and keeps announcing us to it. From then on it is
/// treated like any other: its own announcements keep it on screen.
pub fn found(state: &SharedState, service: Service) {
    let Some(ip) = service.ips.first() else { return };
    let from = SocketAddr::new(IpAddr::V4(*ip), service.udp);
    if service.id == state.lock().my_id || !identity::is_fingerprint(&service.id) {
        return;
    }
    let addrs = service.ips.iter().take(8).map(|ip| SocketAddr::new(IpAddr::V4(*ip), service.udp));
    {
        let mut s = state.lock();
        if s.found.len() < MAX_PEERS {
            s.found.insert(service.id.clone(), addrs.collect());
        }
    }
    let known = state.lock().peers.contains_key(&format!("lan:{}", service.id));
    let beacon = Beacon {
        app: APP_TAG.into(),
        id: service.id,
        name: service.name,
        kind: service.kind,
        port: service.port,
        direct: false,
    };
    // An address that announcements already come from is known to work, so keep that one.
    if !known && note_beacon(state, beacon, from) {
        state.broadcast_state();
    }
}

/// Bonjour says that the device is gone.
pub fn lost(state: &SharedState, id: &str) {
    let gone = {
        let mut s = state.lock();
        s.found.remove(id);
        s.peers.remove(&format!("lan:{id}")).is_some()
    };
    if gone {
        state.broadcast_state();
    }
}

fn make_broadcast_udp(port: u16) -> io::Result<std::net::UdpSocket> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    sock.set_reuse_address(true)?;
    #[cfg(unix)]
    sock.set_reuse_port(true)?;
    sock.set_broadcast(true)?;
    sock.set_nonblocking(true)?;
    sock.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port).into())?;
    Ok(sock.into())
}

fn stalled() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "stalled")
}

fn bad(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, msg: &Msg) -> io::Result<()> {
    let mut line = serde_json::to_vec(msg).map_err(io::Error::other)?;
    line.push(b'\n');
    timeout(STALL_TIME, async {
        w.write_all(&line).await?;
        w.flush().await
    })
    .await
    .map_err(|_| stalled())?
}

async fn read_msg<R: AsyncBufRead + Unpin>(r: &mut R, within: Duration) -> io::Result<Msg> {
    let mut line = Vec::new();
    let n = timeout(within, (&mut *r).take(MAX_MESSAGE).read_until(b'\n', &mut line))
        .await
        .map_err(|_| stalled())??;
    if n == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed"));
    }
    if line.last() != Some(&b'\n') {
        return Err(bad("message too long or cut off"));
    }
    serde_json::from_slice(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// The reason a transfer failed, as a short code that the window translates.
fn error_code(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::TimedOut => "stalled",
        io::ErrorKind::ConnectionRefused | io::ErrorKind::HostUnreachable => "unreachable",
        io::ErrorKind::StorageFull => "disk_full",
        io::ErrorKind::PermissionDenied => "no_permission",
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe => "interrupted",
        _ => return e.to_string(),
    }
    .into()
}

fn offer_items(infos: &[FileInfo]) -> Vec<FileOfferItem> {
    infos
        .iter()
        .map(|f| FileOfferItem {
            name: files::shown_name(&f.name),
            file_type: "public.data".into(),
            size: Some(f.size),
            is_dir: false,
        })
        .collect()
}

/// "Holiday" for a folder's worth of files, else the usual summary.
fn summary_of(infos: &[FileInfo], urls: &[String], lang: &str) -> String {
    if urls.is_empty()
        && let Some((top, _)) = infos.first().and_then(|f| f.name.split_once('/'))
        && infos.iter().all(|f| f.name.split_once('/').is_some_and(|(t, _)| t == top))
    {
        return files::shown_name(top);
    }
    summarize_files(&offer_items(infos), urls, lang)
}

fn is_web_link(u: &str) -> bool {
    u.len() < 4096
        && !u.chars().any(|c| c.is_control() || c.is_whitespace())
        && url::Url::parse(u).is_ok_and(|p| matches!(p.scheme(), "http" | "https"))
}

async fn receive(state: SharedState, acceptor: TlsAcceptor, tcp: TcpStream) -> io::Result<()> {
    let _ = tcp.set_nodelay(true);
    let tls = timeout(HANDSHAKE_TIME, acceptor.accept(tcp)).await.map_err(|_| stalled())??;
    let sender_id = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .map(identity::fingerprint)
        .ok_or_else(|| bad("no certificate"))?;
    let sender_key = format!("lan:{sender_id}");
    let mut io = BufReader::with_capacity(CHUNK, tls);

    let Msg::Hello { name, commit } = read_msg(&mut io, HANDSHAKE_TIME).await? else {
        return Err(bad("expected hello"));
    };
    let my_nonce = random_hex(16);
    write_msg(io.get_mut(), &Msg::Welcome { nonce: my_nonce.clone() }).await?;
    let Msg::Offer { nonce, files, urls } = read_msg(&mut io, HANDSHAKE_TIME).await? else {
        return Err(bad("expected offer"));
    };
    if commitment(&nonce) != commit {
        return Err(bad("the pairing numbers don't match"));
    }
    let total = files.iter().try_fold(0u64, |sum, f| sum.checked_add(f.size));
    let Some(total) = total.filter(|_| {
        files.len() <= MAX_FILES
            && urls.len() <= MAX_URLS
            && (files.is_empty() != urls.is_empty())
            && urls.iter().all(|u| is_web_link(u))
    }) else {
        return Err(bad("bad offer"));
    };

    let name = clean_label(&name).unwrap_or_else(|| MODEL.into());
    let code = pairing_code(&sender_id, &state.identity.fingerprint(), &nonce, &my_nonce);
    let summary = summary_of(&files, &urls, &state.lock().language);
    let tid = format!("lan-rx-{}", random_hex(5));

    // Check and reserve a place among the open questions in one step.
    let (auto, trusted, refused, answer, dir) = {
        let mut s = state.lock();
        let trusted = s.contacts.contains_key(&sender_key);
        let auto = s.auto_accept == AutoAcceptMode::Always
            || (s.auto_accept == AutoAcceptMode::Trusted && trusted);
        let refused = s.mode == DiscoverMode::Off
            || (s.mode == DiscoverMode::Contacts && !trusted)
            || (!auto
                && (s.incoming.len() >= MAX_PROMPTS
                    || s.incoming.values().any(|p| p.view.sender_key == sender_key)));
        let mut answer = None;
        if !refused {
            let view = new_transfer(
                &tid, &sender_key, &s.kind_of(&sender_key, &name), "receive", &name, &summary, total, &urls,
                if auto { "transferring" } else { "asking" },
            );
            s.transfers.insert(0, view);
            if !auto {
                let (tx, rx) = tokio::sync::oneshot::channel();
                let view = IncomingPromptView {
                    id: tid.clone(),
                    sender_name: name.clone(),
                    sender_model: MODEL.into(),
                    sender_key: sender_key.clone(),
                    device_kind: s.kind_of(&sender_key, &name),
                    transport: "lan".into(),
                    thumbnail: None,
                    summary: summary.clone(),
                    files: offer_items(&files[..files.len().min(200)]),
                    urls: urls.clone(),
                    total_bytes: total,
                    created_ms: now_ms(),
                    timeout_secs: PROMPT_TIME.as_secs(),
                    trusted,
                    can_trust: !trusted,
                    code: (!trusted).then(|| code.clone()),
                };
                s.incoming.insert(tid.clone(), PendingIncoming { view, reply: Some(tx) });
                answer = Some(rx);
            }
        }
        (auto, trusted, refused, answer, s.download_dir.clone())
    };
    if refused {
        write_msg(io.get_mut(), &Msg::Decline).await?;
        return io.get_mut().shutdown().await;
    }

    let cancel = state.cancellable(&tid);
    if auto {
        state.broadcast_event(
            "incoming_auto_accepted",
            serde_json::json!({ "id": tid, "sender_name": name, "summary": summary }),
        );
    } else {
        state.broadcast_event("incoming_prompt", serde_json::json!({
            "id": tid, "sender_name": name, "summary": summary,
        }));
    }
    if let Some(answer) = answer {
        let accepted = tokio::select! {
            a = answer => a.unwrap_or(false),
            _ = tokio::time::sleep(PROMPT_TIME) => false,
            // The sender says nothing while we decide, so anything here means it gave up.
            _ = io.fill_buf() => {
                state.end_transfer(&tid, "failed", Some("withdrawn".into()));
                return Ok(());
            }
        };
        if !accepted {
            state.end_transfer(&tid, "declined", None);
            write_msg(io.get_mut(), &Msg::Decline).await?;
            return io.get_mut().shutdown().await;
        }
    }

    // The sender may still be comparing: keep the digits up until the first bytes arrive.
    if let Some(t) = state.lock().transfers.iter_mut().find(|t| t.id == tid) {
        t.status = "transferring".into();
        t.code = (!trusted).then_some(code);
    }
    state.broadcast_state();
    let result = tokio::select! {
        r = receive_files(&state, &mut io, &tid, &dir, &files, total) => r,
        _ = cancel.notified() => {
            state.end_transfer(&tid, "cancelled", None);
            return Ok(());
        }
    };
    match result {
        Ok(saved) => {
            finish(&state, &tid, "receive", &name, summary, total, &saved, urls).await;
            Ok(())
        }
        Err(e) => {
            state.end_transfer(&tid, "failed", Some(error_code(&e)));
            Err(e)
        }
    }
}

/// Undoes a half-received offer: a folder that didn't arrive whole is removed again.
struct NewFolders(Vec<PathBuf>);

impl Drop for NewFolders {
    fn drop(&mut self) {
        for d in &self.0 {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

async fn receive_files<S>(
    state: &SharedState,
    io: &mut BufReader<S>,
    tid: &str,
    download_dir: &Path,
    files: &[FileInfo],
    total: u64,
) -> io::Result<Vec<PathBuf>>
where
    S: tokio::io::AsyncRead + AsyncWrite + Unpin,
{
    write_msg(io.get_mut(), &Msg::Accept).await?;
    let mut got = 0u64;
    let mut saved: Vec<PathBuf> = Vec::new();
    let mut tops: HashMap<String, PathBuf> = HashMap::new();
    let mut new_folders = NewFolders(Vec::new());
    let mut buf = vec![0u8; CHUNK];
    let mut last_emit = Instant::now();

    for f in files {
        // "Holiday/day 1/a.jpg": the first part is a new folder of our own making, and each
        // later part is cleaned on its own, so no name can climb out of it.
        let parts: Vec<&str> = f.name.split('/').filter(|p| !p.is_empty()).collect();
        let (leaf, folders) = parts.split_last().ok_or_else(|| bad("bad file name"))?;
        if folders.len() > 32 {
            return Err(bad("folders too deep"));
        }
        let mut dir = download_dir.to_path_buf();
        if let Some((top, inner)) = folders.split_first() {
            dir = match tops.get(*top) {
                Some(d) => d.clone(),
                None => {
                    let d = files::create_unique_dir(download_dir, top)?;
                    new_folders.0.push(d.clone());
                    tops.insert((*top).to_string(), d.clone());
                    saved.push(d.clone());
                    d
                }
            };
            for p in inner {
                dir.push(files::safe_name(p));
            }
            std::fs::create_dir_all(&dir)?;
        }

        let mut out = PartFile::create(&dir, leaf).await?;
        let mut left = f.size;
        while left > 0 {
            let want = left.min(CHUNK as u64) as usize;
            let n = timeout(STALL_TIME, io.read(&mut buf[..want])).await.map_err(|_| stalled())??;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            out.write_all(&buf[..n]).await?;
            left -= n as u64;
            got += n as u64;
            if last_emit.elapsed() >= Duration::from_millis(100) {
                last_emit = Instant::now();
                state.update_transfer_progress(tid, got, Some(total), Some(&files::shown_name(&f.name)));
            }
        }
        let path = out.finish().await?;
        if folders.is_empty() {
            saved.push(path);
        }
    }
    // The files are safely here. If this last message is lost, only the sender is unsure.
    if write_msg(io.get_mut(), &Msg::Done).await.is_ok() {
        let _ = io.get_mut().shutdown().await;
    }
    new_folders.0.clear();
    Ok(saved)
}

#[allow(clippy::too_many_arguments)]
fn new_transfer(
    tid: &str,
    peer_id: &str,
    device_kind: &str,
    direction: &str,
    peer_name: &str,
    summary: &str,
    total: u64,
    urls: &[String],
    status: &str,
) -> TransferView {
    TransferView {
        id: tid.into(),
        peer_id: Some(peer_id.into()),
        direction: direction.into(),
        peer_name: peer_name.into(),
        peer_model: MODEL.into(),
        device_kind: device_kind.into(),
        transport: "lan".into(),
        status: status.into(),
        bytes_done: 0,
        bytes_total: total,
        speed_bps: 0,
        current_file: summary.into(),
        summary: summary.into(),
        thumbnail: None,
        saved_paths: Vec::new(),
        urls: urls.to_vec(),
        error: None,
        code: None,
        needs_confirm: false,
        started_ms: now_ms(),
        updated_ms: now_ms(),
        started_at: Instant::now(),
        last_sample_at: Instant::now(),
        last_sample_bytes: 0,
    }
}

#[allow(clippy::too_many_arguments)]
async fn finish(
    state: &SharedState,
    tid: &str,
    direction: &str,
    peer_name: &str,
    summary: String,
    total: u64,
    paths: &[PathBuf],
    urls: Vec<String>,
) {
    let thumbnail = match paths.first() {
        Some(p) => thumb::make_data_uri(p).await,
        None => None,
    };
    let paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    let mut device_kind = String::new();
    if let Some(t) = state.lock().transfers.iter_mut().find(|t| t.id == tid) {
        device_kind = t.device_kind.clone();
        t.bytes_done = total;
        t.thumbnail = thumbnail.clone();
        t.saved_paths = paths.clone();
        t.code = None;
    }
    state.end_transfer(tid, "completed", None);
    state.record_history(HistoryEntry {
        id: tid.into(),
        direction: direction.into(),
        peer_name: peer_name.into(),
        peer_model: MODEL.into(),
        device_kind,
        transport: "lan".into(),
        summary,
        total_bytes: total,
        thumbnail,
        paths,
        urls,
        timestamp_ms: now_ms(),
    });
}

enum Outcome {
    Delivered,
    Declined,
}

pub async fn send(
    state: SharedState,
    peer: PeerEndpoint,
    paths: Vec<PathBuf>,
    urls: Vec<String>,
) -> Result<(), String> {
    let addr = peer.lan_addr.ok_or("peer_gone")?;
    let expected_id = peer.id.strip_prefix("lan:").ok_or("peer_gone")?.to_string();
    if urls.iter().any(|u| !is_web_link(u)) {
        return Err("bad_link".into());
    }
    let list = {
        let paths = paths.clone();
        tokio::task::spawn_blocking(move || files::collect(&paths))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| error_code(&e))?
    };
    if list.is_empty() && urls.is_empty() {
        return Err("nothing_to_send".into());
    }
    let infos: Vec<FileInfo> =
        list.iter().map(|f| FileInfo { name: f.name.clone(), size: f.size }).collect();
    let total: u64 = infos.iter().map(|i| i.size).sum();
    let summary = summary_of(&infos, &urls, &state.lock().language);

    let tid = format!("lan-tx-{}", random_hex(5));
    state.lock().transfers.insert(
        0,
        new_transfer(&tid, &peer.id, &peer.device_kind, "send", &peer.name, &summary, total, &urls, "asking"),
    );
    let cancel = state.cancellable(&tid);
    state.broadcast_state();

    tokio::spawn(async move {
        let result = tokio::select! {
            r = send_files(&state, addr, &expected_id, &peer.name, &tid, &list, infos, &urls, total) => r,
            _ = cancel.notified() => {
                state.end_transfer(&tid, "cancelled", None);
                return;
            }
        };
        match result {
            Ok(Outcome::Delivered) => {
                finish(&state, &tid, "send", &peer.name, summary, total, &paths, urls).await;
            }
            Ok(Outcome::Declined) => state.end_transfer(&tid, "declined", None),
            Err(e) => state.end_transfer(&tid, "failed", Some(error_code(&e))),
        }
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn send_files(
    state: &SharedState,
    addr: SocketAddr,
    expected_id: &str,
    peer_name: &str,
    tid: &str,
    list: &[Outgoing],
    infos: Vec<FileInfo>,
    urls: &[String],
    total: u64,
) -> io::Result<Outcome> {
    let connector = TlsConnector::from(state.identity.client_config()?);
    let tls = timeout(HANDSHAKE_TIME, async {
        let tcp = TcpStream::connect(addr).await?;
        let _ = tcp.set_nodelay(true);
        let name = ServerName::try_from("beam.local").map_err(io::Error::other)?;
        connector.connect(name, tcp).await
    })
    .await
    .map_err(|_| io::Error::from(io::ErrorKind::HostUnreachable))??;
    let actual = tls.get_ref().1.peer_certificates().and_then(|c| c.first()).map(identity::fingerprint);
    if actual.as_deref() != Some(expected_id) {
        return Err(io::Error::other("wrong_device"));
    }
    let mut io = BufReader::with_capacity(16 << 10, tls);

    let nonce = random_hex(16);
    let my_name = state.lock().device_name.clone();
    write_msg(io.get_mut(), &Msg::Hello { name: my_name, commit: commitment(&nonce) }).await?;
    let Msg::Welcome { nonce: theirs } = read_msg(&mut io, HANDSHAKE_TIME).await? else {
        return Err(bad("expected welcome"));
    };
    let code = pairing_code(&state.identity.fingerprint(), expected_id, &nonce, &theirs);
    // The handshake proves that this is the device on screen, not that it is whose name it
    // shows. Only a person who compares the digits can tell, so nothing is sent before that.
    // The offer itself already carries links, so for them there is nothing left to hold back.
    let confirmed = {
        let mut guard = state.lock();
        let s = &mut *guard;
        let key = format!("lan:{expected_id}");
        let known = s.contacts.contains_key(&key) || s.confirmed.get(&key).is_some_and(|n| n == peer_name);
        let wait = (!known && !list.is_empty()).then(|| Arc::new(Notify::new()));
        if let Some(w) = &wait {
            s.confirms.insert(tid.into(), w.clone());
        }
        if let Some(t) = s.transfers.iter_mut().find(|t| t.id == tid) {
            t.code = (!known).then_some(code);
            t.needs_confirm = wait.is_some();
        }
        wait
    };
    state.broadcast_state();

    write_msg(io.get_mut(), &Msg::Offer { nonce, files: infos, urls: urls.to_vec() }).await?;
    match read_msg(&mut io, PROMPT_TIME + HANDSHAKE_TIME).await? {
        Msg::Accept => {}
        Msg::Decline => return Ok(Outcome::Declined),
        _ => return Err(bad("unexpected answer")),
    }
    if let Some(confirmed) = confirmed {
        tokio::select! {
            () = confirmed.notified() => {}
            () = tokio::time::sleep(CONFIRM_TIME) => return Err(io::Error::other("not_confirmed")),
            // The receiver says nothing while it waits for files, so it gave up.
            _ = io.fill_buf() => return Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    let mut sent = 0u64;
    let mut buf = vec![0u8; CHUNK];
    let mut last_emit = Instant::now();
    state.update_transfer_progress(tid, 0, Some(total), None);
    for f in list {
        let mut file = tokio::fs::File::open(&f.path).await?;
        // Exactly the promised size, even if the file grows or shrinks meanwhile: a single
        // byte more or less would shift every file after it.
        let mut left = f.size;
        while left > 0 {
            let want = left.min(CHUNK as u64) as usize;
            let n = file.read(&mut buf[..want]).await?;
            if n == 0 {
                return Err(io::Error::other("file_changed"));
            }
            timeout(STALL_TIME, io.get_mut().write_all(&buf[..n])).await.map_err(|_| stalled())??;
            left -= n as u64;
            sent += n as u64;
            if last_emit.elapsed() >= Duration::from_millis(100) {
                last_emit = Instant::now();
                state.update_transfer_progress(tid, sent, Some(total), Some(&f.name));
            }
        }
    }
    timeout(STALL_TIME, io.get_mut().flush()).await.map_err(|_| stalled())??;
    // Only the receiver knows that everything was saved.
    match read_msg(&mut io, STALL_TIME * 2).await? {
        Msg::Done => Ok(Outcome::Delivered),
        _ => Err(bad("unexpected answer")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_links_are_accepted() {
        assert!(is_web_link("https://example.com/a?b=c&d"));
        for u in ["file:///etc/passwd", "javascript:alert(1)", "calc.exe", "https://a b", "ms-settings:"] {
            assert!(!is_web_link(u), "{u}");
        }
    }

    #[test]
    fn a_folder_is_named_after_itself() {
        let f = |n: &str| FileInfo { name: n.into(), size: 1 };
        assert_eq!(summary_of(&[f("Trip/a"), f("Trip/b/c")], &[], "en"), "Trip");
        assert_eq!(summary_of(&[f("Trip/a"), f("x.zip")], &[], "he"), "2 קבצים");
    }

    #[tokio::test]
    async fn an_endless_message_is_cut_off() {
        let endless = tokio::io::repeat(b'x');
        let mut r = BufReader::new(endless);
        assert!(read_msg(&mut r, Duration::from_secs(20)).await.is_err());
    }
}
