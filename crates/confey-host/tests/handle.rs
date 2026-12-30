// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use confey_host::service::{HostEvent, Options};
use confey_host::{BackendError, HostHandle, InputBackend, StartError, Store};
use confey_net::{Client, Identity, PairingInvite};
use confey_proto::{InputPacket, PadState};

struct NoPad;

impl InputBackend for NoPad {
    fn plug_in(&mut self) -> Result<(), BackendError> {
        Ok(())
    }
    fn unplug(&mut self) {}
    fn submit(&mut self, _: &PadState) -> Result<(), BackendError> {
        Ok(())
    }
}

fn options() -> Options {
    Options {
        bind: ([127, 0, 0, 1], 0).into(),
        name: "confey-handle-test".into(),
    }
}

fn start(dir: &std::path::Path) -> (HostHandle, Receiver<HostEvent>) {
    let (tx, rx) = mpsc::channel();
    let host = HostHandle::start(
        Arc::new(Store::open(dir).unwrap()),
        options(),
        || Ok(NoPad),
        move |event| {
            let _ = tx.send(event);
        },
    )
    .unwrap();
    (host, rx)
}

fn next(events: &Receiver<HostEvent>) -> HostEvent {
    events.recv_timeout(Duration::from_secs(3)).unwrap()
}

#[test]
fn a_phone_pairs_with_the_offer_and_can_be_unpaired() {
    let dir = tempfile::tempdir().unwrap();
    let (host, events) = start(dir.path());
    assert!(matches!(next(&events), HostEvent::Ready { .. }));

    let offer = host.start_pairing().unwrap();
    let invite = PairingInvite::from_uri(&offer.uri).unwrap();
    assert_eq!(invite.host, host.key());

    let phone = Identity::generate().unwrap();
    let mut client = Client::pair(&phone, &host.key(), &invite.token, host.addr()).unwrap();
    assert_eq!(next(&events), HostEvent::Paired(phone.public()));
    let packet = InputPacket {
        seq: 0,
        timestamp_us: 0,
        pad_id: 0,
        state: PadState::default(),
    };
    client.send(&packet.encode()).unwrap();
    assert_eq!(next(&events), HostEvent::Connected(phone.public()));

    assert!(host.unpair(&phone.public()).unwrap());
    assert_eq!(next(&events), HostEvent::Disconnected);
    assert!(
        Store::open(dir.path())
            .unwrap()
            .paired()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_cancelled_offer_cannot_pair() {
    let dir = tempfile::tempdir().unwrap();
    let (host, _events) = start(dir.path());
    let offer = host.start_pairing().unwrap();
    host.cancel_pairing();
    let invite = PairingInvite::from_uri(&offer.uri).unwrap();
    let phone = Identity::generate().unwrap();
    assert!(Client::pair(&phone, &host.key(), &invite.token, host.addr()).is_err());
}

#[test]
fn a_missing_driver_is_reported_instead_of_starting() {
    let dir = tempfile::tempdir().unwrap();
    let result = HostHandle::start(
        Arc::new(Store::open(dir.path()).unwrap()),
        options(),
        || Err::<NoPad, _>(BackendError::Driver("driver not installed".into())),
        |_| {},
    );
    assert!(matches!(result, Err(StartError::Backend(_))));
}
