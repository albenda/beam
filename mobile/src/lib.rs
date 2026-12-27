//! The engine as a C library for the iPhone app: JSON commands go in, JSON messages come out.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use beam_engine::lan_engine::{self, Service};
use beam_engine::state::{self, AutoAcceptMode, DiscoverMode, Setup, SharedState};
use serde::Deserialize;
use tokio::runtime::Runtime;
use tokio::sync::{broadcast::error::RecvError, watch};

pub type Listener = extern "C" fn(*mut c_void, *const c_char);

#[derive(Deserialize)]
struct Start {
    config_dir: PathBuf,
    download_dir: PathBuf,
    name: String,
    kind: String,
    language: String,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Command {
    /// Opens the network, when the app comes to the front.
    Resume,
    /// Closes it. Transfers that are already running go on.
    Pause,
    /// Bonjour found a device, or lost it.
    Found(Service),
    Lost {
        id: String,
    },
    Send {
        peer_id: String,
        #[serde(default)]
        paths: Vec<PathBuf>,
        #[serde(default)]
        urls: Vec<String>,
    },
    Answer {
        id: String,
        accept: bool,
        #[serde(default)]
        trust: bool,
    },
    Cancel {
        id: String,
    },
    Trust {
        key: String,
        name: String,
        trusted: bool,
    },
    Settings {
        name: Option<String>,
        mode: Option<DiscoverMode>,
        auto_accept: Option<AutoAcceptMode>,
        language: Option<String>,
    },
    ClearHistory,
    /// Sends the whole state to the listener once more.
    State,
}

struct Engine {
    runtime: Runtime,
    state: SharedState,
    network: Mutex<Option<watch::Sender<bool>>>,
}

static ENGINE: OnceLock<Engine> = OnceLock::new();

/// Swift promises that the context outlives the engine and may be used from any thread.
struct Context(*mut c_void);
unsafe impl Send for Context {}

impl Context {
    fn tell(&self, listener: Listener, json: String) {
        if let Ok(text) = CString::new(json) {
            listener(self.0, text.as_ptr());
        }
    }
}

fn start(setup: Start, listener: Listener, context: Context) -> Result<(), String> {
    if ENGINE.get().is_some() {
        return Ok(());
    }
    state::set_up(Setup {
        config_dir: setup.config_dir,
        download_dir: setup.download_dir,
        kind: if setup.kind == "ipad" {
            "ipad"
        } else {
            "iphone"
        },
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let state = SharedState::load(0).map_err(|e| e.to_string())?;
    let named = state.lock().device_name != "Beam";
    state.change_settings(
        (!named).then_some(setup.name.as_str()),
        None,
        None,
        None,
        Some(setup.language),
    );

    let mut events = state.events_tx.subscribe();
    let shared = state.clone();
    runtime.spawn(async move {
        loop {
            match events.recv().await {
                Ok(json) => context.tell(listener, json),
                // Too many at once: skip to how things stand now.
                Err(RecvError::Lagged(_)) => shared.broadcast_state(),
                Err(RecvError::Closed) => return,
            }
        }
    });
    let _ = ENGINE.set(Engine {
        runtime,
        state,
        network: Mutex::new(None),
    });
    Ok(())
}

fn run(engine: &Engine, command: Command) -> Result<(), String> {
    let state = &engine.state;
    match command {
        Command::Resume => {
            let mut network = engine.network.lock().unwrap_or_else(|e| e.into_inner());
            if network.is_none() {
                state.reload_history();
                let (stop, stopped) = watch::channel(false);
                let _guard = engine.runtime.enter();
                lan_engine::start(state.clone(), stopped);
                *network = Some(stop);
            }
        }
        Command::Pause => {
            let stop = engine
                .network
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(stop) = stop {
                let _ = stop.send(true);
                // The goodbye needs a moment to leave before the device list is emptied.
                std::thread::sleep(std::time::Duration::from_millis(60));
                let mut s = state.lock();
                s.peers.clear();
                s.found.clear();
            }
        }
        Command::Found(service) => lan_engine::found(state, service),
        Command::Lost { id } => lan_engine::lost(state, &id),
        Command::Send {
            peer_id,
            paths,
            urls,
        } => {
            let peer = state
                .lock()
                .peers
                .get(&peer_id)
                .cloned()
                .ok_or("peer_gone")?;
            engine
                .runtime
                .block_on(lan_engine::send(state.clone(), peer, paths, urls))?;
        }
        Command::Answer { id, accept, trust } => {
            state
                .answer(&id, accept, trust)
                .then_some(())
                .ok_or("prompt_gone")?;
        }
        Command::Cancel { id } => state.cancel(&id).then_some(()).ok_or("transfer_gone")?,
        Command::Trust { key, name, trusted } => {
            state
                .trust_device(&key, &name, trusted)
                .then_some(())
                .ok_or("cannot_trust")?;
        }
        Command::Settings {
            name,
            mode,
            auto_accept,
            language,
        } => {
            state.change_settings(name.as_deref(), mode, auto_accept, None, language);
        }
        Command::ClearHistory => state.clear_history(),
        Command::State => state.broadcast_state(),
    }
    Ok(())
}

/// # Safety
/// `text` is null or a C string.
unsafe fn read<T: for<'a> Deserialize<'a>>(text: *const c_char) -> Result<T, String> {
    if text.is_null() {
        return Err("empty".into());
    }
    let text = unsafe { CStr::from_ptr(text) };
    serde_json::from_slice(text.to_bytes()).map_err(|e| e.to_string())
}

/// # Safety
/// See `include/beam.h`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beam_start(
    setup: *const c_char,
    listener: Listener,
    context: *mut c_void,
) -> c_int {
    let context = Context(context);
    let started = unsafe { read(setup) }.and_then(|s| start(s, listener, context));
    c_int::from(started.is_err())
}

/// # Safety
/// See `include/beam.h`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beam_call(command: *const c_char) -> *mut c_char {
    let done = unsafe { read(command) }.and_then(|c| {
        ENGINE
            .get()
            .ok_or_else(|| "not_started".into())
            .and_then(|e| run(e, c))
    });
    let answer = match done {
        Ok(()) => serde_json::json!({ "ok": true }),
        Err(e) => serde_json::json!({ "ok": false, "error": e }),
    };
    CString::new(answer.to_string())
        .unwrap_or_default()
        .into_raw()
}

/// # Safety
/// `text` came from `beam_call` and wasn't freed before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beam_free(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}
