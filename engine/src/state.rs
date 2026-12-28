//! Central reactive state, config persistence, and SSE event broadcasting for Beam.

use std::collections::HashMap;
use std::net::{SocketAddr, SocketAddrV6};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, broadcast, oneshot, watch};

use crate::identity::{self, Identity};
use crate::net;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DiscoverMode {
    Off,
    Contacts,
    #[default]
    Everyone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AutoAcceptMode {
    Ask,
    #[default]
    Trusted,
    Always,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavedConfig {
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub contacts: HashMap<String, String>,
    /// Devices whose digits were compared while sending to them, with their names then.
    /// They may receive from us; unlike `contacts` they may not send without asking.
    #[serde(default)]
    pub confirmed: HashMap<String, String>,
    #[serde(default)]
    pub mode: Option<DiscoverMode>,
    #[serde(default)]
    pub auto_accept: Option<AutoAcceptMode>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub airdrop: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileOfferItem {
    pub name: String,
    pub file_type: String,
    pub size: Option<u64>,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct IncomingPromptView {
    pub id: String,
    pub sender_name: String,
    pub sender_model: String,
    pub sender_key: String,
    pub device_kind: String,
    pub transport: String,
    pub thumbnail: Option<String>,
    pub summary: String,
    pub files: Vec<FileOfferItem>,
    pub urls: Vec<String>,
    pub total_bytes: u64,
    pub created_ms: u64,
    pub timeout_secs: u64,
    pub trusted: bool,
    /// Whether trusting this sender means anything. An AirDrop sender proves only a name.
    pub can_trust: bool,
    /// Six digits to compare with the other screen, for a computer that isn't trusted yet.
    pub code: Option<String>,
}

pub struct PendingIncoming {
    pub view: IncomingPromptView,
    pub reply: Option<oneshot::Sender<bool>>,
}

#[derive(Debug, Clone, Serialize)]
#[allow(dead_code)]
pub struct PeerEndpoint {
    pub id: String,
    pub name: String,
    pub model: String,
    pub device_kind: String,
    pub transport: String, // "airdrop" | "lan"
    pub trusted: bool,
    pub last_seen_ms: u64,
    #[serde(skip)]
    pub last_seen: Instant,
    #[serde(skip)]
    pub airdrop_addr: Option<SocketAddrV6>,
    #[serde(skip)]
    pub airdrop_mac: Option<String>,
    #[serde(skip)]
    pub airdrop_flags: u32,
    #[serde(skip)]
    pub lan_addr: Option<SocketAddr>,
    /// Where to announce ourselves to a device that can't hear broadcasts, like an iPhone.
    #[serde(skip)]
    pub direct_addr: Option<SocketAddr>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TransferView {
    pub id: String,
    pub peer_id: Option<String>,
    pub direction: String, // "receive" | "send"
    pub peer_name: String,
    pub peer_model: String,
    pub device_kind: String,
    pub transport: String,
    pub status: String, // "asking" | "transferring" | "completed" | "declined" | "failed"
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub speed_bps: u64,
    pub current_file: String,
    pub summary: String,
    pub thumbnail: Option<String>,
    pub saved_paths: Vec<String>,
    pub urls: Vec<String>,
    pub error: Option<String>,
    pub code: Option<String>,
    /// Sending: nothing leaves before the person says that both screens show `code`.
    pub needs_confirm: bool,
    pub started_ms: u64,
    pub updated_ms: u64,
    #[serde(skip)]
    pub started_at: Instant,
    #[serde(skip)]
    pub last_sample_at: Instant,
    #[serde(skip)]
    pub last_sample_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub direction: String,
    pub peer_name: String,
    pub peer_model: String,
    pub device_kind: String,
    pub transport: String,
    pub summary: String,
    pub total_bytes: u64,
    pub thumbnail: Option<String>,
    pub paths: Vec<String>,
    pub urls: Vec<String>,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StagedFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    #[serde(skip)]
    pub path: PathBuf,
}

/// The radio that talks to Apple's AirDrop without a network, which exists on Linux only.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RadioStatus {
    /// `none` (not on this system), `off`, `starting`, `ready`, `unsupported` (this Wi-Fi
    /// card can't), `not_installed`, `no_wifi`, `wrong_channel` or `trouble`.
    pub state: &'static str,
    /// What the radio itself says about it, in English.
    pub detail: String,
    /// While the radio is on, this card can't also be connected to Wi-Fi.
    pub takes_wifi: bool,
    pub wifi_channel: String,
    pub scanning_ble: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StateSnapshot {
    pub me: MeView,
    pub radio: RadioStatus,
    pub peers: Vec<PeerEndpoint>,
    pub incoming: Vec<IncomingPromptView>,
    pub transfers: Vec<TransferView>,
    pub history: Vec<HistoryEntry>,
    pub staged: Vec<StagedFile>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MeView {
    pub version: &'static str,
    pub id: String,
    pub name: String,
    pub mode: DiscoverMode,
    pub auto_accept: AutoAcceptMode,
    pub theme: String,
    pub language: String,
    pub platform: String,
    pub kind: String,
    pub download_dir: String,
    pub lan_ip: String,
    pub turbo_url: String,
    pub turbo_port: u16,
    /// Where other computers and phones reach us, or 0 while we aren't listening.
    pub lan_port: u16,
    /// Linux: the AirDrop radio is switched on. Mac: its own AirDrop shows computers with
    /// Beam. `None` where there is nothing to switch.
    pub airdrop: Option<bool>,
}

pub struct InnerState {
    /// What the person chose for `MeView::airdrop`, or on a Mac what the system has.
    pub airdrop: Option<bool>,
    pub my_id: String,
    pub device_name: String,
    pub mode: DiscoverMode,
    pub auto_accept: AutoAcceptMode,
    pub theme: String,
    pub language: String,
    pub contacts: HashMap<String, String>,
    pub confirmed: HashMap<String, String>,
    pub download_dir: PathBuf,
    pub lan_ip: String,
    pub turbo_port: u16,
    pub lan_port: u16,
    pub turbo_token: String,
    /// The secret that the app window shows to use the local API.
    pub ui_token: String,
    /// When a phone last used the QR link.
    pub turbo_used: Instant,
    pub cancels: HashMap<String, Arc<Notify>>,
    pub confirms: HashMap<String, Arc<Notify>>,
    pub radio: RadioStatus,
    pub peers: HashMap<String, PeerEndpoint>,
    /// Devices that Bonjour found, by id, and where to announce ourselves to each.
    pub found: HashMap<String, Vec<SocketAddr>>,
    pub incoming: HashMap<String, PendingIncoming>,
    pub transfers: Vec<TransferView>,
    pub history: Vec<HistoryEntry>,
    pub staged: Vec<StagedFile>,
}

impl InnerState {
    fn airdrop_switch(&self) -> Option<bool> {
        match self.radio.state {
            "none" | "unsupported" | "not_installed" if !cfg!(target_os = "macos") => None,
            // Cutting the Wi-Fi is for the person to choose.
            _ if cfg!(target_os = "linux") => Some(self.airdrop_wanted()),
            _ => self.airdrop,
        }
    }

    pub fn airdrop_wanted(&self) -> bool {
        self.airdrop.unwrap_or(!self.radio.takes_wifi)
    }
}

impl InnerState {
    /// Which picture to show for a computer: what it said it is, or a guess from its name.
    pub fn kind_of(&self, peer_id: &str, name: &str) -> String {
        match self.peers.get(peer_id) {
            Some(p) => p.device_kind.clone(),
            None => classify_device(name, "").into(),
        }
    }
}

#[derive(Clone)]
pub struct SharedState {
    inner: Arc<Mutex<InnerState>>,
    pub identity: Arc<Identity>,
    pub events_tx: broadcast::Sender<String>,
    /// Changes when the name or the visibility does.
    pub reload: Arc<watch::Sender<u64>>,
    pub scan_trigger: Arc<Notify>,
    pub quit: Arc<Notify>,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn classify_device(name: &str, model: &str) -> &'static str {
    let hay = format!("{} {}", name.to_ascii_lowercase(), model.to_ascii_lowercase());
    if hay.contains("iphone") {
        "iphone"
    } else if hay.contains("ipad") {
        "ipad"
    } else if hay.contains("macbook") || hay.contains("laptop") {
        "macbook"
    } else if hay.contains("imac") || hay.contains("mac") {
        "mac"
    } else {
        "desktop"
    }
}

/// What only the app around the engine knows. On a computer everything has a usual place;
/// an iPhone app is told its folders, and its kind, by the system.
pub struct Setup {
    pub config_dir: PathBuf,
    pub download_dir: PathBuf,
    pub kind: &'static str,
}

static SETUP: OnceLock<Setup> = OnceLock::new();

/// Call once, before [`SharedState::load`]. A second call changes nothing.
pub fn set_up(setup: Setup) {
    let _ = SETUP.set(setup);
}

/// What this device is: "mac", "macbook" (a Mac with a battery), "desktop", "iphone" or "ipad".
pub fn own_kind() -> &'static str {
    if let Some(s) = SETUP.get() {
        return s.kind;
    }
    // Lets ios/test.sh and the pictures in docs/ show more than one sort of computer.
    #[cfg(debug_assertions)]
    if let Ok(kind) = std::env::var("BEAM_KIND") {
        return match kind.as_str() {
            "macbook" => "macbook",
            "mac" => "mac",
            _ => "desktop",
        };
    }
    #[cfg(target_os = "macos")]
    {
        static KIND: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
        KIND.get_or_init(|| {
            let battery = std::process::Command::new("pmset").args(["-g", "batt"]).output();
            match battery {
                Ok(o) if String::from_utf8_lossy(&o.stdout).contains("InternalBattery") => "macbook",
                _ => "mac",
            }
        })
    }
    #[cfg(not(target_os = "macos"))]
    "desktop"
}

#[allow(dead_code)]
pub fn human_model(name: &str, raw_model: &str) -> String {
    let m = raw_model.trim();
    if !m.is_empty() && m != "Linux" {
        if m.starts_with("iPhone") {
            return "iPhone · AirDrop".into();
        }
        if m.starts_with("iPad") {
            return "iPad · AirDrop".into();
        }
        if m.starts_with("MacBookPro") {
            return "MacBook Pro · AirDrop".into();
        }
        if m.starts_with("MacBookAir") {
            return "MacBook Air · AirDrop".into();
        }
        if m.starts_with("Mac") {
            return "Mac · AirDrop".into();
        }
        return m.to_string();
    }
    match classify_device(name, raw_model) {
        "iphone" => "iPhone · AirDrop".into(),
        "ipad" => "iPad · AirDrop".into(),
        "macbook" => "MacBook · AirDrop".into(),
        "mac" => "Mac · AirDrop".into(),
        _ => "AirDrop".into(),
    }
}

pub fn summarize_files(files: &[FileOfferItem], urls: &[String], lang: &str) -> String {
    let he = lang == "he";
    if !urls.is_empty() {
        if urls.len() == 1 {
            return urls[0].clone();
        }
        return if he {
            format!("{} קישורים", urls.len())
        } else {
            format!("{} links", urls.len())
        };
    }
    if files.is_empty() {
        return if he { "קובץ".into() } else { "File".into() };
    }
    if files.len() == 1 {
        return files[0].name.clone();
    }
    let mut photos = 0usize;
    let mut videos = 0usize;
    for f in files {
        let lower = f.name.to_ascii_lowercase();
        let ft = f.file_type.to_ascii_lowercase();
        if ft.contains("movie")
            || ft.contains("mpeg-4")
            || ft.contains("video")
            || lower.ends_with(".mov")
            || lower.ends_with(".mp4")
        {
            videos += 1;
        } else if ft.contains("jpeg")
            || ft.contains("png")
            || ft.contains("heic")
            || ft.contains("image")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".png")
            || lower.ends_with(".heic")
        {
            photos += 1;
        }
    }
    if photos + videos == files.len() {
        if he {
            match (photos, videos) {
                (p, 0) => return format!("{p} תמונות"),
                (0, v) => return format!("{v} סרטונים"),
                (p, 1) => return format!("{p} תמונות וסרטון אחד"),
                (p, v) => return format!("{p} תמונות ו־{v} סרטונים"),
            }
        } else {
            let p_word = if photos == 1 { "1 photo" } else { &format!("{photos} photos") };
            let v_word = if videos == 1 { "1 video" } else { &format!("{videos} videos") };
            match (photos, videos) {
                (_, 0) => return p_word.to_string(),
                (0, _) => return v_word.to_string(),
                (_, _) => return format!("{p_word} & {v_word}"),
            }
        }
    }
    if he {
        format!("{} קבצים", files.len())
    } else {
        format!("{} files", files.len())
    }
}

pub fn config_dir() -> PathBuf {
    if let Some(s) = SETUP.get() {
        return s.config_dir.clone();
    }
    std::env::var_os("BEAM_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::config_dir().map(|d| d.join("Beam")))
        .unwrap_or_else(|| PathBuf::from(".beam"))
}

fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

/// Whether everything belongs in one folder, not in the system's usual places.
fn one_folder() -> bool {
    SETUP.get().is_some() || std::env::var_os("BEAM_CONFIG_DIR").is_some()
}

fn history_path() -> PathBuf {
    if one_folder() {
        return config_dir().join("history.json");
    }
    dirs::state_dir()
        .or_else(dirs::cache_dir)
        .map(|d| d.join("beam"))
        .unwrap_or_else(config_dir)
        .join("history.json")
}

/// Where files wait when the window hands them over as an upload rather than a path. Kept
/// out of the shared temporary folder, where other users of the computer could look.
pub fn spool_dir() -> PathBuf {
    if one_folder() {
        return config_dir().join("outbox");
    }
    dirs::cache_dir()
        .map(|d| d.join("beam"))
        .unwrap_or_else(config_dir)
        .join("outbox")
}

/// How the app windows find a running engine: its address and the secret to use it.
pub fn session_path() -> PathBuf {
    config_dir().join("session.json")
}

fn computer_name() -> String {
    let raw = std::env::var("COMPUTERNAME").ok().filter(|s| !s.is_empty()).or_else(|| {
        #[cfg(target_os = "macos")]
        let out = std::process::Command::new("scutil").args(["--get", "ComputerName"]).output();
        // Windows always has COMPUTERNAME, and would look for a program beside Beam first.
        #[cfg(windows)]
        let out: std::io::Result<std::process::Output> = Err(std::io::ErrorKind::NotFound.into());
        #[cfg(not(any(windows, target_os = "macos")))]
        let out = std::process::Command::new("hostname").output();
        out.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    });
    clean_label(&raw.unwrap_or_default()).unwrap_or_else(|| "Beam".into())
}

/// A name from the network, short and on one line. `None` if nothing is left of it.
pub fn clean_label(raw: &str) -> Option<String> {
    let s: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(64)
        .collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

pub fn random_hex(bytes_len: usize) -> String {
    let mut b = vec![0u8; bytes_len];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn read_history() -> Vec<HistoryEntry> {
    std::fs::read_to_string(history_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

impl SharedState {
    pub fn lock(&self) -> MutexGuard<'_, InnerState> {
        // One failed connection must not take the whole app down with it.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn load(turbo_port: u16) -> std::io::Result<Self> {
        let identity = Arc::new(Identity::load_or_generate(&config_dir())?);
        let cfg_file = config_path();
        let mut cfg: SavedConfig = std::fs::read_to_string(&cfg_file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Versions before 3 trusted devices by name, which anyone could copy. Drop those.
        cfg.contacts.retain(|key, _| {
            key.strip_prefix("lan:").is_some_and(identity::is_fingerprint)
        });
        let device_name = cfg
            .device_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .filter(|s| s != "Beam")
            .unwrap_or_else(computer_name);
        let mode = cfg.mode.unwrap_or(DiscoverMode::Everyone);
        let auto_accept = cfg.auto_accept.unwrap_or(AutoAcceptMode::Trusted);
        let theme = cfg.theme.unwrap_or_else(|| "system".into());
        // Default language is English ("en") for open-source users; local config overrides (e.g. "he")
        let language = cfg
            .language
            .filter(|l| matches!(l.as_str(), "en" | "he"))
            .unwrap_or_else(|| "en".into());

        let download_dir = SETUP
            .get()
            .map(|s| s.download_dir.clone())
            .or_else(|| std::env::var_os("BEAM_DOWNLOADS").map(PathBuf::from))
            .or_else(dirs::download_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let _ = std::fs::create_dir_all(&download_dir);

        let history = read_history();

        // Nothing is queued when the app starts, so whatever is still here is left over.
        let _ = std::fs::remove_dir_all(spool_dir());

        let lan_ip = net::lan_ip();
        let (events_tx, _) = broadcast::channel(128);

        let state = Self {
            inner: Arc::new(Mutex::new(InnerState {
                my_id: identity.fingerprint(),
                device_name,
                mode,
                auto_accept,
                theme,
                language,
                contacts: cfg.contacts,
                confirmed: cfg.confirmed,
                confirms: HashMap::new(),
                download_dir,
                lan_ip,
                turbo_port,
                lan_port: 0,
                turbo_token: random_hex(16),
                ui_token: random_hex(32),
                turbo_used: Instant::now(),
                cancels: HashMap::new(),
                radio: RadioStatus { state: "none", ..RadioStatus::default() },
                airdrop: cfg.airdrop,
                peers: HashMap::new(),
                found: HashMap::new(),
                incoming: HashMap::new(),
                transfers: Vec::new(),
                history,
                staged: Vec::new(),
            })),
            identity,
            events_tx,
            reload: Arc::new(watch::Sender::new(0)),
            scan_trigger: Arc::new(Notify::new()),
            quit: Arc::new(Notify::new()),
        };
        state.save_config();
        Ok(state)
    }

    pub fn seed_demo(&self, lang: &str) {
        let mut s = self.lock();
        s.language = lang.to_string();
        s.device_name = "Beam Studio".into();
        s.lan_ip = "192.168.1.42".into();
        s.turbo_token = "beam2026qr".into();

        let demo_peers = [
            ("demo-mbp", "MacBook Pro", "Beam", "macbook", "lan", true),
            ("demo-pc", "Windows Studio PC", "Beam", "desktop", "lan", false),
            ("demo-mac", "Living Room Mac", "Beam", "mac", "lan", false),
        ];
        s.peers.clear();
        for (id, name, model, kind, transport, trusted) in demo_peers {
            if trusted {
                s.contacts.insert(id.into(), name.into());
            }
            s.peers.insert(
                id.into(),
                PeerEndpoint {
                    id: id.into(),
                    name: name.into(),
                    model: model.into(),
                    device_kind: kind.into(),
                    transport: transport.into(),
                    trusted,
                    last_seen_ms: now_ms(),
                    last_seen: Instant::now() + std::time::Duration::from_secs(3600),
                    airdrop_addr: None,
                    airdrop_mac: None,
                    airdrop_flags: 0,
                    lan_addr: None,
                    direct_addr: None,
                },
            );
        }
        s.transfers = vec![TransferView {
            id: "demo-tx-1".into(),
            peer_id: Some("demo-pc".into()),
            direction: "send".into(),
            peer_name: "Windows Studio PC".into(),
            peer_model: "Beam".into(),
            device_kind: "desktop".into(),
            transport: "lan".into(),
            status: "asking".into(),
            bytes_done: 0,
            bytes_total: 268_435_456,
            speed_bps: 0,
            current_file: "Holiday.mov".into(),
            summary: "Holiday.mov".into(),
            thumbnail: None,
            saved_paths: Vec::new(),
            urls: Vec::new(),
            error: None,
            code: Some("402719".into()),
            needs_confirm: true,
            started_ms: now_ms(),
            updated_ms: now_ms(),
            started_at: Instant::now(),
            last_sample_at: Instant::now(),
            last_sample_bytes: 0,
        }];
    }

    pub fn save_config(&self) {
        let cfg = {
            let s = self.lock();
            SavedConfig {
                device_name: Some(s.device_name.clone()),
                contacts: s.contacts.clone(),
                confirmed: s.confirmed.clone(),
                mode: Some(s.mode),
                auto_accept: Some(s.auto_accept),
                theme: Some(s.theme.clone()),
                language: Some(s.language.clone()),
                airdrop: s.airdrop,
            }
        };
        if let Ok(json) = serde_json::to_string_pretty(&cfg) {
            let _ = identity::write_private(&config_path(), json.as_bytes());
        }
    }

    pub fn save_history(&self) {
        let hist = {
            let s = self.lock();
            s.history.clone()
        };
        if let Ok(json) = serde_json::to_string(&hist) {
            let _ = identity::write_private(&history_path(), json.as_bytes());
        }
    }

    pub fn snapshot(&self) -> StateSnapshot {
        let mut s = self.lock();
        let now = Instant::now();
        expire_peers(&mut s);
        // Keep active transfers + transfers finished within last 18s on stage
        s.transfers.retain(|t| {
            t.status == "asking"
                || t.status == "transferring"
                || now.saturating_duration_since(t.started_at).as_secs() < 18
                || (now_ms().saturating_sub(t.updated_ms) < 15_000)
        });

        let mut peers: Vec<PeerEndpoint> = s.peers.values().cloned().collect();
        // A computer with both Beam and AirDrop is shown once, the way that proves who it is.
        let beams: Vec<String> =
            peers.iter().filter(|p| p.transport == "lan").map(|p| p.name.clone()).collect();
        peers.retain(|p| p.transport == "lan" || !beams.contains(&p.name));
        for p in &mut peers {
            p.trusted = s.contacts.contains_key(&p.id);
        }
        peers.sort_by(|a, b| {
            b.trusted
                .cmp(&a.trusted)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        let mut incoming: Vec<IncomingPromptView> =
            s.incoming.values().map(|p| p.view.clone()).collect();
        incoming.sort_by_key(|i| i.created_ms);

        let turbo_url = format!(
            "http://{}:{}/drop/{}",
            s.lan_ip, s.turbo_port, s.turbo_token
        );

        StateSnapshot {
            me: MeView {
                version: env!("CARGO_PKG_VERSION"),
                id: s.my_id.clone(),
                name: s.device_name.clone(),
                mode: s.mode,
                auto_accept: s.auto_accept,
                theme: s.theme.clone(),
                language: s.language.clone(),
                platform: std::env::consts::OS.to_string(),
                kind: own_kind().into(),
                download_dir: s.download_dir.display().to_string(),
                lan_ip: s.lan_ip.clone(),
                turbo_url,
                turbo_port: s.turbo_port,
                lan_port: s.lan_port,
                airdrop: s.airdrop_switch(),
            },
            radio: s.radio.clone(),
            peers,
            incoming,
            transfers: s.transfers.clone(),
            history: s.history.clone(),
            staged: s.staged.clone(),
        }
    }

    pub fn broadcast_state(&self) {
        let snap = self.snapshot();
        if let Ok(payload) = serde_json::to_string(&serde_json::json!({
            "type": "state",
            "data": snap,
        })) {
            let _ = self.events_tx.send(payload);
        }
    }

    pub fn broadcast_event(&self, event_type: &str, data: serde_json::Value) {
        if let Ok(payload) = serde_json::to_string(&serde_json::json!({
            "type": event_type,
            "data": data,
        })) {
            let _ = self.events_tx.send(payload);
        }
        self.broadcast_state();
    }

    /// Trusts a computer, or stops trusting it. Only an id that the TLS handshake can prove
    /// is accepted, never a name.
    pub fn trust_device(&self, key: &str, name: &str, trusted: bool) -> bool {
        if trusted && !key.strip_prefix("lan:").is_some_and(identity::is_fingerprint) {
            return false;
        }
        {
            let mut s = self.lock();
            if trusted {
                s.contacts.insert(key.to_string(), name.to_string());
            } else {
                s.contacts.remove(key);
                s.confirmed.remove(key);
            }
        }
        self.save_config();
        self.broadcast_state();
        true
    }

    /// Picks up what another part of the same app saved: on an iPhone, the share menu runs
    /// as a separate program.
    pub fn reload_history(&self) {
        let history = read_history();
        self.lock().history = history;
        self.broadcast_state();
    }

    pub fn clear_history(&self) {
        self.lock().history.clear();
        self.save_history();
        self.broadcast_state();
    }

    /// Answers a request on screen. Returns false if it is no longer there.
    pub fn answer(&self, id: &str, accept: bool, trust_sender: bool) -> bool {
        let Some(mut p) = self.lock().incoming.remove(id) else {
            return false;
        };
        if accept && trust_sender && p.view.can_trust {
            self.trust_device(&p.view.sender_key, &p.view.sender_name, true);
        }
        if let Some(reply) = p.reply.take() {
            let _ = reply.send(accept);
        }
        self.broadcast_state();
        true
    }

    /// Stops a transfer. Returns false if it already ended.
    pub fn cancel(&self, id: &str) -> bool {
        let signal = self.lock().cancels.get(id).cloned();
        signal.map(|n| n.notify_one()).is_some()
    }

    /// The digits on both screens match, so the files may go. Remembers the device, so that
    /// the next time needs no comparing. Returns false if nothing waits for this answer.
    pub fn confirm_send(&self, id: &str) -> bool {
        {
            let mut guard = self.lock();
            let s = &mut *guard;
            let Some(go) = s.confirms.remove(id) else { return false };
            if let Some(t) = s.transfers.iter_mut().find(|t| t.id == id) {
                t.needs_confirm = false;
                if let Some(peer) = &t.peer_id {
                    s.confirmed.insert(peer.clone(), t.peer_name.clone());
                }
            }
            go.notify_one();
        }
        self.save_config();
        self.broadcast_state();
        true
    }

    pub fn change_settings(
        &self,
        name: Option<&str>,
        mode: Option<DiscoverMode>,
        auto_accept: Option<AutoAcceptMode>,
        theme: Option<String>,
        language: Option<String>,
    ) {
        let mut announce = false;
        {
            let mut s = self.lock();
            if let Some(n) = name.and_then(clean_label)
                && s.device_name != n
            {
                s.device_name = n;
                announce = true;
            }
            if let Some(m) = mode
                && s.mode != m
            {
                s.mode = m;
                announce = true;
            }
            if let Some(a) = auto_accept {
                s.auto_accept = a;
            }
            if let Some(t) = theme.filter(|t| matches!(t.as_str(), "system" | "light" | "dark")) {
                s.theme = t;
            }
            if let Some(l) = language.filter(|l| matches!(l.as_str(), "en" | "he")) {
                s.language = l;
            }
        }
        self.save_config();
        if announce {
            self.reload.send_modify(|n| *n += 1);
        }
        self.broadcast_state();
    }

    pub fn switch_airdrop(&self, on: bool) {
        self.lock().airdrop = Some(on);
        self.save_config();
        self.reload.send_modify(|n| *n += 1);
        self.broadcast_state();
    }

    /// Ends a transfer that is on screen.
    pub fn end_transfer(&self, id: &str, status: &str, error: Option<String>) {
        {
            let mut s = self.lock();
            s.cancels.remove(id);
            s.confirms.remove(id);
            s.incoming.remove(id);
            if let Some(t) = s.transfers.iter_mut().find(|t| t.id == id) {
                t.status = status.into();
                t.error = error;
                t.needs_confirm = false;
                t.updated_ms = now_ms();
            }
        }
        self.broadcast_state();
    }

    /// Registers a transfer the person can cancel; the returned signal fires if they do.
    pub fn cancellable(&self, id: &str) -> Arc<Notify> {
        let n = Arc::new(Notify::new());
        self.lock().cancels.insert(id.to_string(), n.clone());
        n
    }

    /// Follows changes of network, forgets devices that left, and retires an unused QR link.
    pub fn housekeeping(&self) {
        let ip = net::lan_ip();
        let changed = {
            let mut s = self.lock();
            let mut changed = expire_peers(&mut s);
            if s.lan_ip != ip {
                s.lan_ip = ip;
                changed = true;
            }
            let busy = s.transfers.iter().any(|t| t.transport == "turbo" && t.status == "transferring");
            if !busy && s.turbo_used.elapsed().as_secs() > TURBO_IDLE_SECS {
                s.turbo_token = random_hex(16);
                s.turbo_used = Instant::now();
                changed = true;
            }
            changed
        };
        if changed {
            self.broadcast_state();
        }
    }

    pub fn renew_turbo(&self) {
        {
            let mut s = self.lock();
            s.turbo_token = random_hex(16);
            s.turbo_used = Instant::now();
        }
        self.broadcast_state();
    }

    pub fn record_history(&self, entry: HistoryEntry) {
        {
            let mut s = self.lock();
            s.history.insert(0, entry.clone());
            if s.history.len() > 30 {
                s.history.truncate(30);
            }
        }
        self.save_history();
        self.broadcast_event(
            "transfer_completed",
            serde_json::to_value(&entry).unwrap_or(serde_json::Value::Null),
        );
    }

    pub fn update_transfer_progress(
        &self,
        id: &str,
        bytes_done: u64,
        bytes_total: Option<u64>,
        current_file: Option<&str>,
    ) {
        {
            let mut s = self.lock();
            if let Some(t) = s.transfers.iter_mut().find(|t| t.id == id) {
                t.status = "transferring".into();
                t.bytes_done = bytes_done;
                if let Some(tot) = bytes_total.filter(|&v| v > 0) {
                    t.bytes_total = tot;
                }
                if let Some(cf) = current_file.filter(|s| !s.is_empty()) {
                    let clean = Path::new(cf)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| cf.to_string());
                    t.current_file = clean;
                }
                t.code = None;
                let dt = t.last_sample_at.elapsed().as_secs_f64();
                if dt >= 0.25 && bytes_done >= t.last_sample_bytes {
                    let inst_bps = ((bytes_done - t.last_sample_bytes) as f64 / dt) as u64;
                    t.speed_bps = if t.speed_bps == 0 {
                        inst_bps
                    } else {
                        (t.speed_bps * 6 + inst_bps * 4) / 10
                    };
                    t.last_sample_at = Instant::now();
                    t.last_sample_bytes = bytes_done;
                }
                t.updated_ms = now_ms();
            }
        }
        self.broadcast_state();
    }
}

/// A QR link that no phone used for this long stops working.
const TURBO_IDLE_SECS: u64 = 30 * 60;

fn expire_peers(s: &mut InnerState) -> bool {
    let before = s.peers.len();
    let now = Instant::now();
    s.peers.retain(|_, p| {
        let ttl = if p.transport == "airdrop" { 45 } else { 10 };
        now.saturating_duration_since(p.last_seen).as_secs() < ttl
    });
    s.peers.len() != before
}
