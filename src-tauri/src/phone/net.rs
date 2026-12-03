//! Which addresses the phone listener may use.
//!
//! Only private addresses: mesh VPN ranges (Tailscale's 100.64.0.0/10 and fd7a:115c:a1e0::/48),
//! RFC 1918 LAN ranges, IPv6 unique-local addresses, and loopback (for testing). Never the
//! unspecified address (all interfaces) and never a public address.

use serde::Serialize;
use std::net::IpAddr;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Iface {
    pub name: String,
    pub addr: String,
    /// "tailscale", "zerotier", "wireguard", "lan" or "loopback".
    pub kind: String,
}

pub fn allowed(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback() || v4.is_private() || (o[0] == 100 && (o[1] & 0xC0) == 64)
        }
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xFE00) == 0xFC00,
    }
}

pub fn kind(name: &str, ip: IpAddr) -> &'static str {
    let n = name.to_ascii_lowercase();
    let tailscale_v6 = matches!(ip, IpAddr::V6(v6) if v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0]);
    let cgnat = matches!(ip, IpAddr::V4(v4) if v4.octets()[0] == 100 && (v4.octets()[1] & 0xC0) == 64);
    if ip.is_loopback() {
        "loopback"
    } else if n.contains("tailscale") || tailscale_v6 || cgnat {
        "tailscale"
    } else if n.contains("zerotier") || n.starts_with("zt") {
        "zerotier"
    } else if n.contains("wireguard") || n.starts_with("wg") {
        "wireguard"
    } else {
        "lan"
    }
}

/// This machine's addresses the listener may use.
pub fn list() -> Vec<Iface> {
    let mut out: Vec<Iface> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| allowed(i.ip()))
        .map(|i| Iface { kind: kind(&i.name, i.ip()).into(), addr: i.ip().to_string(), name: i.name })
        .collect();
    // Mesh VPN first, loopback last.
    let rank = |k: &str| match k {
        "tailscale" | "zerotier" | "wireguard" => 0,
        "lan" => 1,
        _ => 2,
    };
    out.sort_by_key(|i| (rank(&i.kind), i.addr.clone()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn only_private_addresses_are_allowed() {
        for ok in ["100.101.102.103", "192.168.1.5", "10.0.0.2", "172.16.4.4", "127.0.0.1", "fd7a:115c:a1e0::1", "fd00::5", "::1"] {
            assert!(allowed(ip(ok)), "{ok}");
        }
        for bad in ["0.0.0.0", "::", "8.8.8.8", "100.128.0.1", "172.32.0.1", "2001:db8::1", "fe80::1"] {
            assert!(!allowed(ip(bad)), "{bad}");
        }
    }

    #[test]
    fn kinds() {
        assert_eq!(kind("Tailscale", ip("100.64.0.9")), "tailscale");
        assert_eq!(kind("eth0", ip("100.100.1.1")), "tailscale");
        assert_eq!(kind("ztabcdef", ip("10.147.17.3")), "zerotier");
        assert_eq!(kind("wg0", ip("10.8.0.2")), "wireguard");
        assert_eq!(kind("Wi-Fi", ip("192.168.1.9")), "lan");
        assert_eq!(kind("lo", ip("127.0.0.1")), "loopback");
    }
}
