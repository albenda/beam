//! Apple's own wireless link (AWDL) on Linux: the radio, which the owlyd service runs, and
//! the devices it hears.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddrV6;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use owly_airdrop::driver::sender::Sender;
use owly_airdrop::proto::mdns::{self, RECEIVER_FLAGS, SUPPORTS_DVZIP};
use owly_airdrop::proto::sender as tx_proto;
use owly_awdl::MacAddr;
use owly_radio::radio::Announce;
use owlyd::api::{self, LinkInfo, RadioProxy};

use super::{AIRDROP_PORT, Interface, bluez, browse, run_receiver_manager, service_id, upsert_airdrop_peer};
use crate::state::{SharedState, now_ms};

fn burst(announce: Option<Announce>) -> Option<mdns::Burst> {
    let a = announce?;
    Some(mdns::Burst {
        count: a.count,
        interval: a.interval,
        pause: a.pause,
    })
}

fn detect_wifi_info() -> (String, String) {
    let out = std::process::Command::new("iw")
        .arg("dev")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut ssid = String::new();
    let mut channel = String::new();
    for line in out.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("ssid ") {
            ssid = rest.trim().to_string();
        } else if let Some(rest) = t.strip_prefix("channel ") {
            channel = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
        }
    }
    (ssid, channel)
}

/// Keeps the AirDrop radio on for as long as Beam runs, and says in `state.radio` how it is.
pub struct Radio {
    pub state: SharedState,
    /// The radio's network interface, or 0 while it is off.
    pub index: Arc<AtomicU32>,
}

impl Radio {
    pub async fn keep_on(&self, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        loop {
            if *shutdown.borrow() {
                return;
            }
            let (ssid, channel) = detect_wifi_info();
            {
                let mut s = self.state.lock();
                s.radio.wifi_ssid = ssid.clone();
                s.radio.wifi_channel = channel.clone();
                if !channel.is_empty() && !matches!(channel.as_str(), "6" | "44" | "149") {
                    s.radio.state = "channel_warning".into();
                    s.radio.detail = format!(
                        "Wi-Fi is on channel {channel}; AirDrop needs 6, 44 or 149"
                    );
                } else {
                    s.radio.state = "starting".into();
                    s.radio.detail = "Starting the AirDrop radio…".into();
                }
            }
            self.state.broadcast_state();

            match self.run_session(&mut shutdown).await {
                Ok(()) => return,
                Err(err) => {
                    self.index.store(0, Ordering::Relaxed);
                    let (ssid, channel) = detect_wifi_info();
                    {
                        let mut s = self.state.lock();
                        s.radio.wifi_ssid = ssid;
                        s.radio.wifi_channel = channel.clone();
                        if !channel.is_empty() && !matches!(channel.as_str(), "6" | "44" | "149") {
                            s.radio.state = "channel_warning".into();
                            s.radio.detail = format!(
                                "Wi-Fi is on channel {channel}; AirDrop needs 6, 44 or 149"
                            );
                        } else {
                            s.radio.state = "offline".into();
                            s.radio.detail = format!("AirDrop is waiting for the radio ({err})");
                        }
                    }
                    self.state.broadcast_state();
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(4)) => {}
                        _ = shutdown.changed() => return,
                    }
                }
            }
        }
    }

    async fn run_session(
        &self,
        shutdown: &mut tokio::sync::watch::Receiver<bool>,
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
                LinkInfo::from_dict(&dict).ok_or_else(|| "owlyd sent no link details".to_string())?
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

        let (ssid, channel) = detect_wifi_info();
        {
            let mut s = self.state.lock();
            s.radio.state = "ready".into();
            s.radio.interface = iface.name.clone();
            s.radio.wifi_ssid = ssid;
            s.radio.wifi_channel = channel;
            s.radio.detail = "AirDrop is on".into();
        }
        self.state.broadcast_state();

        // Spawn continuous receiver + continuous discovery radar on this awdl0 session
        let (session_stop_tx, session_stop_rx) = tokio::sync::watch::channel(false);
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
    mut stop: tokio::sync::watch::Receiver<bool>,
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
