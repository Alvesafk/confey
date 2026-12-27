// SPDX-License-Identifier: GPL-3.0-or-later

//! LAN discovery over mDNS / DNS-SD.
//!
//! The advertisement only carries the host's key fingerprint. The phone checks
//! it against the full key it learned from the pairing QR code, so mDNS spoofing
//! cannot redirect a paired phone to a different machine.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::Error;
use crate::identity::PublicKey;

pub const SERVICE_TYPE: &str = "_confey._udp.local.";
const FINGERPRINT_KEY: &str = "fp";

/// Keeps the host advertised on the network until dropped.
pub struct Advertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Advertiser {
    /// `name` is the human-readable instance name shown on the phone.
    pub fn start(name: &str, port: u16, host_key: &PublicKey) -> Result<Self, Error> {
        let daemon = ServiceDaemon::new()?;
        let host_name = format!("{}.local.", sanitize_hostname(name));
        let properties = [(FINGERPRINT_KEY, host_key.fingerprint())];
        let info = ServiceInfo::new(SERVICE_TYPE, name, &host_name, "", port, &properties[..])?
            .enable_addr_auto();
        let fullname = info.get_fullname().to_string();
        daemon.register(info)?;
        Ok(Self { daemon, fullname })
    }
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredHost {
    pub name: String,
    pub addrs: Vec<SocketAddr>,
    pub fingerprint: String,
}

/// Collects hosts that answer within `wait`.
pub fn browse(wait: Duration) -> Result<Vec<DiscoveredHost>, Error> {
    let daemon = ServiceDaemon::new()?;
    let receiver = daemon.browse(SERVICE_TYPE)?;
    let deadline = Instant::now() + wait;
    let mut found = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Ok(event) = receiver.recv_timeout(left) else {
            break;
        };
        if let ServiceEvent::ServiceResolved(service) = event {
            let port = service.get_port();
            let mut addrs: Vec<SocketAddr> = service
                .get_addresses_v4()
                .into_iter()
                .map(|ip| SocketAddr::from((ip, port)))
                .collect();
            addrs.sort();
            found.push(DiscoveredHost {
                name: mdns_sd::instance_name_unescaped(service.get_fullname()),
                addrs,
                fingerprint: service
                    .get_property_val_str(FINGERPRINT_KEY)
                    .unwrap_or_default()
                    .to_string(),
            });
        }
    }
    let _ = daemon.shutdown();
    Ok(found)
}

fn sanitize_hostname(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if cleaned.is_empty() {
        "confey".into()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostnames_are_dns_safe() {
        assert_eq!(sanitize_hostname("Miguel's PC"), "Miguel-s-PC");
        assert_eq!(sanitize_hostname(""), "confey");
    }
}
