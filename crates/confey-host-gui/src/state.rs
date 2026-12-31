// SPDX-License-Identifier: GPL-3.0-or-later

//! What the window shows, as plain data that does not depend on Slint.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use confey_host::service::HostEvent;
use confey_host::{Device, PairingOffer, StartError};
use confey_net::PublicKey;

pub const LOG_CAP: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartFailure {
    DriverMissing(String),
    Other(String),
}

impl From<&StartError> for StartFailure {
    fn from(err: &StartError) -> Self {
        match err {
            StartError::Backend(err) => Self::DriverMissing(err.to_string()),
            other => Self::Other(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Starting,
    Running { port: u16 },
    DriverMissing { message: String },
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfferStatus {
    None,
    Active { seconds_left: u64 },
    Expired,
}

pub enum Input {
    Host(HostEvent),
    Starting,
    PairingOffered(PairingOffer),
    PairingCancelled,
    Tick(Instant),
    DevicesLoaded(Vec<Device>),
    StartFailed(StartFailure),
    AutostartChanged(bool),
}

pub struct HostView {
    pub status: Status,
    pub connected: Option<PublicKey>,
    pub devices: Vec<Device>,
    pub offer: Option<PairingOffer>,
    pub autostart: bool,
    /// Newest line first.
    pub log: VecDeque<String>,
    now: Instant,
}

pub fn display_name(device: &Device) -> String {
    device
        .name
        .clone()
        .unwrap_or_else(|| device.key.fingerprint())
}

impl HostView {
    pub fn new(now: Instant) -> Self {
        Self {
            status: Status::Starting,
            connected: None,
            devices: Vec::new(),
            offer: None,
            autostart: false,
            log: VecDeque::new(),
            now,
        }
    }

    pub fn apply(&mut self, input: Input) {
        match input {
            Input::Host(event) => self.apply_event(event),
            Input::Starting => {
                self.status = Status::Starting;
                self.connected = None;
                self.offer = None;
            }
            Input::PairingOffered(offer) => self.offer = Some(offer),
            Input::PairingCancelled => self.offer = None,
            Input::Tick(now) => self.now = now,
            Input::DevicesLoaded(devices) => self.devices = devices,
            Input::AutostartChanged(enabled) => self.autostart = enabled,
            Input::StartFailed(failure) => {
                self.status = match failure {
                    StartFailure::DriverMissing(message) => Status::DriverMissing { message },
                    StartFailure::Other(message) => Status::Failed { message },
                };
                self.connected = None;
                self.offer = None;
            }
        }
    }

    pub fn offer_status(&self) -> OfferStatus {
        match &self.offer {
            None => OfferStatus::None,
            Some(offer) => match offer.expires_at.checked_duration_since(self.now) {
                Some(left) if !left.is_zero() => OfferStatus::Active {
                    seconds_left: ceil_secs(left),
                },
                _ => OfferStatus::Expired,
            },
        }
    }

    pub fn name_of(&self, key: &PublicKey) -> String {
        self.devices
            .iter()
            .find(|device| &device.key == key)
            .map_or_else(|| key.fingerprint(), display_name)
    }

    fn apply_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::Ready { addr, .. } => {
                self.status = Status::Running { port: addr.port() };
            }
            HostEvent::Paired(key) => {
                self.offer = None;
                self.push_log(format!("Paired new phone {}", key.fingerprint()));
            }
            HostEvent::Connected(key) => {
                self.push_log(format!("{} connected", self.name_of(&key)));
                self.connected = Some(key);
            }
            HostEvent::Disconnected => {
                let line = match self.connected.take() {
                    Some(key) => format!("{} disconnected", self.name_of(&key)),
                    None => "Phone disconnected".to_owned(),
                };
                self.push_log(line);
            }
            HostEvent::Rejected(key) => {
                self.push_log(format!("Refused unpaired device {}", key.fingerprint()));
            }
            HostEvent::Warning(text) => self.push_log(text),
            HostEvent::Failed(message) => {
                self.push_log(format!("Host stopped: {message}"));
                self.status = Status::Failed { message };
                self.connected = None;
                self.offer = None;
            }
        }
    }

    fn push_log(&mut self, line: String) {
        self.log.push_front(line);
        self.log.truncate(LOG_CAP);
    }
}

fn ceil_secs(duration: Duration) -> u64 {
    duration.as_secs() + u64::from(duration.subsec_nanos() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use confey_host::BackendError;

    fn key(byte: u8) -> PublicKey {
        PublicKey([byte; 32])
    }

    fn device(byte: u8, name: Option<&str>) -> Device {
        Device {
            key: key(byte),
            name: name.map(str::to_owned),
        }
    }

    fn offer(now: Instant, secs: u64) -> PairingOffer {
        PairingOffer {
            uri: "confey://pair".into(),
            expires_at: now + Duration::from_secs(secs),
        }
    }

    fn ready(port: u16) -> HostEvent {
        HostEvent::Ready {
            addr: ([0, 0, 0, 0], port).into(),
            key: key(0),
        }
    }

    fn view() -> (HostView, Instant) {
        let now = Instant::now();
        (HostView::new(now), now)
    }

    #[test]
    fn starts_in_the_starting_state() {
        let (view, _) = view();
        assert_eq!(view.status, Status::Starting);
        assert_eq!(view.connected, None);
        assert_eq!(view.offer_status(), OfferStatus::None);
    }

    #[test]
    fn ready_reports_the_port() {
        let (mut view, _) = view();
        view.apply(Input::Host(ready(47890)));
        assert_eq!(view.status, Status::Running { port: 47890 });
    }

    #[test]
    fn missing_driver_is_told_apart_from_other_failures() {
        let driver = StartError::Backend(BackendError::Driver("no bus".into()));
        let stopped = StartError::Stopped;
        assert!(matches!(
            StartFailure::from(&driver),
            StartFailure::DriverMissing(text) if text.contains("no bus")
        ));
        assert!(matches!(
            StartFailure::from(&stopped),
            StartFailure::Other(_)
        ));
    }

    #[test]
    fn start_failure_sets_the_matching_status() {
        let (mut view, _) = view();
        view.apply(Input::StartFailed(StartFailure::DriverMissing("x".into())));
        assert_eq!(
            view.status,
            Status::DriverMissing {
                message: "x".into()
            }
        );
        view.apply(Input::StartFailed(StartFailure::Other("port busy".into())));
        assert_eq!(
            view.status,
            Status::Failed {
                message: "port busy".into()
            }
        );
    }

    #[test]
    fn retrying_goes_back_to_starting_and_keeps_devices() {
        let (mut view, _) = view();
        view.apply(Input::DevicesLoaded(vec![device(1, None)]));
        view.apply(Input::StartFailed(StartFailure::Other("x".into())));
        view.apply(Input::Starting);
        assert_eq!(view.status, Status::Starting);
        assert_eq!(view.devices.len(), 1);
    }

    #[test]
    fn connect_and_disconnect_track_the_phone() {
        let (mut view, _) = view();
        view.apply(Input::DevicesLoaded(vec![device(
            1,
            Some("Miguel's phone"),
        )]));
        view.apply(Input::Host(HostEvent::Connected(key(1))));
        assert_eq!(view.connected, Some(key(1)));
        view.apply(Input::Host(HostEvent::Disconnected));
        assert_eq!(view.connected, None);
        assert_eq!(view.log[1], "Miguel's phone connected");
        assert_eq!(view.log[0], "Miguel's phone disconnected");
    }

    #[test]
    fn disconnect_without_a_known_phone_still_logs() {
        let (mut view, _) = view();
        view.apply(Input::Host(HostEvent::Disconnected));
        assert_eq!(view.log[0], "Phone disconnected");
    }

    #[test]
    fn rejected_and_warning_are_logged_without_changing_state() {
        let (mut view, _) = view();
        view.apply(Input::Host(ready(1)));
        view.apply(Input::Host(HostEvent::Rejected(key(2))));
        view.apply(Input::Host(HostEvent::Warning("pad error".into())));
        assert_eq!(view.status, Status::Running { port: 1 });
        assert_eq!(view.log[0], "pad error");
        assert_eq!(
            view.log[1],
            format!("Refused unpaired device {}", key(2).fingerprint())
        );
    }

    #[test]
    fn host_failure_stops_everything() {
        let (mut view, now) = view();
        view.apply(Input::Host(HostEvent::Connected(key(1))));
        view.apply(Input::PairingOffered(offer(now, 300)));
        view.apply(Input::Host(HostEvent::Failed("socket closed".into())));
        assert_eq!(
            view.status,
            Status::Failed {
                message: "socket closed".into()
            }
        );
        assert_eq!(view.connected, None);
        assert_eq!(view.offer_status(), OfferStatus::None);
        assert!(view.log[0].contains("socket closed"));
    }

    #[test]
    fn offer_counts_down_and_rounds_up() {
        let (mut view, now) = view();
        view.apply(Input::PairingOffered(offer(now, 300)));
        assert_eq!(
            view.offer_status(),
            OfferStatus::Active { seconds_left: 300 }
        );
        view.apply(Input::Tick(now + Duration::from_millis(500)));
        assert_eq!(
            view.offer_status(),
            OfferStatus::Active { seconds_left: 300 }
        );
        view.apply(Input::Tick(now + Duration::from_millis(1500)));
        assert_eq!(
            view.offer_status(),
            OfferStatus::Active { seconds_left: 299 }
        );
    }

    #[test]
    fn offer_expires_on_tick_and_a_new_one_replaces_it() {
        let (mut view, now) = view();
        view.apply(Input::PairingOffered(offer(now, 5)));
        view.apply(Input::Tick(now + Duration::from_secs(5)));
        assert_eq!(view.offer_status(), OfferStatus::Expired);
        view.apply(Input::Tick(now + Duration::from_secs(60)));
        assert_eq!(view.offer_status(), OfferStatus::Expired);
        view.apply(Input::PairingOffered(offer(
            now + Duration::from_secs(60),
            300,
        )));
        assert_eq!(
            view.offer_status(),
            OfferStatus::Active { seconds_left: 300 }
        );
    }

    #[test]
    fn cancelling_clears_the_offer() {
        let (mut view, now) = view();
        view.apply(Input::PairingOffered(offer(now, 300)));
        view.apply(Input::PairingCancelled);
        assert_eq!(view.offer_status(), OfferStatus::None);
    }

    #[test]
    fn pairing_closes_the_offer() {
        let (mut view, now) = view();
        view.apply(Input::PairingOffered(offer(now, 300)));
        view.apply(Input::Host(HostEvent::Paired(key(3))));
        assert_eq!(view.offer_status(), OfferStatus::None);
        assert_eq!(
            view.log[0],
            format!("Paired new phone {}", key(3).fingerprint())
        );
    }

    #[test]
    fn log_keeps_the_newest_fifty_lines_newest_first() {
        let (mut view, _) = view();
        for n in 0..LOG_CAP + 10 {
            view.apply(Input::Host(HostEvent::Warning(format!("line {n}"))));
        }
        assert_eq!(view.log.len(), LOG_CAP);
        assert_eq!(view.log[0], format!("line {}", LOG_CAP + 9));
        assert_eq!(view.log[LOG_CAP - 1], "line 10");
    }

    #[test]
    fn autostart_starts_off_and_follows_the_registry() {
        let (mut view, _) = view();
        assert!(!view.autostart);
        view.apply(Input::AutostartChanged(true));
        assert!(view.autostart);
        view.apply(Input::AutostartChanged(false));
        assert!(!view.autostart);
    }

    #[test]
    fn autostart_survives_a_host_restart() {
        let (mut view, _) = view();
        view.apply(Input::AutostartChanged(true));
        view.apply(Input::StartFailed(StartFailure::Other("x".into())));
        view.apply(Input::Starting);
        view.apply(Input::Host(HostEvent::Failed("gone".into())));
        assert!(view.autostart);
    }

    #[test]
    fn display_name_prefers_the_nickname() {
        assert_eq!(display_name(&device(1, Some("Tablet"))), "Tablet");
        assert_eq!(display_name(&device(1, None)), key(1).fingerprint());
    }

    #[test]
    fn name_of_falls_back_to_the_fingerprint_for_unknown_keys() {
        let (mut view, _) = view();
        view.apply(Input::DevicesLoaded(vec![device(1, Some("Tablet"))]));
        assert_eq!(view.name_of(&key(1)), "Tablet");
        assert_eq!(view.name_of(&key(9)), key(9).fingerprint());
    }
}
