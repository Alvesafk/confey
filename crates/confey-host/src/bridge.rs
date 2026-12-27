// SPDX-License-Identifier: GPL-3.0-or-later

use confey_net::Event;
use confey_proto::{InputPacket, PadState, is_newer};

use crate::backend::{BackendError, InputBackend};

/// The only pad id used in v1: one phone drives one gamepad.
const PAD_ID: u8 = 0;

/// Applies network events to a virtual gamepad.
pub struct Bridge<B> {
    backend: B,
    last_seq: Option<u32>,
    plugged_in: bool,
}

impl<B: InputBackend> Bridge<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            last_seq: None,
            plugged_in: false,
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn handle(&mut self, event: Event) -> Result<(), BackendError> {
        match event {
            Event::Connected(_) => {
                self.last_seq = None;
                if !self.plugged_in {
                    self.backend.plug_in()?;
                    self.plugged_in = true;
                }
                Ok(())
            }
            Event::Data(bytes) => self.apply(&bytes),
            Event::Disconnected if !self.plugged_in => Ok(()),
            Event::Disconnected => {
                // Release everything first: the phone may have vanished with buttons held.
                let released = self.backend.submit(&PadState::default());
                self.backend.unplug();
                self.plugged_in = false;
                self.last_seq = None;
                released
            }
            Event::Rejected(_) | Event::Paired(_) => Ok(()),
        }
    }

    fn apply(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        let Ok(packet) = InputPacket::decode(bytes) else {
            return Ok(());
        };
        if packet.pad_id != PAD_ID || !self.plugged_in {
            return Ok(());
        }
        if self
            .last_seq
            .is_some_and(|last| !is_newer(packet.seq, last))
        {
            return Ok(());
        }
        self.last_seq = Some(packet.seq);
        self.backend.submit(&packet.state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use confey_net::Identity;
    use confey_proto::Buttons;

    #[derive(Default)]
    struct Recorder {
        plugged: bool,
        plug_ins: u32,
        submitted: Vec<PadState>,
    }

    impl InputBackend for Recorder {
        fn plug_in(&mut self) -> Result<(), BackendError> {
            self.plugged = true;
            self.plug_ins += 1;
            Ok(())
        }

        fn unplug(&mut self) {
            self.plugged = false;
        }

        fn submit(&mut self, state: &PadState) -> Result<(), BackendError> {
            if !self.plugged {
                return Err(BackendError::NotPluggedIn);
            }
            self.submitted.push(*state);
            Ok(())
        }
    }

    fn packet(seq: u32, buttons: Buttons) -> Event {
        let state = PadState {
            buttons,
            ..PadState::default()
        };
        Event::Data(
            InputPacket {
                seq,
                timestamp_us: 0,
                pad_id: PAD_ID,
                state,
            }
            .encode(),
        )
    }

    fn connected() -> Bridge<Recorder> {
        let mut bridge = Bridge::new(Recorder::default());
        let peer = Identity::generate().unwrap().public();
        bridge.handle(Event::Connected(peer)).unwrap();
        bridge
    }

    #[test]
    fn plugs_in_on_connect_and_applies_input() {
        let mut bridge = connected();
        assert!(bridge.backend().plugged);
        bridge.handle(packet(1, Buttons::A)).unwrap();
        assert_eq!(bridge.backend().submitted[0].buttons, Buttons::A);
    }

    #[test]
    fn drops_stale_and_duplicate_packets() {
        let mut bridge = connected();
        bridge.handle(packet(5, Buttons::A)).unwrap();
        bridge.handle(packet(4, Buttons::B)).unwrap();
        bridge.handle(packet(5, Buttons::B)).unwrap();
        bridge.handle(packet(6, Buttons::X)).unwrap();
        let pressed: Vec<_> = bridge
            .backend()
            .submitted
            .iter()
            .map(|s| s.buttons)
            .collect();
        assert_eq!(pressed, vec![Buttons::A, Buttons::X]);
    }

    #[test]
    fn disconnect_releases_buttons_then_unplugs() {
        let mut bridge = connected();
        bridge.handle(packet(1, Buttons::A)).unwrap();
        bridge.handle(Event::Disconnected).unwrap();
        assert_eq!(
            bridge.backend().submitted.last(),
            Some(&PadState::default())
        );
        assert!(!bridge.backend().plugged);
    }

    #[test]
    fn disconnect_without_a_connection_does_nothing() {
        let mut bridge = Bridge::new(Recorder::default());
        bridge.handle(Event::Disconnected).unwrap();
        assert!(bridge.backend().submitted.is_empty());
    }

    #[test]
    fn reconnect_accepts_a_restarted_sequence() {
        let mut bridge = connected();
        bridge.handle(packet(900, Buttons::A)).unwrap();
        bridge.handle(Event::Disconnected).unwrap();
        let peer = Identity::generate().unwrap().public();
        bridge.handle(Event::Connected(peer)).unwrap();
        bridge.handle(packet(0, Buttons::B)).unwrap();
        assert_eq!(
            bridge.backend().submitted.last().unwrap().buttons,
            Buttons::B
        );
        assert_eq!(bridge.backend().plug_ins, 2);
    }

    #[test]
    fn replacing_a_session_does_not_plug_in_twice() {
        let mut bridge = connected();
        let peer = Identity::generate().unwrap().public();
        bridge.handle(Event::Connected(peer)).unwrap();
        assert_eq!(bridge.backend().plug_ins, 1);
    }

    #[test]
    fn ignores_malformed_other_pads_and_input_before_connect() {
        let mut bridge = Bridge::new(Recorder::default());
        bridge.handle(packet(1, Buttons::A)).unwrap();
        let mut bridge = connected();
        bridge.handle(Event::Data(vec![0xff, 1, 2])).unwrap();
        let other_pad = InputPacket {
            seq: 1,
            timestamp_us: 0,
            pad_id: 1,
            state: PadState::default(),
        };
        bridge.handle(Event::Data(other_pad.encode())).unwrap();
        assert!(bridge.backend().submitted.is_empty());
    }

    #[test]
    fn rejected_devices_do_not_touch_the_pad() {
        let mut bridge = Bridge::new(Recorder::default());
        let peer = Identity::generate().unwrap().public();
        bridge.handle(Event::Rejected(peer)).unwrap();
        assert!(!bridge.backend().plugged);
    }
}
