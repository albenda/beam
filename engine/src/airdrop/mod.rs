//! Transfers with the AirDrop that Apple's devices already have.
//!
//! Two ways lead there. Apple's devices normally use a wireless link of their own (AWDL),
//! which only some Wi-Fi cards on Linux can join (`radio`). A Mac can also be told to look on
//! the ordinary network, and that works with any computer (`home`).

#[cfg(target_os = "linux")]
mod bluez;
mod home;
#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(target_os = "linux")]
mod radio;

use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::io;
use std::net::{IpAddr, Ipv6Addr, SocketAddrV6};
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use owly_airdrop::driver::mdns::Mdns;
use owly_airdrop::driver::receiver::{Options, Receiver, ReceiverEvent};
use owly_airdrop::driver::sender::{Event as SendEvent, Payload, Sender};
use owly_airdrop::driver::tls::Identity;
use owly_airdrop::proto::mdns::{
    self, BrowseEvent, RECEIVER_FLAGS, SUPPORTS_DVZIP, SUPPORTS_URL, Service,
};
use owly_airdrop::proto::messages::Offer;
use owly_airdrop::proto::receiver::Config as RxConfig;
use owly_airdrop::proto::sender::{self as tx_proto, Outcome};

use crate::state::{
    AutoAcceptMode, DiscoverMode, FileOfferItem, HistoryEntry, IncomingPromptView, PeerEndpoint,
    PendingIncoming, SharedState, TransferView, classify_device, config_dir, human_model, now_ms,
    random_hex, summarize_files,
};
use crate::{files, thumb};

const AIRDROP_PORT: u16 = 8770;
const RECEIVE_PORT: u16 = 8771;
const ANNOUNCE_FLAGS: u32 = 0x089 | SUPPORTS_URL;

/// A network interface, with the address that AirDrop uses on it.
#[derive(Clone, PartialEq)]
struct Interface {
    name: String,
    index: u32,
    addr: Ipv6Addr,
}

impl Interface {
    fn all() -> Vec<Self> {
        // Needs the crate's `link-local` feature, or it leaves these addresses out.
        let list = if_addrs::get_if_addrs().unwrap_or_default();
        let own = |i: if_addrs::Interface| match i.addr.ip() {
            IpAddr::V6(addr) if addr.segments()[0] & 0xffc0 == 0xfe80 => {
                Some(Interface { index: i.index?, name: i.name, addr })
            }
            _ => None,
        };
        list.into_iter().filter_map(own).collect()
    }

    #[cfg(target_os = "linux")]
    fn lookup(name: &str) -> io::Result<Self> {
        Self::all()
            .into_iter()
            .find(|i| i.name == name)
            .ok_or_else(|| io::Error::other(format!("{name} has no IPv6 link-local address")))
    }
}

/// One id for all the ways to this computer, so that a Mac shows it once.
fn service_id(state: &SharedState) -> String {
    state.lock().my_id[..12].to_string()
}

#[derive(Clone)]
pub struct AirDropHandle {
    state: SharedState,
    #[cfg(target_os = "linux")]
    radio_index: Arc<AtomicU32>,
}

impl AirDropHandle {
    pub fn mock(state: SharedState) -> Self {
        Self {
            state,
            #[cfg(target_os = "linux")]
            radio_index: Arc::default(),
        }
    }

    pub fn start(state: SharedState, shutdown: tokio::sync::watch::Receiver<bool>) -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let handle = Self::mock(state.clone());
        // A Mac has AirDrop of its own; a second one would only show up twice.
        if !cfg!(target_os = "macos") || std::env::var_os("BEAM_AIRDROP_ON_MAC").is_some() {
            tokio::spawn(home::run(state.clone(), shutdown.clone()));
        }
        #[cfg(target_os = "linux")]
        {
            let radio = radio::Radio { state, index: handle.radio_index.clone() };
            tokio::spawn(async move { radio.keep_on(shutdown).await });
        }
        #[cfg(target_os = "macos")]
        {
            state.lock().airdrop = Some(mac::shows_network());
        }
        handle
    }

    /// Linux: the radio on or off. Mac: whether its own AirDrop also shows computers on the
    /// network, which is how it finds Beam on Linux and Windows.
    pub async fn switch(&self, on: bool) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        mac::show_network(on).await.map_err(|e| e.to_string())?;
        self.state.switch_airdrop(on);
        Ok(())
    }

    pub async fn send_to_peer(
        &self,
        peer: PeerEndpoint,
        paths: Vec<PathBuf>,
        urls: Vec<String>,
    ) -> Result<String, String> {
        let addr = peer.airdrop_addr.ok_or("peer_gone")?;
        let my_name = { self.state.lock().device_name.clone() };
        let payload = if !urls.is_empty() {
            Payload::Urls(urls.clone())
        } else if !paths.is_empty() {
            let abs: Vec<PathBuf> = paths
                .iter()
                .map(std::path::absolute)
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?;
            Payload::Files(abs)
        } else {
            return Err("nothing_to_send".into());
        };

        let file_items: Vec<FileOfferItem> = paths
            .iter()
            .map(|p| {
                let meta = std::fs::metadata(p).ok();
                let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "file".into());
                FileOfferItem {
                    file_type: tx_proto::uti(&name, is_dir).into(),
                    name,
                    size: meta.map(|m| m.len()),
                    is_dir,
                }
            })
            .collect();
        let total_bytes: u64 = file_items.iter().filter_map(|f| f.size).sum();
        let lang = self.state.lock().language.clone();
        let summary = summarize_files(&file_items, &urls, &lang);

        // Generate preview thumbnail for outbound FileIcon & UI card
        let icon_bytes = if let Some(first) = paths.first() {
            thumb::make_jpeg_thumbnail(first).await
        } else {
            None
        };
        let thumb_uri = icon_bytes
            .as_deref()
            .and_then(thumb::bytes_to_data_uri);

        let transfer_id = format!("tx-{}", random_hex(6));
        {
            let mut s = self.state.lock();
            s.transfers.retain(|t| t.peer_id.as_deref() != Some(&peer.id) || t.status == "transferring");
            s.transfers.insert(
                0,
                TransferView {
                    id: transfer_id.clone(),
                    peer_id: Some(peer.id.clone()),
                    direction: "send".into(),
                    peer_name: peer.name.clone(),
                    peer_model: peer.model.clone(),
                    device_kind: peer.device_kind.clone(),
                    transport: "airdrop".into(),
                    status: "asking".into(),
                    bytes_done: 0,
                    bytes_total: total_bytes,
                    speed_bps: 0,
                    current_file: summary.clone(),
                    summary: summary.clone(),
                    thumbnail: thumb_uri.clone(),
                    saved_paths: paths.iter().map(|p| p.display().to_string()).collect(),
                    urls: urls.clone(),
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
        self.state.broadcast_state();
        let id = transfer_id.clone();

        let state = self.state.clone();
        #[cfg(target_os = "linux")]
        let radio_index = self.radio_index.clone();
        tokio::spawn(async move {
            // An iPhone sleeps through everything but a call by Bluetooth.
            #[cfg(target_os = "linux")]
            let _awake = if addr.scope_id() == radio_index.load(Ordering::Relaxed) {
                bluez::wake_apple_peers().await
            } else {
                None
            };
            let mut tx_cfg = tx_proto::Config::new(my_name, service_id(&state));
            tx_cfg.file_icon = icon_bytes;
            let sender = match Sender::new(tx_cfg) {
                Ok(s) => s,
                Err(e) => {
                    mark_send_end(&state, &transfer_id, "failed", Some(e.to_string()));
                    return;
                }
            };

            let flags = if peer.airdrop_flags != 0 {
                peer.airdrop_flags
            } else {
                RECEIVER_FLAGS | SUPPORTS_DVZIP
            };

            // Quick /Discover warm-up in case receiver just woke via BLE
            let _ = tokio::time::timeout(Duration::from_secs(6), async {
                loop {
                    if let Ok(Some(_)) = sender.discover(addr).await {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(350)).await;
                }
            })
            .await;

            let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
            let st_prog = state.clone();
            let tid_prog = transfer_id.clone();
            let prog_handle = tokio::spawn(async move {
                let mut last_emit = Instant::now();
                while let Some(ev) = ev_rx.recv().await {
                    match ev {
                        SendEvent::Accepted => {
                            st_prog.update_transfer_progress(&tid_prog, 0, None, None);
                        }
                        SendEvent::Progress(p) => {
                            if last_emit.elapsed() >= Duration::from_millis(75) || p.sent == p.total {
                                last_emit = Instant::now();
                                st_prog.update_transfer_progress(
                                    &tid_prog,
                                    p.sent,
                                    Some(p.total),
                                    None,
                                );
                            }
                        }
                    }
                }
            });

            let result = sender.send(addr, &payload, flags, Some(ev_tx)).await;
            let _ = prog_handle.await;

            match result {
                Ok(Outcome::Delivered) => {
                    mark_send_end(&state, &transfer_id, "completed", None);
                    state.record_history(HistoryEntry {
                        id: transfer_id,
                        direction: "send".into(),
                        peer_name: peer.name,
                        peer_model: peer.model,
                        device_kind: peer.device_kind,
                        transport: "airdrop".into(),
                        summary,
                        total_bytes,
                        thumbnail: thumb_uri,
                        paths: paths.iter().map(|p| p.display().to_string()).collect(),
                        urls,
                        text: None,
                        agent: false,
                        timestamp_ms: now_ms(),
                    });
                }
                Ok(Outcome::Declined) => {
                    mark_send_end(&state, &transfer_id, "declined", None);
                }
                Ok(Outcome::Failed(reason)) => {
                    mark_send_end(&state, &transfer_id, "failed", Some(reason));
                }
                Err(err) => {
                    mark_send_end(&state, &transfer_id, "failed", Some(err.to_string()));
                }
            }
        });

        Ok(id)
    }
}

fn mark_send_end(state: &SharedState, id: &str, status: &str, err: Option<String>) {
    {
        let mut s = state.lock();
        if let Some(t) = s.transfers.iter_mut().find(|t| t.id == id) {
            t.status = status.into();
            if status == "completed" && t.bytes_total > 0 {
                t.bytes_done = t.bytes_total;
            }
            t.error = err;
            t.updated_ms = now_ms();
        }
    }
    state.broadcast_state();
}

/// Shows this computer in the AirDrop window of Apple devices on one network interface, and
/// takes what they send.
async fn run_receiver_manager(
    state: SharedState,
    iface: Interface,
    burst: Option<mdns::Burst>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    // Apple's devices accept any certificate, so this one proves nothing and holds no trust.
    let identity = match Identity::load_or_generate(&config_dir().join("airdrop")) {
        Ok(id) => id,
        Err(e) => {
            tracing::error!("Failed to load TLS identity: {e}");
            return;
        }
    };

    let mut reload = state.reload.subscribe();
    loop {
        if *stop.borrow() {
            return;
        }
        reload.mark_unchanged();
        let (mode, my_name, download_dir) = {
            let s = state.lock();
            (s.mode, s.device_name.clone(), s.save_dir())
        };

        if mode == DiscoverMode::Off {
            tokio::select! {
                _ = reload.changed() => continue,
                _ = stop.changed() => return,
            }
        }

        let mut rx_cfg = RxConfig::new(my_name.clone());
        // Tell iOS/macOS AirDrop CoreTypes to render a real Desktop Computer hardware icon for Beam
        rx_cfg.model_name = "iMac21,1".into();
        let addr = SocketAddrV6::new(iface.addr, RECEIVE_PORT, 0, iface.index);
        let bound = Receiver::bind(addr, &identity, Options::new(rx_cfg, download_dir)).await;
        let (receiver, mut events) = match bound {
            Ok(pair) => pair,
            Err(e) => {
                tracing::warn!("Port {RECEIVE_PORT} busy ({e}), retrying in 2s...");
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(2)) => continue,
                    _ = stop.changed() => return,
                }
            }
        };
        let server_task = tokio::spawn(receiver.run());

        let service_id = service_id(&state);
        let mdns_reg = Mdns::new(iface.index)
            .with_burst(burst)
            .register(Service {
                instance: service_id.clone(),
                host: format!("beam-{service_id}"),
                port: RECEIVE_PORT,
                addr: iface.addr,
                flags: ANNOUNCE_FLAGS,
            })
            .await
            .inspect_err(|e| tracing::warn!("Apple devices on {} can't find this computer: {e}", iface.name))
            .ok();
        tracing::info!("AirDrop is open on {} ({addr})", iface.name);

        let mut transfer_map: HashMap<u64, String> = HashMap::new();

        loop {
            tokio::select! {
                _ = stop.changed() => {
                    drop(mdns_reg);
                    server_task.abort();
                    return;
                }
                _ = reload.changed() => {
                    drop(mdns_reg);
                    server_task.abort();
                    // Give socket a brief moment to release
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    break;
                }
                ev = events.recv() => {
                    let Some(ev) = ev else { break; };
                    handle_receiver_event(&state, &iface, ev, &mut transfer_map).await;
                }
            }
        }
    }
}

async fn handle_receiver_event(
    state: &SharedState,
    iface: &Interface,
    event: ReceiverEvent,
    transfer_map: &mut HashMap<u64, String>,
) {
    match event {
        ReceiverEvent::Discovered { peer, request } => {
            if let Some(name) = request.sender_computer_name.filter(|n| !n.trim().is_empty()) {
                let model_raw = request.sender_model_name.unwrap_or_default();
                upsert_airdrop_peer(
                    state,
                    SocketAddrV6::new(*peer.ip(), AIRDROP_PORT, 0, iface.index),
                    None,
                    name,
                    model_raw,
                    RECEIVER_FLAGS | SUPPORTS_DVZIP,
                );
            }
        }
        ReceiverEvent::Request(req) => {
            let sender_name = if req.ask.sender_computer_name.trim().is_empty() {
                "Apple device".to_string()
            } else {
                req.ask.sender_computer_name.clone()
            };
            let raw_model = req.ask.sender_model_name.clone();
            let device_kind = classify_device(&sender_name, &raw_model).to_string();
            let model_label = human_model(&sender_name, &raw_model);
            let sender_key = if !req.ask.sender_id.is_empty() {
                format!("airdrop-id:{}", req.ask.sender_id)
            } else {
                format!("name:{}", sender_name.to_lowercase())
            };

            // Also keep sender visible on the radar!
            upsert_airdrop_peer(
                state,
                SocketAddrV6::new(*req.peer.ip(), AIRDROP_PORT, 0, iface.index),
                None,
                sender_name.clone(),
                raw_model.clone(),
                RECEIVER_FLAGS | SUPPORTS_DVZIP,
            );

            let (mode, auto_accept, trusted) = {
                let s = state.lock();
                // AirDrop gives us a name and nothing that proves it, so nobody is trusted here.
                (s.mode, s.auto_accept, false)
            };

            if mode == DiscoverMode::Off || (mode == DiscoverMode::Contacts && !trusted) {
                req.decline();
                return;
            }

            let (files, urls): (Vec<FileOfferItem>, Vec<String>) = match &req.ask.offer {
                Offer::Files(list) => (
                    list.iter()
                        .map(|f| FileOfferItem {
                            name: files::shown_name(&f.name),
                            file_type: f.file_type.clone(),
                            size: f.size,
                            is_dir: f.is_directory,
                        })
                        .collect(),
                    Vec::new(),
                ),
                Offer::Urls(u) => (Vec::new(), u.clone()),
            };

            let total_bytes: u64 = files.iter().filter_map(|f| f.size).sum();
            let lang = state.lock().language.clone();
            let summary = summarize_files(&files, &urls, &lang);
            let thumbnail = req
                .ask
                .file_icon
                .as_deref()
                .and_then(thumb::bytes_to_data_uri);

            let tid = format!("rx-{}-{}", req.id, random_hex(3));
            transfer_map.insert(req.id, tid.clone());

            let should_auto = auto_accept == AutoAcceptMode::Always;

            {
                let mut s = state.lock();
                s.transfers.insert(
                    0,
                    TransferView {
                        id: tid.clone(),
                        peer_id: Some(format!("ip:{}", req.peer.ip())),
                        direction: "receive".into(),
                        peer_name: sender_name.clone(),
                        peer_model: model_label.clone(),
                        device_kind: device_kind.clone(),
                        transport: "airdrop".into(),
                        status: if should_auto {
                            "transferring".into()
                        } else {
                            "asking".into()
                        },
                        bytes_done: 0,
                        bytes_total: total_bytes,
                        speed_bps: 0,
                        current_file: summary.clone(),
                        summary: summary.clone(),
                        thumbnail: thumbnail.clone(),
                        saved_paths: Vec::new(),
                        urls: urls.clone(),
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

            if should_auto {
                req.accept();
                state.broadcast_event(
                    "incoming_auto_accepted",
                    serde_json::json!({
                        "id": tid,
                        "sender_name": sender_name,
                        "summary": summary,
                    }),
                );
                return;
            }

            let prompt_view = IncomingPromptView {
                id: tid.clone(),
                sender_name: sender_name.clone(),
                sender_model: model_label,
                sender_key,
                device_kind,
                transport: "airdrop".into(),
                thumbnail,
                summary,
                files,
                urls,
                is_text: false,
                total_bytes,
                created_ms: now_ms(),
                timeout_secs: 45,
                trusted,
                can_trust: false,
                code: None,
            };

            let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
            {
                let mut s = state.lock();
                s.incoming.insert(
                    tid.clone(),
                    PendingIncoming {
                        view: prompt_view.clone(),
                        reply: Some(tx),
                    },
                );
            }
            state.broadcast_event(
                "incoming_prompt",
                serde_json::to_value(&prompt_view).unwrap_or(serde_json::Value::Null),
            );

            let st_wait = state.clone();
            let tid_wait = tid.clone();
            tokio::spawn(async move {
                match rx.await {
                    Ok(true) => {
                        st_wait.update_transfer_progress(&tid_wait, 0, None, None);
                        req.accept();
                    }
                    _ => {
                        {
                            let mut s = st_wait.lock();
                            s.incoming.remove(&tid_wait);
                            if let Some(t) = s.transfers.iter_mut().find(|t| t.id == tid_wait) {
                                t.status = "declined".into();
                                t.updated_ms = now_ms();
                            }
                        }
                        st_wait.broadcast_state();
                        req.decline();
                    }
                }
            });
        }
        ReceiverEvent::Withdrawn { id } => {
            if let Some(tid) = transfer_map.remove(&id) {
                {
                    let mut s = state.lock();
                    s.incoming.remove(&tid);
                    if let Some(t) = s.transfers.iter_mut().find(|t| t.id == tid) {
                        t.status = "failed".into();
                        t.error = Some("withdrawn".into());
                        t.updated_ms = now_ms();
                    }
                }
                state.broadcast_event("incoming_withdrawn", serde_json::json!({ "id": tid }));
            }
        }
        ReceiverEvent::Progress {
            id,
            received_bytes,
            total_bytes,
            current_file,
        } => {
            if let Some(tid) = transfer_map.get(&id) {
                state.update_transfer_progress(tid, received_bytes, total_bytes, Some(&current_file));
            }
        }
        ReceiverEvent::Urls { id, urls } => {
            if let Some(tid) = transfer_map.remove(&id) {
                finish_received(state, &tid, Vec::new(), urls).await;
            }
        }
        ReceiverEvent::Received { id, paths } => {
            if let Some(tid) = transfer_map.remove(&id) {
                finish_received(state, &tid, paths, Vec::new()).await;
            }
        }
        ReceiverEvent::Failed { id, reason } => {
            if let Some(tid) = transfer_map.remove(&id) {
                {
                    let mut s = state.lock();
                    s.incoming.remove(&tid);
                    if let Some(t) = s.transfers.iter_mut().find(|t| t.id == tid) {
                        t.status = "failed".into();
                        t.error = Some(reason);
                        t.updated_ms = now_ms();
                    }
                }
                state.broadcast_state();
            }
        }
    }
}

async fn finish_received(
    state: &SharedState,
    tid: &str,
    paths: Vec<PathBuf>,
    urls: Vec<String>,
) {
    // Before anything reads or opens them.
    let received = paths.clone();
    let _ = tokio::task::spawn_blocking(move || received.iter().for_each(|p| files::mark_all_from_network(p))).await;
    let generated_thumb = if let Some(first) = paths.first() {
        thumb::make_data_uri(first).await
    } else {
        None
    };

    let path_strings: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    let disk_bytes: u64 = paths
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
        .sum();

    let hist_opt = {
        let mut s = state.lock();
        s.incoming.remove(tid);
        let lang = s.language.clone();
        if let Some(t) = s.transfers.iter_mut().find(|t| t.id == tid) {
            t.status = "completed".into();
            if disk_bytes > 0 {
                t.bytes_total = disk_bytes;
                t.bytes_done = disk_bytes;
            } else if t.bytes_total > 0 {
                t.bytes_done = t.bytes_total;
            }
            if generated_thumb.is_some() {
                t.thumbnail = generated_thumb.clone();
            }
            if !path_strings.is_empty() {
                t.saved_paths = path_strings.clone();
            }
            if !urls.is_empty() {
                t.urls = urls.clone();
                t.summary = summarize_files(&[], &urls, &lang);
            }
            t.updated_ms = now_ms();

            Some(HistoryEntry {
                id: tid.to_string(),
                direction: "receive".into(),
                peer_name: t.peer_name.clone(),
                peer_model: t.peer_model.clone(),
                device_kind: t.device_kind.clone(),
                transport: t.transport.clone(),
                summary: t.summary.clone(),
                total_bytes: t.bytes_total,
                thumbnail: t.thumbnail.clone(),
                paths: t.saved_paths.clone(),
                urls: t.urls.clone(),
                text: None,
                agent: false,
                timestamp_ms: now_ms(),
            })
        } else {
            None
        }
    };

    if let Some(entry) = hist_opt {
        state.record_history(entry);
    } else {
        state.broadcast_state();
    }
}

fn upsert_airdrop_peer(
    state: &SharedState,
    addr: SocketAddrV6,
    mac: Option<String>,
    name: String,
    raw_model: String,
    flags: u32,
) {
    let my_name = { state.lock().device_name.clone() };
    if name.eq_ignore_ascii_case(&my_name) || addr.scope_id() == 0 {
        return;
    }
    let key = format!("ip:{}", addr.ip());
    let device_kind = classify_device(&name, &raw_model).to_string();
    let model = human_model(&name, &raw_model);
    let changed = {
        let mut s = state.lock();
        let is_new = !s.peers.contains_key(&key);
        s.peers.insert(
            key.clone(),
            PeerEndpoint {
                id: key,
                name,
                model,
                device_kind,
                transport: "airdrop".into(),
                trusted: false,
                compared: false,
                last_seen_ms: now_ms(),
                last_seen: Instant::now(),
                airdrop_addr: Some(addr),
                airdrop_mac: mac,
                airdrop_flags: flags,
                lan_addr: None,
                direct_addr: None,
                heard_from: None,
            },
        );
        is_new
    };
    if changed {
        state.broadcast_state();
    }
}


/// Watches one interface for Apple devices that are open to AirDrop. With `again`, asks each
/// one time after time whether it still is.
async fn browse(
    state: SharedState,
    iface: Interface,
    again: Option<Duration>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let my_name = state.lock().device_name.clone();
    let Ok(sender) = Sender::new(tx_proto::Config::new(my_name, service_id(&state))) else {
        return;
    };
    let sender = Arc::new(sender);
    let ask = |addr: SocketAddrV6, flags: u32| {
        let (sender, state) = (sender.clone(), state.clone());
        tokio::spawn(async move {
            let answer = tokio::time::timeout(Duration::from_secs(3), sender.discover(addr)).await;
            if let Ok(Ok(Some(rx))) = answer {
                let model = rx.model_name.unwrap_or_default();
                upsert_airdrop_peer(&state, addr, None, rx.computer_name, model, flags);
            }
        });
    };
    let mut known: HashMap<SocketAddrV6, u32> = HashMap::new();
    let mut tick = tokio::time::interval(again.unwrap_or(Duration::from_secs(3600)));
    loop {
        let browser = Mdns::new(iface.index).browse().await;
        if let Err(e) = &browser {
            tracing::warn!("cannot look for Apple devices on {}: {e}", iface.name);
        }
        let Ok(mut browser) = browser else {
            tokio::select! {
                _ = stop.changed() => return,
                _ = tokio::time::sleep(Duration::from_secs(3)) => continue,
            }
        };
        loop {
            tokio::select! {
                _ = stop.changed() => return,
                _ = tick.tick(), if again.is_some() => {
                    for (addr, flags) in &known {
                        ask(*addr, *flags);
                    }
                }
                event = browser.events.recv() => match event {
                    Some(BrowseEvent::Found(found)) if found.addr != iface.addr => {
                        let addr = SocketAddrV6::new(found.addr, found.port, 0, iface.index);
                        if known.len() < 64 {
                            known.insert(addr, found.flags);
                        }
                        ask(addr, found.flags);
                    }
                    Some(_) => {}
                    None => break,
                }
            }
        }
    }
}
