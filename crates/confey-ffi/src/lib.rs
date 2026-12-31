// SPDX-License-Identifier: GPL-3.0-or-later

//! Kotlin-facing API of the phone client.
//!
//! Every call that touches the network blocks, so the app must call it off the main thread.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use confey_client::{ClientError, ConfeyClient, Connection, Link};
use confey_net::PublicKey;
use confey_proto::{Buttons, PadState, Stick};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum ConfeyError {
    #[error("this QR code is not a confey pairing invite")]
    InvalidInvite,
    #[error("the invite has no address for the PC")]
    NoAddress,
    #[error("could not reach the PC; check that both are on the same Wi-Fi")]
    Unreachable,
    #[error("the connection is closed")]
    Closed,
    #[error("{0}")]
    Other(String),
}

impl From<ClientError> for ConfeyError {
    fn from(err: ClientError) -> Self {
        match err {
            ClientError::InvalidInvite => Self::InvalidInvite,
            ClientError::NoAddress => Self::NoAddress,
            ClientError::Unreachable => Self::Unreachable,
            ClientError::Closed => Self::Closed,
            other => Self::Other(other.to_string()),
        }
    }
}

/// A PC found on the network.
#[derive(uniffi::Record)]
pub struct DiscoveredPc {
    pub name: String,
    /// `ip:port` strings.
    pub addrs: Vec<String>,
    pub fingerprint: String,
    pub paired: bool,
}

/// A PC this phone has paired with.
#[derive(uniffi::Record)]
pub struct SavedPc {
    pub key_hex: String,
    pub name: String,
    pub last_addr: Option<String>,
}

/// Full state of the virtual gamepad. `buttons` uses the Xbox 360 bit layout.
#[derive(uniffi::Record)]
pub struct GamepadState {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
}

impl From<GamepadState> for PadState {
    fn from(state: GamepadState) -> Self {
        Self {
            buttons: Buttons(state.buttons),
            left_trigger: state.left_trigger,
            right_trigger: state.right_trigger,
            left_stick: Stick {
                x: state.left_stick_x,
                y: state.left_stick_y,
            },
            right_stick: Stick {
                x: state.right_stick_x,
                y: state.right_stick_y,
            },
        }
    }
}

/// Whether the pad currently reaches the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LinkState {
    Connected,
    /// The PC stopped answering; input is kept and the link retries on its own.
    Reconnecting,
    /// Reconnecting gave up or the connection was closed.
    Lost,
}

impl From<Link> for LinkState {
    fn from(link: Link) -> Self {
        match link {
            Link::Connected => Self::Connected,
            Link::Reconnecting => Self::Reconnecting,
            Link::Lost => Self::Lost,
        }
    }
}

#[derive(uniffi::Object)]
pub struct Confey {
    inner: ConfeyClient,
}

#[uniffi::export]
impl Confey {
    /// `data_dir` is the app's private storage directory.
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Result<Arc<Self>, ConfeyError> {
        Ok(Arc::new(Self {
            inner: ConfeyClient::new(PathBuf::from(data_dir))?,
        }))
    }

    pub fn discover(&self, wait_ms: u32) -> Result<Vec<DiscoveredPc>, ConfeyError> {
        let found = self.inner.discover(Duration::from_millis(wait_ms.into()))?;
        Ok(found
            .into_iter()
            .map(|pc| DiscoveredPc {
                name: pc.name,
                addrs: pc.addrs.iter().map(SocketAddr::to_string).collect(),
                fingerprint: pc.fingerprint,
                paired: pc.paired,
            })
            .collect())
    }

    pub fn saved_pcs(&self) -> Result<Vec<SavedPc>, ConfeyError> {
        Ok(self
            .inner
            .saved_hosts()?
            .into_iter()
            .map(|host| SavedPc {
                key_hex: host.key.to_hex(),
                name: host.name,
                last_addr: host.last_addr.map(|addr| addr.to_string()),
            })
            .collect())
    }

    /// Pairs with the PC that displayed `invite` as a QR code, then connects.
    pub fn pair(&self, invite: String, name: String) -> Result<Arc<PadConnection>, ConfeyError> {
        Ok(PadConnection::wrap(self.inner.pair(&invite, &name)?))
    }

    /// Connects to a saved PC, trying `addrs` (`ip:port`) in order.
    pub fn connect(
        &self,
        key_hex: String,
        addrs: Vec<String>,
    ) -> Result<Arc<PadConnection>, ConfeyError> {
        let key = parse_key(&key_hex)?;
        let addrs = parse_addrs(&addrs)?;
        Ok(PadConnection::wrap(self.inner.connect(&key, &addrs)?))
    }

    pub fn forget(&self, key_hex: String) -> Result<bool, ConfeyError> {
        Ok(self.inner.forget(&parse_key(&key_hex)?)?)
    }
}

#[derive(uniffi::Object)]
pub struct PadConnection {
    inner: Connection,
}

impl PadConnection {
    fn wrap(inner: Connection) -> Arc<Self> {
        Arc::new(Self { inner })
    }
}

#[uniffi::export]
impl PadConnection {
    pub fn set_state(&self, state: GamepadState) -> Result<(), ConfeyError> {
        Ok(self.inner.set_state(state.into())?)
    }

    pub fn link_state(&self) -> LinkState {
        self.inner.link().into()
    }

    /// Retries a lost link at once, e.g. when the phone's network comes back.
    pub fn nudge(&self) {
        self.inner.nudge();
    }

    /// Named `disconnect` because UniFFI already generates `close()` to free the object.
    pub fn disconnect(&self) {
        self.inner.close();
    }
}

fn parse_key(hex: &str) -> Result<PublicKey, ConfeyError> {
    PublicKey::from_hex(hex).map_err(|err| ConfeyError::Other(err.to_string()))
}

fn parse_addrs(addrs: &[String]) -> Result<Vec<SocketAddr>, ConfeyError> {
    addrs
        .iter()
        .map(|addr| {
            addr.parse()
                .map_err(|_| ConfeyError::Other(format!("invalid address: {addr}")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamepad_state_maps_every_field() {
        let pad: PadState = GamepadState {
            buttons: 0x1001,
            left_trigger: 1,
            right_trigger: 2,
            left_stick_x: -3,
            left_stick_y: 4,
            right_stick_x: 5,
            right_stick_y: -6,
        }
        .into();
        assert_eq!(pad.buttons, Buttons::A | Buttons::DPAD_UP);
        assert_eq!((pad.left_trigger, pad.right_trigger), (1, 2));
        assert_eq!(pad.left_stick, Stick { x: -3, y: 4 });
        assert_eq!(pad.right_stick, Stick { x: 5, y: -6 });
    }

    #[test]
    fn link_states_map_one_to_one() {
        assert_eq!(LinkState::from(Link::Connected), LinkState::Connected);
        assert_eq!(LinkState::from(Link::Reconnecting), LinkState::Reconnecting);
        assert_eq!(LinkState::from(Link::Lost), LinkState::Lost);
    }

    #[test]
    fn client_errors_keep_their_meaning() {
        assert!(matches!(
            ConfeyError::from(ClientError::InvalidInvite),
            ConfeyError::InvalidInvite
        ));
        assert!(matches!(
            ConfeyError::from(ClientError::Unreachable),
            ConfeyError::Unreachable
        ));
        assert!(matches!(
            ConfeyError::from(ClientError::Closed),
            ConfeyError::Closed
        ));
    }

    #[test]
    fn bad_keys_and_addresses_are_errors_not_panics() {
        assert!(parse_key("nothex").is_err());
        assert!(parse_addrs(&["not-an-address".into()]).is_err());
        assert_eq!(parse_addrs(&["10.0.0.2:4000".into()]).unwrap().len(), 1);
    }

    #[test]
    fn invalid_inputs_surface_as_typed_errors() {
        let dir = tempfile_dir();
        let confey = Confey::new(dir.clone()).unwrap();
        assert!(confey.saved_pcs().unwrap().is_empty());
        assert!(matches!(
            confey.pair("https://example.com".into(), "PC".into()),
            Err(ConfeyError::InvalidInvite)
        ));
        assert!(matches!(
            confey.connect("zz".into(), vec![]),
            Err(ConfeyError::Other(_))
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn tempfile_dir() -> String {
        let dir = std::env::temp_dir().join(format!("confey-ffi-test-{}", std::process::id()));
        dir.to_string_lossy().into_owned()
    }
}
