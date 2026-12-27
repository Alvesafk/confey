// SPDX-License-Identifier: GPL-3.0-or-later

//! One-byte frame tag in front of every UDP datagram.

pub const HANDSHAKE_INIT: u8 = 1;
pub const HANDSHAKE_REPLY: u8 = 2;
pub const DATA: u8 = 3;

pub fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + body.len());
    out.push(kind);
    out.extend_from_slice(body);
    out
}
