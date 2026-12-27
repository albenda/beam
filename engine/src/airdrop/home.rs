//! AirDrop over the ordinary network, by cable or Wi-Fi.
//!
//! A Mac looks for AirDrop there once its owner turns that on, in Beam for Mac or with
//! `defaults write com.apple.NetworkBrowser BrowseAllInterfaces -bool true`. An iPhone has no
//! such setting.

use std::time::Duration;

use tokio::sync::watch;

use super::{Interface, browse, run_receiver_manager};
use crate::net;
use crate::state::SharedState;

struct Running {
    iface: Interface,
    stop: watch::Sender<bool>,
}

/// Opens AirDrop on every real network, and follows changes: a new Wi-Fi, a cable pulled out.
pub async fn run(state: SharedState, mut shutdown: watch::Receiver<bool>) {
    let mut running: Vec<Running> = Vec::new();
    loop {
        let now: Vec<Interface> = Interface::all()
            .into_iter()
            .filter(|i| !net::is_virtual(&i.name) && !i.name.starts_with("lo"))
            .collect();
        running.retain(|r| {
            let stays = now.contains(&r.iface);
            if !stays {
                let _ = r.stop.send(true);
            }
            stays
        });
        for iface in now {
            if running.iter().any(|r| r.iface == iface) {
                continue;
            }
            let (stop, stopped) = watch::channel(false);
            tokio::spawn(run_receiver_manager(
                state.clone(),
                iface.clone(),
                None,
                stopped.clone(),
            ));
            tokio::spawn(browse(
                state.clone(),
                iface.clone(),
                Some(Duration::from_secs(15)),
                stopped,
            ));
            running.push(Running { iface, stop });
        }
        tokio::select! {
            _ = shutdown.changed() => {
                for r in &running {
                    let _ = r.stop.send(true);
                }
                return;
            }
            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
        }
    }
}
