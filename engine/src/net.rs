//! Picks the address other devices can reach, also with no internet, a VPN or Docker.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

pub fn is_virtual(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "docker",
        "br-",
        "veth",
        "virbr",
        "vmnet",
        "vboxnet",
        "tun",
        "tap",
        "utun",
        "wg",
        "tailscale",
        "zt",
        "awdl",
        "llw",
        "bridge",
        "vethernet",
        "hyper-v",
        "vmware",
        "virtualbox",
        "wsl",
        "ppp",
        "ipsec",
    ]
    .iter()
    .any(|p| n.starts_with(p) || (p.len() > 4 && n.contains(p)))
}

/// Lower is better. `None` for an address nobody else can reach.
fn rank(name: &str, ip: Ipv4Addr, is_default_route: bool) -> Option<u8> {
    if ip.is_loopback() || ip.is_unspecified() {
        return None;
    }
    let mut score = 0;
    if is_virtual(name) {
        score += 4;
    }
    if ip.is_link_local() || !ip.is_private() {
        score += 2;
    }
    if !is_default_route {
        score += 1;
    }
    Some(score)
}

fn default_route_ip() -> Option<Ipv4Addr> {
    // Connecting a UDP socket sends nothing; it only asks the system for its route.
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:9").ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(_) => None,
    }
}

pub fn lan_ip() -> String {
    let default = default_route_ip();
    let best = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) => {
                rank(&i.name, a.ip, Some(a.ip) == default).map(|r| (r, a.ip))
            }
            if_addrs::IfAddr::V6(_) => None,
        })
        .min();
    best.map(|(_, ip)| ip)
        .or(default)
        .unwrap_or(Ipv4Addr::LOCALHOST)
        .to_string()
}

/// Networks that exist only inside this computer, or that lead elsewhere.
pub fn virtual_interfaces() -> Vec<String> {
    let mut names: Vec<String> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.name)
        .collect();
    names.sort();
    names.dedup();
    names.retain(|n| is_virtual(n));
    names
}

/// Every network's own broadcast address, so that a computer on both cable and Wi-Fi is
/// found on both. The general one goes out through a single network only.
pub fn broadcast_targets() -> Vec<Ipv4Addr> {
    let mut out = vec![Ipv4Addr::BROADCAST];
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        if let if_addrs::IfAddr::V4(a) = i.addr
            && !a.ip.is_loopback()
            && let Some(b) = a.broadcast
            && !out.contains(&b)
        {
            out.push(b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_network_beats_vpn_and_docker() {
        let home = rank("en0", Ipv4Addr::new(192, 168, 1, 5), false).unwrap();
        let vpn = rank("utun4", Ipv4Addr::new(10, 8, 0, 2), true).unwrap();
        let docker = rank("docker0", Ipv4Addr::new(172, 17, 0, 1), false).unwrap();
        assert!(home < vpn && home < docker);
        assert!(rank("lo", Ipv4Addr::LOCALHOST, true).is_none());
        assert!(!is_virtual("wlan0") && !is_virtual("Ethernet") && !is_virtual("enp3s0"));
    }
}
