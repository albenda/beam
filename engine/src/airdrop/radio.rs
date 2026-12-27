//! Apple's own wireless link (AWDL) on Linux: the radio, which the owlyd service runs, and
//! the devices it hears.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddrV6;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use owly_airdrop::driver::sender::Sender;
use owly_airdrop::proto::mdns::{self, RECEIVER_FLAGS, SUPPORTS_DVZIP};
use owly_airdrop::proto::sender as tx_proto;
use owly_awdl::MacAddr;
use owly_radio::quirks::Mode;
use owly_radio::radio::{Announce, Capabilities};
use owly_radio::rundir::{RUN_DIR, RunDir};
use owlyd::api::{self, LinkInfo, RadioProxy};
use tokio::sync::watch;

use super::{
    AIRDROP_PORT, Interface, bluez, browse, run_receiver_manager, service_id, upsert_airdrop_peer,
};
use crate::state::{SharedState, now_ms};

/// The system starts the radio's service by this file, the first time it is needed.
const SERVICE_FILE: &str = "/usr/share/dbus-1/system-services/io.github.t4t5.Owly.service";

fn burst(announce: Option<Announce>) -> Option<mdns::Burst> {
    let a = announce?;
    Some(mdns::Burst {
        count: a.count,
        interval: a.interval,
        pause: a.pause,
    })
}

/// The channel that Wi-Fi is on now, or nothing.
fn wifi_channel() -> String {
    let out = std::process::Command::new("iw").arg("dev").output();
    let text = out
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    text.lines()
        .find_map(|l| l.trim().strip_prefix("channel ")?.split_whitespace().next())
        .unwrap_or_default()
        .to_string()
}

/// What stands in the way of the radio on this computer: a state for `RadioStatus` and the
/// radio's own words.
fn obstacle(caps: &Capabilities) -> Option<(&'static str, String)> {
    let first = caps.missing.first();
    let say = first.map(|m| m.say.clone()).unwrap_or_default();
    if !caps.hardware || first.is_some_and(|m| m.id == "hardware") {
        return Some(("unsupported", say));
    }
    if !Path::new(SERVICE_FILE).exists() {
        return Some(("not_installed", String::new()));
    }
    first?;
    let state = match caps.mode {
        Some(Mode::Shared) if wifi_channel().is_empty() => "no_wifi",
        Some(Mode::Shared) => "wrong_channel",
        _ => "trouble",
    };
    Some((state, say))
}

/// Keeps the AirDrop radio on for as long as Beam runs, and says in `state.radio` how it is.
pub struct Radio {
    pub state: SharedState,
    /// The radio's network interface, or 0 while it is off.
    pub index: Arc<AtomicU32>,
}

impl Radio {
    pub async fn keep_on(&self, mut shutdown: watch::Receiver<bool>) {
        let mut reload = self.state.reload.subscribe();
        while !*shutdown.borrow() {
            reload.mark_unchanged();
            let probe = || owly_radio::probe::from_config(RunDir::new(RUN_DIR));
            let caps = tokio::task::spawn_blocking(probe)
                .await
                .unwrap_or_else(|_| Capabilities::none());
            let wanted = {
                let mut s = self.state.lock();
                s.radio.takes_wifi =
                    matches!(caps.mode, Some(Mode::Exclusive | Mode::ActiveMonitor));
                s.radio.wifi_channel = wifi_channel();
                s.airdrop_wanted()
            };
            let wait = match obstacle(&caps) {
                Some((state, detail)) => {
                    self.show(state, detail);
                    15
                }
                None if !wanted => {
                    self.show("off", String::new());
                    60
                }
                None => {
                    self.show("starting", String::new());
                    let ended = self.run_session(&mut shutdown, &mut reload).await;
                    self.index.store(0, Ordering::Relaxed);
                    match ended {
                        Ok(()) => continue,
                        Err(e) => self.show("trouble", e),
                    }
                    4
                }
            };
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
                _ = reload.changed() => {}
                _ = shutdown.changed() => {}
            }
        }
    }

    fn show(&self, state: &'static str, detail: String) {
        {
            let mut s = self.state.lock();
            s.radio.state = state;
            s.radio.detail = detail;
            s.radio.scanning_ble = false;
        }
        self.state.broadcast_state();
    }

    /// Runs the radio until Beam closes or the person switches it off. An error means that
    /// it stopped by itself.
    async fn run_session(
        &self,
        shutdown: &mut watch::Receiver<bool>,
        reload: &mut watch::Receiver<u64>,
    ) -> Result<(), String> {
        let conn = api::connect(None)
            .await
            .map_err(|e| format!("owlyd is not available: {e}"))?;
        let radio = RadioProxy::new(&conn)
            .await
            .map_err(|e| format!("D-Bus error talking to owlyd: {e}"))?;
        let mut radio_states = radio
            .receive_radio_state()
            .await
            .map_err(|e| e.to_string())?;

        // Acquire lease (or reuse if owlyd already holds awdl0 up from another client)
        let mut owned_lease: Option<u64> = None;
        let link_info = match radio.acquire(0).await {
            Ok((lease_id, dict)) => {
                owned_lease = Some(lease_id);
                LinkInfo::from_dict(&dict)
                    .ok_or_else(|| "owlyd sent no link details".to_string())?
            }
            Err(e) => {
                // Check if already up
                let dict = radio.link().await.map_err(|_| e.to_string())?;
                LinkInfo::from_dict(&dict).ok_or_else(|| e.to_string())?
            }
        };

        // Wait up to 8s for IPv6 link-local on awdl0 to finish DAD
        let mut iface_opt = None;
        for _ in 0..32 {
            if let Ok(iface) = Interface::lookup(&link_info.interface) {
                iface_opt = Some(iface);
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let iface = iface_opt.ok_or_else(|| "awdl0 got no IPv6 address".to_string())?;
        self.index.store(iface.index, Ordering::Relaxed);

        self.show("ready", String::new());

        // Spawn continuous receiver + continuous discovery radar on this awdl0 session
        let (session_stop_tx, session_stop_rx) = watch::channel(false);
        let rx_task = tokio::spawn(run_receiver_manager(
            self.state.clone(),
            iface.clone(),
            burst(link_info.announce),
            session_stop_rx.clone(),
        ));
        let radar_task = tokio::spawn(run_radar_discovery(
            self.state.clone(),
            iface.clone(),
            radio.clone(),
            session_stop_rx,
        ));

        // Trigger an initial discovery sweep on startup
        self.state.scan_trigger.notify_one();

        let exit_reason: Result<(), String> = loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break Ok(());
                    }
                }
                _ = reload.changed() => {
                    if !self.state.lock().airdrop_wanted() {
                        break Ok(());
                    }
                }
                Some(sig) = radio_states.next() => {
                    if let Ok(args) = sig.args()
                        && args.state == "idle"
                        && owned_lease.is_none_or(|l| args.lease == l)
                    {
                        break Err(format!("radio closed: {}", args.reason));
                    }
                }
            }
        };

        let _ = session_stop_tx.send(true);
        rx_task.abort();
        radar_task.abort();
        self.index.store(0, Ordering::Relaxed);

        if let Some(lease) = owned_lease {
            let _ = radio.release(lease).await;
        }
        exit_reason
    }
}

async fn run_radar_discovery(
    state: SharedState,
    iface: Interface,
    radio: RadioProxy<'static>,
    mut stop: watch::Receiver<bool>,
) {
    let my_name = { state.lock().device_name.clone() };
    let Ok(sender) = Sender::new(tx_proto::Config::new(my_name, service_id(&state))) else {
        return;
    };
    let sender = Arc::new(sender);

    let browse_task = tokio::spawn(browse(state.clone(), iface.clone(), None, stop.clone()));

    // Peers that the radio hears, and a Bluetooth wake-up when the person asks to look again.
    let mut ble_guard: Option<(bluez::Registration, Instant)> = None;
    let mut known_probed: HashMap<MacAddr, Instant> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_secs(3));

    loop {
        let manual_scan = tokio::select! {
            _ = stop.changed() => {
                browse_task.abort();
                return;
            }
            _ = state.scan_trigger.notified() => true,
            _ = tick.tick() => false,
        };

        if manual_scan {
            known_probed.clear();
            if let Some(reg) = bluez::wake_apple_peers().await {
                ble_guard = Some((reg, Instant::now() + Duration::from_secs(18)));
                {
                    state.lock().radio.scanning_ble = true;
                }
                state.broadcast_state();
            }
        }

        if let Some((_, until)) = &ble_guard
            && Instant::now() >= *until
        {
            ble_guard = None;
            {
                state.lock().radio.scanning_ble = false;
            }
            state.broadcast_state();
        }

        let peers_raw = radio.peers().await.unwrap_or_default();
        let active_macs: HashSet<MacAddr> = peers_raw
            .iter()
            .filter_map(|p| p.get("mac")?.downcast_ref::<String>().ok()?.parse().ok())
            .collect();

        // Refresh last_seen for already-identified peers whose AWDL MAC is still heard!
        {
            let mut s = state.lock();
            for p in s.peers.values_mut() {
                if p.transport == "airdrop"
                    && let Some(mac_str) = &p.airdrop_mac
                    && let Ok(mac) = mac_str.parse::<MacAddr>()
                    && active_macs.contains(&mac)
                {
                    p.last_seen = Instant::now();
                    p.last_seen_ms = now_ms();
                }
            }
        }

        let re_probe_interval = if ble_guard.is_some() {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(8)
        };

        for mac in active_macs {
            if let Some(last) = known_probed.get(&mac)
                && last.elapsed() < re_probe_interval
            {
                continue;
            }
            known_probed.insert(mac, Instant::now());
            let addr = SocketAddrV6::new(mac.link_local(), AIRDROP_PORT, 0, iface.index);
            let s_clone = sender.clone();
            let st_c = state.clone();
            let mac_str = mac.to_string();
            tokio::spawn(async move {
                if let Ok(Ok(Some(rx))) =
                    tokio::time::timeout(Duration::from_millis(2400), s_clone.discover(addr)).await
                {
                    upsert_airdrop_peer(
                        &st_c,
                        addr,
                        Some(mac_str),
                        rx.computer_name,
                        rx.model_name.unwrap_or_default(),
                        RECEIVER_FLAGS | SUPPORTS_DVZIP,
                    );
                }
            });
        }

        state.broadcast_state();
    }
}
