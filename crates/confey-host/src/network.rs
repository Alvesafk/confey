// SPDX-License-Identifier: GPL-3.0-or-later

//! What the host knows about its own machine on the network.

use std::net::{SocketAddr, UdpSocket};

/// The address other devices on the network can reach this PC at.
pub fn lan_addr(port: u16) -> Option<SocketAddr> {
    // Connecting a UDP socket sends nothing; it only makes the OS pick the outgoing interface.
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("192.0.2.1", 9)).ok()?;
    Some(SocketAddr::new(socket.local_addr().ok()?.ip(), port))
}

/// The PC's name as shown to phones.
pub fn default_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "confey-host".into())
}
