//! Announces this computer through Bonjour, the only way an iPhone app may look for it.
//! Computers find each other by broadcast (see `lan_engine`) and need none of this.

use mdns_sd::{IfKind, ServiceDaemon, ServiceInfo};

use crate::lan_engine::discovery_port;
use crate::net;
use crate::state::{SharedState, own_kind};

pub const SERVICE: &str = "_beam3._tcp.local.";

pub struct Advert {
    daemon: Option<ServiceDaemon>,
    /// The name and port now announced, and under which full name.
    current: Option<(String, u16)>,
    full_name: String,
}

/// One entry of a Bonjour record holds 255 bytes, together with its key.
fn short(name: &str) -> &str {
    let mut end = name.len().min(200);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

impl Default for Advert {
    fn default() -> Self {
        Self::new()
    }
}

impl Advert {
    pub fn new() -> Self {
        let daemon = ServiceDaemon::new()
            .inspect_err(|e| tracing::warn!("iPhones won't find this computer: {e}"))
            .ok();
        if let Some(d) = &daemon {
            let _ = d.disable_interface(IfKind::IPv6);
            for name in net::virtual_interfaces() {
                let _ = d.disable_interface(IfKind::Name(name));
            }
        }
        Self {
            daemon,
            current: None,
            full_name: String::new(),
        }
    }

    /// Call often: it only acts when the name, the port or the visibility changed.
    pub fn update(&mut self, state: &SharedState, port: u16) {
        let Some(daemon) = &self.daemon else { return };
        let (id, name) = {
            let s = state.lock();
            (s.my_id.clone(), s.device_name.clone())
        };
        let wanted = (port != 0).then(|| (name.clone(), port));
        if wanted == self.current {
            return;
        }
        if port == 0 {
            let _ = daemon.unregister(&self.full_name);
            self.current = None;
            return;
        }
        let short_id = &id[..16];
        let udp = discovery_port().to_string();
        let info = ServiceInfo::new(
            SERVICE,
            short_id,
            &format!("beam-{short_id}.local."),
            "",
            port,
            &[
                ("id", id.as_str()),
                ("name", short(&name)),
                ("kind", own_kind()),
                ("udp", &udp),
            ][..],
        );
        match info.map(ServiceInfo::enable_addr_auto) {
            Ok(info) => {
                self.full_name = info.get_fullname().to_string();
                if let Err(e) = daemon.register(info) {
                    tracing::warn!("cannot announce to iPhones: {e}");
                }
                self.current = wanted;
            }
            Err(e) => tracing::warn!("cannot announce to iPhones: {e}"),
        }
    }

    pub fn stop(&mut self) {
        if let Some(d) = self.daemon.take() {
            if self.current.is_some()
                && let Ok(done) = d.unregister(&self.full_name)
            {
                let _ = done.recv_timeout(std::time::Duration::from_millis(200));
            }
            let _ = d.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_between_letters() {
        assert_eq!(short("Beam"), "Beam");
        let long = "ש".repeat(150);
        assert_eq!(short(&long).chars().count(), 100);
        assert!(short(&format!("a{long}")).len() <= 200);
    }
}
