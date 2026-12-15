//! Finds Hue bridges on the local network: they announce `_hue._tcp.local.` over
//! mDNS, with their bridge id in the TXT record.
//!
//! What mDNS says is only a hint: anyone on the network can announce a bridge. The
//! caller confirms each one by asking it (`hue::probe`), and the certificate check
//! proves its id.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent};

/// The service Hue bridges announce.
pub const SERVICE: &str = "_hue._tcp.local.";

/// How long a search usually lasts: bridges answer within a second or two.
pub const WINDOW: Duration = Duration::from_secs(4);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// mDNS cannot run here (no network interface, the port refused, ...).
    #[error("network search unavailable: {0}")]
    Mdns(#[from] mdns_sd::Error),
}

/// A bridge announced on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The bridge id it announces (16 lowercase hexadecimal digits), when it does.
    pub id: Option<String>,
    /// Its instance name ("Hue Bridge - 1A2B3C").
    pub name: String,
    /// The address to reach it at, for `hue`: an IP address, with the port when it is
    /// not 443.
    pub address: String,
}

/// Listens for bridges during `window`, then returns them, one per bridge (or per
/// address, for one that announces no id), in a stable order.
/// Blocking: run it on a thread of its own.
pub fn browse(window: Duration) -> Result<Vec<Found>, Error> {
    browse_until(window, |_| false)
}

/// [`browse`], stopping as soon as `enough` accepts a bridge found: to find a known
/// bridge again by its id.
pub fn browse_until(
    window: Duration,
    enough: impl Fn(&Found) -> bool,
) -> Result<Vec<Found>, Error> {
    let daemon = ServiceDaemon::new()?;
    let events = daemon.browse(SERVICE)?;
    let deadline = Instant::now() + window;
    let mut found = BTreeMap::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let Ok(event) = events.recv_timeout(left) else {
            break;
        };
        if let ServiceEvent::ServiceResolved(service) = event {
            let addresses = service
                .get_addresses()
                .iter()
                .map(|a| a.to_ip_addr())
                .collect();
            let bridge = describe(
                &mdns_sd::instance_name_unescaped(service.get_fullname()),
                service.get_property_val_str("bridgeid"),
                addresses,
                service.port,
            );
            if let Some(bridge) = bridge {
                let stop = enough(&bridge);
                found.insert(
                    bridge.id.clone().unwrap_or_else(|| bridge.address.clone()),
                    bridge,
                );
                if stop {
                    break;
                }
            }
        }
    }
    let _ = daemon.shutdown();
    Ok(found.into_values().collect())
}

/// A bridge from what it announced: its instance name (without the service type), the
/// `bridgeid` TXT entry, its addresses and port. None without a usable address.
pub fn describe(
    instance: &str,
    bridge_id: Option<&str>,
    addresses: Vec<IpAddr>,
    port: u16,
) -> Option<Found> {
    // IPv4 first: it is what the user sees in their router; then a global IPv6, never
    // a link-local one (it needs an interface scope).
    let ip = addresses
        .iter()
        .copied()
        .filter(|ip| match ip {
            IpAddr::V4(v4) => !v4.is_unspecified() && !v4.is_loopback(),
            IpAddr::V6(v6) => {
                !v6.is_unspecified() && !v6.is_loopback() && !v6.is_unicast_link_local()
            }
        })
        .min_by_key(|ip| (ip.is_ipv6(), *ip))?;
    let host = match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    };
    let address = if port == 443 || port == 0 {
        host
    } else {
        format!("{host}:{port}")
    };
    let id = bridge_id
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let name = instance
        .strip_suffix(&format!(".{SERVICE}"))
        .unwrap_or(instance)
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    Some(Found { id, name, address })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ips(list: &[&str]) -> Vec<IpAddr> {
        list.iter().map(|s| s.parse().unwrap()).collect()
    }

    #[test]
    fn an_announced_bridge() {
        let f = describe(
            "Hue Bridge - 00C0DE._hue._tcp.local.",
            Some("001788FFFE00C0DE"),
            ips(&["fe80::1", "192.168.1.20"]),
            443,
        )
        .unwrap();
        assert_eq!(f.id.as_deref(), Some("001788fffe00c0de"));
        assert_eq!(f.name, "Hue Bridge - 00C0DE");
        assert_eq!(f.address, "192.168.1.20");
    }

    #[test]
    fn ipv6_and_other_ports() {
        let f = describe("x", None, ips(&["fe80::1", "2001:db8::5"]), 8443).unwrap();
        assert_eq!(f.address, "[2001:db8::5]:8443");
        assert_eq!(f.id, None);
    }

    #[test]
    fn unusable_announcements() {
        assert_eq!(
            describe("x", None, ips(&["fe80::1", "127.0.0.1"]), 443),
            None
        );
        let f = describe("x", Some("not-an-id"), ips(&["10.0.0.2"]), 443).unwrap();
        assert_eq!(f.id, None);
    }
}
