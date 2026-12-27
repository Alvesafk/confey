// SPDX-License-Identifier: GPL-3.0-or-later

//! Noise handshake and datagram encryption.
//!
//! UDP may drop or reorder packets, so each datagram carries its own nonce
//! and the receiver only accepts nonces newer than the last one it saw.

use snow::{Builder, HandshakeState, StatelessTransportState};

use crate::identity::{Identity, PublicKey};
use crate::{Error, NOISE_PARAMS};

const MAX_MESSAGE: usize = 65535;
const NONCE_LEN: usize = 8;
const TAG_LEN: usize = 16;

/// Initiator (phone) side of the handshake, waiting for the host's reply.
pub struct PendingInitiator {
    state: HandshakeState,
    host: PublicKey,
}

/// Starts a handshake towards a host whose public key is already known.
/// Returns the pending state and the first message to send.
///
/// Both sides must use the same `prologue` or the handshake fails. Pairing
/// puts its one-time token there; normal connections pass an empty slice.
pub fn initiate(
    local: &Identity,
    host: &PublicKey,
    prologue: &[u8],
) -> Result<(PendingInitiator, Vec<u8>), Error> {
    let mut state = Builder::new(NOISE_PARAMS.parse()?)
        .local_private_key(local.private_bytes())?
        .remote_public_key(&host.0)?
        .prologue(prologue)?
        .build_initiator()?;
    let mut message = vec![0; MAX_MESSAGE];
    let len = state.write_message(&[], &mut message)?;
    message.truncate(len);
    Ok((PendingInitiator { state, host: *host }, message))
}

impl PendingInitiator {
    pub fn finish(mut self, reply: &[u8]) -> Result<Session, Error> {
        let mut payload = [0; MAX_MESSAGE];
        self.state.read_message(reply, &mut payload)?;
        Session::from_handshake(self.state, self.host)
    }
}

/// Handles the first handshake message on the host. Returns the reply to
/// send back and the session. The caller must check [`Session::peer`]
/// against its list of paired devices before trusting the session.
pub fn accept(
    local: &Identity,
    first_message: &[u8],
    prologue: &[u8],
) -> Result<(Vec<u8>, Session), Error> {
    let mut state = Builder::new(NOISE_PARAMS.parse()?)
        .local_private_key(local.private_bytes())?
        .prologue(prologue)?
        .build_responder()?;
    let mut payload = [0; MAX_MESSAGE];
    state.read_message(first_message, &mut payload)?;
    let mut reply = vec![0; MAX_MESSAGE];
    let len = state.write_message(&[], &mut reply)?;
    reply.truncate(len);
    let peer = PublicKey::from_slice(state.get_remote_static().ok_or(Error::InvalidKey)?)?;
    Ok((reply, Session::from_handshake(state, peer)?))
}

/// An established encrypted channel.
pub struct Session {
    transport: StatelessTransportState,
    peer: PublicKey,
    next_nonce: u64,
    last_received: Option<u64>,
}

impl Session {
    fn from_handshake(state: HandshakeState, peer: PublicKey) -> Result<Self, Error> {
        Ok(Self {
            transport: state.into_stateless_transport_mode()?,
            peer,
            next_nonce: 0,
            last_received: None,
        })
    }

    /// Public key of the device on the other end.
    pub fn peer(&self) -> PublicKey {
        self.peer
    }

    /// Encrypts `plaintext` into a datagram: 8-byte nonce followed by ciphertext.
    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, Error> {
        let nonce = self.next_nonce;
        let mut out = vec![0; NONCE_LEN + plaintext.len() + TAG_LEN];
        out[..NONCE_LEN].copy_from_slice(&nonce.to_le_bytes());
        self.transport
            .write_message(nonce, plaintext, &mut out[NONCE_LEN..])?;
        self.next_nonce += 1;
        Ok(out)
    }

    /// Decrypts a datagram. Replayed, reordered and forged datagrams are rejected.
    pub fn open(&mut self, datagram: &[u8]) -> Result<Vec<u8>, Error> {
        if datagram.len() < NONCE_LEN + TAG_LEN {
            return Err(Error::Malformed);
        }
        let (nonce_bytes, ciphertext) = datagram.split_at(NONCE_LEN);
        let nonce = u64::from_le_bytes(nonce_bytes.try_into().expect("split at NONCE_LEN"));
        if self.last_received.is_some_and(|last| nonce <= last) {
            return Err(Error::Replay);
        }
        let mut plaintext = vec![0; ciphertext.len()];
        let len = self
            .transport
            .read_message(nonce, ciphertext, &mut plaintext)?;
        plaintext.truncate(len);
        self.last_received = Some(nonce);
        Ok(plaintext)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected() -> (Session, Session, Identity, Identity) {
        let phone = Identity::generate().unwrap();
        let host = Identity::generate().unwrap();
        let (pending, first) = initiate(&phone, &host.public(), b"").unwrap();
        let (reply, host_session) = accept(&host, &first, b"").unwrap();
        let phone_session = pending.finish(&reply).unwrap();
        (phone_session, host_session, phone, host)
    }

    #[test]
    fn peers_learn_each_others_keys() {
        let (phone_session, host_session, phone, host) = connected();
        assert_eq!(host_session.peer(), phone.public());
        assert_eq!(phone_session.peer(), host.public());
    }

    #[test]
    fn messages_flow_both_ways() {
        let (mut phone, mut host, ..) = connected();
        let datagram = phone.seal(b"press A").unwrap();
        assert_eq!(host.open(&datagram).unwrap(), b"press A");
        let datagram = host.seal(b"rumble").unwrap();
        assert_eq!(phone.open(&datagram).unwrap(), b"rumble");
    }

    #[test]
    fn rejects_replayed_datagram() {
        let (mut phone, mut host, ..) = connected();
        let datagram = phone.seal(b"x").unwrap();
        host.open(&datagram).unwrap();
        assert!(matches!(host.open(&datagram), Err(Error::Replay)));
    }

    #[test]
    fn rejects_reordered_datagram_but_accepts_gaps() {
        let (mut phone, mut host, ..) = connected();
        let first = phone.seal(b"1").unwrap();
        let _lost = phone.seal(b"2").unwrap();
        let third = phone.seal(b"3").unwrap();
        host.open(&third).unwrap();
        assert!(matches!(host.open(&first), Err(Error::Replay)));
    }

    #[test]
    fn rejects_tampered_datagram() {
        let (mut phone, mut host, ..) = connected();
        let mut datagram = phone.seal(b"press A").unwrap();
        *datagram.last_mut().unwrap() ^= 1;
        assert!(matches!(host.open(&datagram), Err(Error::Noise(_))));
    }

    #[test]
    fn forged_datagram_does_not_burn_a_nonce() {
        let (mut phone, mut host, ..) = connected();
        let good = phone.seal(b"ok").unwrap();
        let mut forged = good.clone();
        *forged.last_mut().unwrap() ^= 1;
        assert!(host.open(&forged).is_err());
        assert_eq!(host.open(&good).unwrap(), b"ok");
    }

    #[test]
    fn rejects_short_datagram() {
        let (_, mut host, ..) = connected();
        assert!(matches!(host.open(&[0; 5]), Err(Error::Malformed)));
    }

    #[test]
    fn handshake_requires_matching_prologue() {
        let phone = Identity::generate().unwrap();
        let host = Identity::generate().unwrap();
        let (pending, first) = initiate(&phone, &host.public(), b"token-a").unwrap();
        assert!(accept(&host, &first, b"token-b").is_err());
        assert!(accept(&host, &first, b"").is_err());
        let (reply, _) = accept(&host, &first, b"token-a").unwrap();
        assert!(pending.finish(&reply).is_ok());
    }

    #[test]
    fn unrelated_key_cannot_complete_handshake() {
        let phone = Identity::generate().unwrap();
        let host = Identity::generate().unwrap();
        let wrong = Identity::generate().unwrap();
        let (_, first) = initiate(&phone, &wrong.public(), b"").unwrap();
        assert!(accept(&host, &first, b"").is_err());
    }
}
