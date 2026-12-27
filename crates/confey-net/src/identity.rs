// SPDX-License-Identifier: GPL-3.0-or-later

//! Long-term device identity: an X25519 key pair.

use core::fmt;

use crate::{Error, NOISE_PARAMS};

pub const KEY_LEN: usize = 32;

/// A device's public key. Peers pin it after pairing.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey(pub [u8; KEY_LEN]);

impl PublicKey {
    pub fn from_slice(bytes: &[u8]) -> Result<Self, Error> {
        let key = <[u8; KEY_LEN]>::try_from(bytes).map_err(|_| Error::InvalidKey)?;
        Ok(Self(key))
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn from_hex(text: &str) -> Result<Self, Error> {
        if text.len() != KEY_LEN * 2 || !text.is_ascii() {
            return Err(Error::InvalidKey);
        }
        let mut key = [0; KEY_LEN];
        for (byte, pair) in key.iter_mut().zip(text.as_bytes().chunks(2)) {
            let pair = core::str::from_utf8(pair).map_err(|_| Error::InvalidKey)?;
            *byte = u8::from_str_radix(pair, 16).map_err(|_| Error::InvalidKey)?;
        }
        Ok(Self(key))
    }

    /// Short, human-comparable form of the key, shown during pairing.
    pub fn fingerprint(&self) -> String {
        self.0[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", self.fingerprint())
    }
}

/// A device's key pair. Never log or commit the private half.
#[derive(Clone)]
pub struct Identity {
    private: [u8; KEY_LEN],
    public: PublicKey,
}

impl Identity {
    pub fn generate() -> Result<Self, Error> {
        let keypair = snow::Builder::new(NOISE_PARAMS.parse()?).generate_keypair()?;
        Self::from_parts(&keypair.private, &keypair.public)
    }

    /// Rebuilds an identity previously stored with [`Identity::private_bytes`]
    /// and [`Identity::public`].
    pub fn from_parts(private: &[u8], public: &[u8]) -> Result<Self, Error> {
        let private = <[u8; KEY_LEN]>::try_from(private).map_err(|_| Error::InvalidKey)?;
        Ok(Self {
            private,
            public: PublicKey::from_slice(public)?,
        })
    }

    pub fn public(&self) -> PublicKey {
        self.public
    }

    pub fn private_bytes(&self) -> &[u8; KEY_LEN] {
        &self.private
    }

    /// Hex form of the private key, for the owner's key file only.
    pub fn private_hex(&self) -> String {
        PublicKey(self.private).to_hex()
    }

    /// Rebuilds an identity from the hex forms of both keys.
    pub fn from_hex(private: &str, public: &str) -> Result<Self, Error> {
        Self::from_parts(
            &PublicKey::from_hex(private)?.0,
            &PublicKey::from_hex(public)?.0,
        )
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_identities_differ() {
        let a = Identity::generate().unwrap();
        let b = Identity::generate().unwrap();
        assert_ne!(a.public(), b.public());
    }

    #[test]
    fn round_trips_through_stored_bytes() {
        let original = Identity::generate().unwrap();
        let restored =
            Identity::from_parts(original.private_bytes(), &original.public().0).unwrap();
        assert_eq!(restored.public(), original.public());
    }

    #[test]
    fn hex_form_restores_the_identity() {
        let original = Identity::generate().unwrap();
        let restored =
            Identity::from_hex(&original.private_hex(), &original.public().to_hex()).unwrap();
        assert_eq!(restored.private_bytes(), original.private_bytes());
        assert_eq!(restored.public(), original.public());
    }

    #[test]
    fn rejects_wrong_length_keys() {
        assert!(matches!(
            Identity::from_parts(&[0; 31], &[0; 32]),
            Err(Error::InvalidKey)
        ));
        assert!(matches!(
            PublicKey::from_slice(&[0; 33]),
            Err(Error::InvalidKey)
        ));
    }

    #[test]
    fn debug_output_hides_private_key() {
        let identity = Identity::generate().unwrap();
        let shown = format!("{identity:?}");
        assert!(!shown.contains(&format!("{:?}", identity.private_bytes())));
        assert!(shown.contains("public"));
    }

    #[test]
    fn hex_round_trips() {
        let key = Identity::generate().unwrap().public();
        assert_eq!(PublicKey::from_hex(&key.to_hex()).unwrap(), key);
    }

    #[test]
    fn hex_rejects_bad_input() {
        assert!(PublicKey::from_hex("abcd").is_err());
        assert!(PublicKey::from_hex(&"zz".repeat(KEY_LEN)).is_err());
        assert!(PublicKey::from_hex(&"é".repeat(KEY_LEN)).is_err());
    }

    #[test]
    fn fingerprint_is_sixteen_hex_chars() {
        let key = PublicKey([0xab; KEY_LEN]);
        assert_eq!(key.fingerprint(), "abababababababab");
    }
}
