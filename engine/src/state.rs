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
    /// Computers that were added by address, because this network hides them from each other.
    #[serde(default)]
    pub addresses: Vec<String>,
    /// The folder for received files, if it isn't the usual Downloads.
    #[serde(default)]
    pub save_dir: Option<PathBuf>,
}

/// A text as the lists on screen show it. The whole of it is in [`InnerState::texts`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextView {
    pub preview: String,
    pub chars: usize,
    /// Whether the preview is only the beginning.
    pub cut: bool,
}

impl TextView {
    const PREVIEW: usize = 400;

    pub fn new(text: &str) -> Self {
        let chars = text.chars().count();
        Self { preview: text.chars().take(Self::PREVIEW).collect(), chars, cut: chars > Self::PREVIEW }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AddressView {
    pub address: String,
    /// The computer that answers there now, if one does.
    pub name: Option<String>,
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
    /// The offer is a text. It arrives only after the answer, so only its size is known.
    pub is_text: bool,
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
    /// The digits were compared with it before, so nothing waits for that again.
    pub compared: bool,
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
    /// Where its last announcement came from.
    #[serde(skip)]
    pub heard_from: Option<SocketAddr>,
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
    pub text: Option<TextView>,
    /// The other computer has a Beam that knows no texts, so this one went as a text file.
    pub as_file: bool,
    pub error: Option<String>,
    pub code: Option<String>,
    /// Sending: nothing leaves before the person says that both screens show `code`.
    pub needs_confirm: bool,
    /// It did not arrive, and can be sent again as it was.
    pub can_retry: bool,
    /// An AI agent sent it, not a person.
    pub agent: bool,
    /// Sending: agents on the other computer can read what comes from ours.
    pub agents_there: bool,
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
    /// Kept while Beam runs, and never written to the disk: a text is often a password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextView>,
    /// An AI agent sent it, not a person.
    #[serde(default)]
    pub agent: bool,
    pub timestamp_ms: u64,
}

/// Something that arrived from a trusted computer, as AI agents on this one may read it. Like
/// the texts, it is kept while Beam runs and never written to the disk.
#[derive(Debug, Clone, Serialize)]
pub struct Letter {
    /// Counts up, so that an agent can ask for what came after the last one it saw.
    pub n: u64,
    pub id: String,
    #[serde(skip)]
    pub peer_id: String,
    pub from: String,
    /// Whether an agent wrote it. What a person sent is only mentioned in the list: it may be
    /// a password on its way to somewhere else.
    pub agent: bool,
    pub text: Option<String>,
    /// The length of the text, in letters.
    pub chars: usize,
    pub files: Vec<String>,
    pub links: Vec<String>,
    pub at_ms: u64,
    /// An agent on this computer already got it.
    pub seen: bool,
}

/// How many letters wait for agents, and how much text in all of them.
const LETTERS: usize = 100;
const LETTERS_BYTES: usize = 8 << 20;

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
    /// Where received files go now.
    pub download_dir: String,
    /// Whether that is a folder the person chose, not the usual Downloads.
    pub own_folder: bool,
    /// The chosen folder, while it isn't there: a disk that was unplugged, for example.
    pub missing_folder: Option<String>,
    pub lan_ip: String,
    pub turbo_url: String,
    pub turbo_port: u16,
    /// Where other computers and phones reach us, or 0 while we aren't listening.
    pub lan_port: u16,
    /// Computers added by address.
    pub addresses: Vec<AddressView>,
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
    /// The usual place for received files. See `save_dir`.
    pub download_dir: PathBuf,
    /// Another place that the person chose.
    pub chosen_dir: Option<PathBuf>,
    pub lan_ip: String,
    pub turbo_port: u16,
    pub lan_port: u16,
    pub turbo_token: String,
    /// The secret that the app window shows to use the local API.
    pub ui_token: String,
    /// When a window or a command last asked for something, and how many still wait for an answer.
    pub last_request: Instant,
    pub open_requests: usize,
    /// When a phone last used the QR link.
    pub turbo_used: Instant,
    pub cancels: HashMap<String, Arc<Notify>>,
    pub confirms: HashMap<String, Arc<Notify>>,
    pub radio: RadioStatus,
    pub peers: HashMap<String, PeerEndpoint>,
    /// Devices that Bonjour found, by id, and where to announce ourselves to each.
    pub found: HashMap<String, Vec<SocketAddr>>,
    /// Addresses the person added, and where each one leads now.
    pub addresses: Vec<String>,
    pub address_book: HashMap<String, Vec<SocketAddr>>,
    /// Places that were just removed, and still have to hear that we left.
    pub goodbyes: Vec<SocketAddr>,
    /// Whole texts that were sent or received, by transfer.
    pub texts: HashMap<String, String>,
    pub letters: Vec<Letter>,
    pub last_letter: u64,
    /// Different on each start, when the counting begins again.
    pub letters_run: String,
    /// What each transfer on screen was asked to send, to do it again if it fails.
    pub parcels: HashMap<String, Parcel>,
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

/// What to send, and to whom.
#[derive(Debug, Clone)]
pub struct Parcel {
    pub peer_id: String,
    pub paths: Vec<PathBuf>,
    pub urls: Vec<String>,
    pub text: Option<String>,
    /// An AI agent asked for it.
    pub agent: bool,
}

impl InnerState {
    /// Where received files go: the folder the person chose, or Downloads while it isn't there.
    pub fn save_dir(&self) -> PathBuf {
        self.chosen_dir.as_ref().filter(|d| d.is_dir()).unwrap_or(&self.download_dir).clone()
    }

    /// Whether nothing has to be compared before sending to this device.
    pub fn is_known(&self, id: &str, name: &str) -> bool {
        self.contacts.contains_key(id) || self.confirmed.get(id).is_some_and(|n| n == name)
    }

    /// The computer that answers at one of these places.
    pub fn answers_at(&self, places: &[SocketAddr]) -> Option<&PeerEndpoint> {
        self.peers.values().find(|p| p.heard_from.is_some_and(|a| places.contains(&a)))
    }

    /// Forgets every text that nothing on screen refers to.
    fn drop_unused_texts(&mut self) {
        let (history, transfers) = (&self.history, &self.transfers);
        self.texts.retain(|id, _| history.iter().any(|h| h.id == *id) || transfers.iter().any(|t| t.id == *id));
        self.parcels.retain(|id, _| transfers.iter().any(|t| t.id == *id));
    }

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
    /// Announces this computer now, without waiting for the next round.
    pub announce_now: Arc<Notify>,
    pub quit: Arc<Notify>,
    /// Changes when something arrives that agents may read.
    pub mail: Arc<watch::Sender<u64>>,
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
        let mut cfg: SavedConfig = match std::fs::read_to_string(&cfg_file).map(|s| serde_json::from_str(&s)) {
            Ok(Ok(cfg)) => cfg,
            // The defaults are about to be saved in its place, so what is there is kept aside.
            Ok(Err(_)) => {
                let _ = std::fs::rename(&cfg_file, cfg_file.with_extension("json.unreadable"));
                SavedConfig::default()
            }
            Err(_) => SavedConfig::default(),
        };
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
                chosen_dir: cfg.save_dir.filter(|d| d.is_absolute()),
                lan_ip,
                turbo_port,
                lan_port: 0,
                turbo_token: random_hex(16),
                ui_token: random_hex(32),
                last_request: Instant::now(),
                open_requests: 0,
                turbo_used: Instant::now(),
                cancels: HashMap::new(),
                radio: RadioStatus { state: "none", ..RadioStatus::default() },
                airdrop: cfg.airdrop,
                peers: HashMap::new(),
                found: HashMap::new(),
                addresses: cfg.addresses,
                address_book: HashMap::new(),
                goodbyes: Vec::new(),
                texts: HashMap::new(),
                letters: Vec::new(),
                last_letter: 0,
                letters_run: random_hex(4),
                parcels: HashMap::new(),
                incoming: HashMap::new(),
                transfers: Vec::new(),
                history,
                staged: Vec::new(),
            })),
            identity,
            events_tx,
            reload: Arc::new(watch::Sender::new(0)),
            scan_trigger: Arc::new(Notify::new()),
            announce_now: Arc::new(Notify::new()),
            quit: Arc::new(Notify::new()),
            mail: Arc::new(watch::Sender::new(0)),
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
                    compared: trusted,
                    last_seen_ms: now_ms(),
                    last_seen: Instant::now() + std::time::Duration::from_secs(3600),
                    airdrop_addr: None,
                    airdrop_mac: None,
                    airdrop_flags: 0,
                    lan_addr: None,
                    direct_addr: None,
                    heard_from: None,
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
            text: None,
            as_file: false,
            error: None,
            code: Some("402719".into()),
            needs_confirm: true,
            can_retry: false,
            agent: false,
            agents_there: false,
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
                addresses: s.addresses.clone(),
                save_dir: s.chosen_dir.clone(),
            }
        };
        if let Ok(json) = serde_json::to_string_pretty(&cfg) {
            let _ = identity::write_private(&config_path(), json.as_bytes());
        }
    }

    pub fn save_history(&self) {
        let hist = {
            let s = self.lock();
            s.history.iter().filter(|h| h.text.is_none()).cloned().collect::<Vec<_>>()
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
        let mut gone = false;
        s.transfers.retain(|t| {
            // A text waits to be copied, by someone who may still be at the other computer.
            let to_copy = t.text.is_some() && !t.agent && t.direction == "receive" && t.status == "completed";
            // What failed is worth knowing also for someone who was away from the screen.
            let stays = to_copy || t.status == "failed";
            let keep = t.status == "asking"
                || t.status == "transferring"
                || now.saturating_duration_since(t.started_at).as_secs() < 18
                || now_ms().saturating_sub(t.updated_ms) < if stays { NEWS_STAYS_MS } else { 15_000 };
            gone |= !keep;
            keep
        });
        if gone {
            s.drop_unused_texts();
        }

        let mut peers: Vec<PeerEndpoint> = s.peers.values().cloned().collect();
        // A computer with both Beam and AirDrop is shown once, the way that proves who it is.
        let beams: Vec<String> =
            peers.iter().filter(|p| p.transport == "lan").map(|p| p.name.clone()).collect();
        peers.retain(|p| p.transport == "lan" || !beams.contains(&p.name));
        for p in &mut peers {
            p.trusted = s.contacts.contains_key(&p.id);
            p.compared = s.is_known(&p.id, &p.name);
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

        let folder = s.save_dir();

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
                own_folder: folder != s.download_dir,
                missing_folder: s.chosen_dir.as_ref().filter(|d| **d != folder).map(|d| d.display().to_string()),
                download_dir: folder.display().to_string(),
                lan_ip: s.lan_ip.clone(),
                turbo_url,
                turbo_port: s.turbo_port,
                lan_port: s.lan_port,
                addresses: s
                    .addresses
                    .iter()
                    .map(|a| AddressView {
                        address: a.clone(),
                        name: s.address_book.get(a).and_then(|p| s.answers_at(p)).map(|p| p.name.clone()),
                    })
                    .collect(),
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
        let mut s = self.lock();
        s.history = history;
        s.drop_unused_texts();
        drop(s);
        self.broadcast_state();
    }

    pub fn clear_history(&self) {
        {
            let mut s = self.lock();
            s.history.clear();
            s.letters.clear();
            // A text on screen goes with its entry: clearing means that nothing is left of it.
            s.transfers.retain(|t| t.text.is_none() || matches!(t.status.as_str(), "asking" | "transferring"));
            s.drop_unused_texts();
        }
        self.save_history();
        self.broadcast_state();
    }

    /// Keeps what arrived for the agents on this computer, if it came from a trusted one.
    pub fn keep_letter(&self, peer_id: &str, entry: &HistoryEntry) {
        {
            let mut guard = self.lock();
            let s = &mut *guard;
            if !s.contacts.contains_key(peer_id) {
                return;
            }
            let text = s.texts.get(&entry.id).cloned();
            s.last_letter += 1;
            s.letters.push(Letter {
                n: s.last_letter,
                id: entry.id.clone(),
                peer_id: peer_id.into(),
                from: entry.peer_name.clone(),
                agent: entry.agent,
                chars: text.as_ref().map_or(0, |t| t.chars().count()),
                text,
                files: entry.paths.clone(),
                links: entry.urls.clone(),
                at_ms: entry.timestamp_ms,
                seen: false,
            });
            let mut bytes: usize = s.letters.iter().map(Letter::bytes).sum();
            while s.letters.len() > LETTERS || (bytes > LETTERS_BYTES && s.letters.len() > 1) {
                bytes -= s.letters.remove(0).bytes();
            }
        }
        self.mail.send_modify(|n| *n += 1);
    }

    /// Notes that an agent got these letters.
    pub fn letters_seen(&self, got: &[Letter]) {
        for l in &mut self.lock().letters {
            l.seen |= got.iter().any(|g| g.n == l.n);
        }
    }

    /// The letters after number `after`, oldest first, up to about `room` bytes of text, and
    /// whether more are waiting. Only from computers that are still trusted. The words of a
    /// person are left out.
    pub fn letters_after(&self, after: u64, room: usize) -> (Vec<Letter>, bool) {
        let s = self.lock();
        let mut out: Vec<Letter> = Vec::new();
        let mut used = 0;
        for l in s.letters.iter().filter(|l| l.n > after && s.contacts.contains_key(&l.peer_id)) {
            let mut copy = l.clone();
            if !copy.agent {
                copy.text = None;
            }
            used += copy.bytes();
            if !out.is_empty() && used > room {
                return (out, true);
            }
            out.push(copy);
        }
        (out, false)
    }

    /// One whole letter, also of a person.
    pub fn letter(&self, id: &str) -> Option<Letter> {
        let s = self.lock();
        s.letters.iter().find(|l| l.id == id && s.contacts.contains_key(&l.peer_id)).cloned()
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

    /// Takes a transfer that ended off the screen. Returns false if it isn't there.
    pub fn dismiss(&self, id: &str) -> bool {
        let found = {
            let mut s = self.lock();
            let before = s.transfers.len();
            s.transfers.retain(|t| t.id != id || matches!(t.status.as_str(), "asking" | "transferring"));
            s.drop_unused_texts();
            s.transfers.len() != before
        };
        self.broadcast_state();
        found
    }

    /// Remembers what a transfer sends, so that it can be sent again.
    pub fn keep_parcel(&self, id: &str, parcel: Parcel) {
        let mut guard = self.lock();
        let s = &mut *guard;
        if let Some(t) = s.transfers.iter_mut().find(|t| t.id == id) {
            t.can_retry = matches!(t.status.as_str(), "failed" | "cancelled" | "declined");
            s.parcels.insert(id.into(), parcel);
        }
    }

    /// Whether files are on their way right now.
    pub fn moving(&self) -> bool {
        self.lock().transfers.iter().any(|t| t.status == "transferring")
    }

    /// Whether anything is being offered or moved right now.
    pub fn busy(&self) -> bool {
        self.lock().transfers.iter().any(|t| matches!(t.status.as_str(), "asking" | "transferring"))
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

    /// Chooses the folder for received files. `None` goes back to Downloads.
    pub fn choose_folder(&self, dir: Option<PathBuf>) -> Result<(), String> {
        if let Some(d) = &dir {
            if !d.is_absolute() || !d.is_dir() {
                return Err("folder_gone".into());
            }
            // Asking the system is not enough: only writing shows that writing works.
            let probe = d.join(format!(".beam-{}", random_hex(6)));
            let wrote = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe);
            let _ = std::fs::remove_file(&probe);
            wrote.map_err(|_| "no_permission")?;
        }
        {
            let mut s = self.lock();
            s.chosen_dir = dir.filter(|d| *d != s.download_dir);
        }
        self.save_config();
        self.reload.send_modify(|n| *n += 1);
        self.broadcast_state();
        Ok(())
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
            let again = s.parcels.contains_key(id);
            if let Some(t) = s.transfers.iter_mut().find(|t| t.id == id) {
                t.status = status.into();
                t.error = error;
                t.needs_confirm = false;
                t.can_retry = again && matches!(status, "failed" | "cancelled" | "declined");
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
            // Counted apart, so that many texts can't push the files off the list, nor two
            // agents that talk to each other what people sent.
            let (mut texts, mut files, mut agents) = (0, 0, 0);
            s.history.retain(|h| {
                let kept = match (h.agent, h.text.is_some()) {
                    (_, false) => &mut files,
                    (false, true) => &mut texts,
                    (true, true) => &mut agents,
                };
                *kept += 1;
                *kept <= 30
            });
            // Texts wait on screen to be copied, but nobody can fill the memory with them.
            let mut waiting = 0;
            s.transfers.retain(|t| {
                let text = t.text.is_some() && !t.agent;
                waiting += usize::from(text && t.status == "completed");
                !text || t.status != "completed" || waiting <= TEXTS_ON_SCREEN
            });
            s.drop_unused_texts();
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

/// How long a received text stays on screen when nobody copies it.
const NEWS_STAYS_MS: u64 = 10 * 60 * 1000;
const TEXTS_ON_SCREEN: usize = 5;

impl Letter {
    /// What it takes in the memory, and in the answer to an agent.
    fn bytes(&self) -> usize {
        let lines = self.files.iter().chain(&self.links).map(|l| l.len() + 8);
        self.text.as_ref().map_or(0, String::len) + lines.sum::<usize>() + 200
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
