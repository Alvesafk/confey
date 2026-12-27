// SPDX-License-Identifier: GPL-3.0-or-later

//! One-time secret that authorises a new phone to pair.

use core::fmt;

use crate::Error;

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
}
