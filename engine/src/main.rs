#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod airdrop_engine;
#[cfg(not(target_os = "linux"))]
#[path = "airdrop_stub.rs"]
mod airdrop_engine;

mod base64_util;
#[cfg(target_os = "linux")]
mod bluez;
mod embedded_assets;
mod files;
mod http_server;
mod identity;
mod lan_engine;
mod net;
mod state;
mod thumb;

use std::net::Ipv4Addr;
use std::path::PathBuf;

use tokio::net::TcpListener;

use crate::airdrop_engine::AirDropHandle;
use crate::state::SharedState;

fn resolve_project_root() -> PathBuf {
    if let Ok(root) = std::env::var("BEAM_ROOT") {
        let p = PathBuf::from(root);
        if p.join("ui/desktop.html").exists() {
            return p;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        while let Some(dir) = cur {
            if dir.join("ui/desktop.html").exists() {
                return dir.to_path_buf();
            }
            let share = dir.join("../share/beam");
            if share.join("ui/desktop.html").exists() {
                return share;
            }
            cur = dir.parent();
        }
    }
    if let Some(data) = dirs::data_local_dir() {
        let installed = data.join("beam");
        if installed.join("ui/desktop.html").exists() {
            return installed;
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn launch_app_window(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let candidates = [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        ];
        for bin in candidates {
            if std::path::Path::new(bin).exists() {
                let _ = std::process::Command::new(bin)
                    .arg(format!("--app={url}"))
                    .arg("--window-size=960,650")
                    .spawn();
                return;
            }
        }
        let _ = opener::open(url);
    }
    #[cfg(target_os = "macos")]
    let _ = opener::open(url);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let args: Vec<String> = std::env::args().collect();
    let demo_lang = args
        .iter()
        .position(|a| a == "--demo")
        .map(|i| args.get(i + 1).cloned().unwrap_or_else(|| "en".into()));
    let open_window = args.iter().any(|a| a == "--open-window")
        || (cfg!(target_os = "windows") && !args.iter().any(|a| a == "--headless"));

    if args.iter().any(|a| a == "--version") {
        println!("beam-engine {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let project_root = resolve_project_root();
    let ui_dir = project_root.join("ui");
    let assets_dir = project_root.join("assets");

    let desired_ui_port: u16 = args
        .iter()
        .position(|a| a == "--ui-port")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .or_else(|| std::env::var("BEAM_UI_PORT").ok().and_then(|s| s.parse().ok()))
        .unwrap_or(47821);
    let desired_turbo_port: u16 = args
        .iter()
        .position(|a| a == "--turbo-port")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .or_else(|| std::env::var("BEAM_TURBO_PORT").ok().and_then(|s| s.parse().ok()))
        .unwrap_or(28005);

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

    // Clicking the icon again must bring the window back, not start a second engine.
    if demo_lang.is_none()
        && let Some(url) = http_server::running_window_url().await
    {
        println!("BEAM_ALREADY_RUNNING");
        if open_window {
            launch_app_window(&url);
        }
        return Ok(());
    }
    let ui_listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, desired_ui_port)).await {
        Ok(l) => l,
        // Another program, or another user of this computer, has the usual port.
        Err(_) => TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?,
    };
    let state = SharedState::load(desired_turbo_port)?;

    let airdrop = if let Some(lang) = &demo_lang {
        state.seed_demo(lang);
        AirDropHandle::mock(state.clone())
    } else {
        lan_engine::start(state.clone(), shutdown_rx.clone());
        AirDropHandle::start(state.clone(), shutdown_rx.clone())
    };

    let (ui_port, turbo_port) = http_server::start_servers(
        state.clone(),
        airdrop,
        ui_dir,
        assets_dir,
        ui_listener,
        desired_turbo_port,
        shutdown_rx,
    )
    .await?;

    let key = state.lock().ui_token.clone();
    let ui_url = http_server::window_url(ui_port, &key);
    if demo_lang.is_none() {
        http_server::write_session(ui_port, &key)?;
    }

    // The full address holds the secret, so it stays out of logs, except in the demo.
    let shown = if demo_lang.is_some() { ui_url.clone() } else { format!("http://127.0.0.1:{ui_port}") };
    println!("BEAM_READY {shown} turbo={turbo_port}");

    if open_window {
        launch_app_window(&ui_url);
    }

    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate())?;
        let mut sigint = signal(SignalKind::interrupt())?;
        tokio::select! {
            _ = sigterm.recv() => {}
            _ = sigint.recv() => {}
            _ = state.quit.notified() => {}
        }
    }
    #[cfg(not(unix))]
    {
        tokio::select! {
            r = tokio::signal::ctrl_c() => r?,
            _ = state.quit.notified() => {}
        }
    }

    if demo_lang.is_none() {
        let _ = std::fs::remove_file(state::session_path());
    }
    let _ = shutdown_tx.send(true);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    Ok(())
}
