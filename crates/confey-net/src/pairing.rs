// SPDX-License-Identifier: GPL-3.0-or-later

//! One-time secret that authorises a new phone to pair.

use core::fmt;
use std::net::SocketAddr;

use crate::Error;
use crate::identity::PublicKey;

const INVITE_PREFIX: &str = "confey://pair?";

pub const TOKEN_LEN: usize = 32;

/// Shown to the user as a QR code on the PC. Whoever scans it can pair once.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingToken([u8; TOKEN_LEN]);

impl PairingToken {
    pub fn generate() -> Result<Self, Error> {
        let mut bytes = [0; TOKEN_LEN];
        getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; TOKEN_LEN] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn from_hex(text: &str) -> Result<Self, Error> {
        if text.len() != TOKEN_LEN * 2 || !text.is_ascii() {
            return Err(Error::InvalidToken);
        }
        let mut bytes = [0; TOKEN_LEN];
        for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
            let pair = core::str::from_utf8(pair).map_err(|_| Error::InvalidToken)?;
            *byte = u8::from_str_radix(pair, 16).map_err(|_| Error::InvalidToken)?;
        }
        Ok(Self(bytes))
    }
}

impl fmt::Debug for PairingToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingToken(..)")
    }
}

/// Everything a phone needs to pair, carried by the QR code shown on the PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingInvite {
    pub host: PublicKey,
    pub token: PairingToken,
    /// Addresses the host listens on, so the phone can connect without mDNS.
    pub addrs: Vec<SocketAddr>,
}

impl PairingInvite {
    pub fn to_uri(&self) -> String {
        let mut uri = format!(
            "{INVITE_PREFIX}k={}&t={}",
            self.host.to_hex(),
            self.token.to_hex()
        );
        for addr in &self.addrs {
            uri.push_str(&format!("&a={addr}"));
        }
        uri
    }

    pub fn from_uri(uri: &str) -> Result<Self, Error> {
        let query = uri
            .strip_prefix(INVITE_PREFIX)
            .ok_or(Error::InvalidInvite)?;
        let (mut host, mut token, mut addrs) = (None, None, Vec::new());
        for pair in query.split('&') {
            match pair.split_once('=') {
                Some(("k", value)) => host = Some(PublicKey::from_hex(value)?),
                Some(("t", value)) => token = Some(PairingToken::from_hex(value)?),
                Some(("a", value)) => addrs.push(value.parse().map_err(|_| Error::InvalidInvite)?),
                _ => return Err(Error::InvalidInvite),
            }
        }
        Ok(Self {
            host: host.ok_or(Error::InvalidInvite)?,
            token: token.ok_or(Error::InvalidInvite)?,
            addrs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random() {
        assert_ne!(
            PairingToken::generate().unwrap(),
            PairingToken::generate().unwrap()
        );
    }

    #[test]
    fn hex_round_trips() {
        let token = PairingToken::generate().unwrap();
        assert_eq!(PairingToken::from_hex(&token.to_hex()).unwrap(), token);
    }

    #[test]
    fn hex_rejects_bad_input() {
        assert!(PairingToken::from_hex("").is_err());
        assert!(PairingToken::from_hex(&"g".repeat(TOKEN_LEN * 2)).is_err());
    }

    #[test]
    fn debug_hides_the_secret() {
        let token = PairingToken::generate().unwrap();
        assert!(!format!("{token:?}").contains(&token.to_hex()));
    }

    fn sample_invite() -> PairingInvite {
        PairingInvite {
            host: crate::Identity::generate().unwrap().public(),
            token: PairingToken::generate().unwrap(),
            addrs: vec![
                "192.168.0.10:4000".parse().unwrap(),
                "[fe80::1]:4000".parse().unwrap(),
            ],
        }
    }

    #[test]
    fn invite_round_trips() {
        let invite = sample_invite();
        assert_eq!(PairingInvite::from_uri(&invite.to_uri()).unwrap(), invite);
    }

    #[test]
    fn invite_without_addresses_round_trips() {
        let invite = PairingInvite {
            addrs: Vec::new(),
            ..sample_invite()
        };
        assert_eq!(PairingInvite::from_uri(&invite.to_uri()).unwrap(), invite);
    }

    #[test]
    fn invite_rejects_bad_input() {
        let uri = sample_invite().to_uri();
        assert!(PairingInvite::from_uri("https://example.com").is_err());
        assert!(PairingInvite::from_uri("confey://pair?").is_err());
        assert!(PairingInvite::from_uri(&uri.replace("&t=", "&x=")).is_err());
        assert!(PairingInvite::from_uri(&format!("{uri}&a=not-an-address")).is_err());
        let without_token = uri
            .split('&')
            .filter(|part| !part.starts_with("t="))
            .collect::<Vec<_>>()
            .join("&");
        assert!(PairingInvite::from_uri(&without_token).is_err());
    }
}
