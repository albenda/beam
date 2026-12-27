//! Cross-platform AirDrop handle stub for Windows and macOS, where only computer-to-computer and QR transfers run.

use std::path::PathBuf;

use crate::state::{PeerEndpoint, SharedState};

#[derive(Clone)]
pub struct AirDropHandle;

impl AirDropHandle {
    pub fn mock(_state: SharedState) -> Self {
        Self
    }

    pub fn start(state: SharedState, _shutdown: tokio::sync::watch::Receiver<bool>) -> Self {
        {
            let mut s = state.lock();
            s.radio.state = "lan_ready".into();
            s.radio.interface = "lan".into();
            s.radio.detail = "Ready on the local network".into();
        }
        state.broadcast_state();
        Self
    }

    pub async fn send_to_peer(
        &self,
        _peer: PeerEndpoint,
        _paths: Vec<PathBuf>,
        _urls: Vec<String>,
    ) -> Result<(), String> {
        Err("airdrop_not_ready".into())
    }
}
