#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod airdrop;
#[cfg(target_os = "macos")]
mod awake;
mod chooser;
mod cli;
mod embedded_assets;
mod http_server;
mod mcp;

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use beam_engine::{files, identity, lan_engine, net, state, thumb};
use tokio::net::TcpListener;

use crate::airdrop::AirDropHandle;
use crate::state::SharedState;

/// Where to read the window's files from, if not from the program itself. Only a folder that
/// was named on purpose counts: received files may land beside the program or in the current
/// folder, so nothing there is ever looked at.
fn asset_root() -> Option<PathBuf> {
    let named = std::env::var_os("BEAM_ROOT").map(PathBuf::from);
    // While developing, changes to the page show without building again.
    let source = cfg!(debug_assertions).then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    named.into_iter().chain(source).find(|p| p.is_absolute() && p.join("ui/desktop.html").exists())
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
            if Path::new(bin).exists() {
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
    let args: Vec<String> = std::env::args().collect();
    let _ = cli::own_path();
    if cli::is_command(&args) {
        // Leaves at once, also while a question in the terminal still waits for an answer.
        std::process::exit(cli::run(&args).await);
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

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

    let root = asset_root();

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

    // One at a time: two that start together would both find nobody running.
    let starting = if demo_lang.is_none() { http_server::start_lock().await } else { None };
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
        root,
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
    drop(starting);

    // The full address holds the secret, so it stays out of logs, except in the demo.
    let shown = if demo_lang.is_some() { ui_url.clone() } else { format!("http://127.0.0.1:{ui_port}") };
    println!("BEAM_READY {shown} turbo={turbo_port}");

    if open_window {
        launch_app_window(&ui_url);
    }
    #[cfg(target_os = "macos")]
    tokio::spawn(awake::follow(state.clone()));
    if args.iter().any(|a| a == cli::HELPER) {
        tokio::spawn(cli::quit_when_idle(state.clone()));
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
        http_server::remove_session();
    }
    let _ = shutdown_tx.send(true);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    Ok(())
}
