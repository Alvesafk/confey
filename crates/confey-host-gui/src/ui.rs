// SPDX-License-Identifier: GPL-3.0-or-later

//! The only place that turns a [`HostView`] into Slint properties.

use std::cell::RefCell;
use std::rc::Rc;

use qrcode::{Color, QrCode};
use slint::{Image, Model, PlatformError, Rgba8Pixel, SharedPixelBuffer};
use slint::{SharedString, VecModel};

use crate::state::{HostView, OfferStatus, Status, display_name};
use crate::{DeviceRow, MainWindow, OfferKind, StatusKind};

const QR_SCALE: usize = 6;
const QR_QUIET_ZONE: usize = 3;

pub struct Screen {
    pub window: MainWindow,
    devices: Rc<VecModel<DeviceRow>>,
    log: Rc<VecModel<SharedString>>,
    qr_uri: RefCell<Option<String>>,
}

impl Screen {
    pub fn new() -> Result<Self, PlatformError> {
        let window = MainWindow::new()?;
        let devices = Rc::new(VecModel::default());
        let log = Rc::new(VecModel::default());
        window.set_devices(devices.clone().into());
        window.set_log(log.clone().into());
        Ok(Self {
            window,
            devices,
            log,
            qr_uri: RefCell::new(None),
        })
    }

    pub fn show(&self, view: &HostView) {
        let (kind, title, detail) = status_text(&view.status);
        self.window.set_status_kind(kind);
        self.window.set_status_title(title.into());
        self.window.set_status_detail(detail.into());
        self.window.set_connected_name(
            view.connected
                .as_ref()
                .map_or_else(String::new, |key| view.name_of(key))
                .into(),
        );
        self.show_offer(view);
        self.window.set_autostart(view.autostart);
        set_if_changed(
            &self.devices,
            view.devices
                .iter()
                .map(|device| DeviceRow {
                    name: display_name(device).into(),
                    nickname: device.name.clone().unwrap_or_default().into(),
                    connected: view.connected.as_ref() == Some(&device.key),
                })
                .collect(),
        );
        set_if_changed(
            &self.log,
            view.log.iter().map(|line| line.as_str().into()).collect(),
        );
    }

    fn show_offer(&self, view: &HostView) {
        let (kind, countdown) = match view.offer_status() {
            OfferStatus::None => (OfferKind::None, String::new()),
            OfferStatus::Expired => (OfferKind::Expired, String::new()),
            OfferStatus::Active { seconds_left } => (
                OfferKind::Active,
                format!("{}:{:02}", seconds_left / 60, seconds_left % 60),
            ),
        };
        self.window.set_offer_kind(kind);
        self.window.set_countdown(countdown.into());
        let uri = view
            .offer
            .as_ref()
            .filter(|_| kind == OfferKind::Active)
            .map(|offer| offer.uri.as_str());
        let mut shown = self.qr_uri.borrow_mut();
        if shown.as_deref() != uri {
            self.window
                .set_qr(uri.and_then(render_qr).unwrap_or_default());
            *shown = uri.map(str::to_owned);
        }
    }
}

fn status_text(status: &Status) -> (StatusKind, String, String) {
    match status {
        Status::Starting => (StatusKind::Starting, "Starting…".into(), String::new()),
        Status::Running { port } => (
            StatusKind::Running,
            "Running".into(),
            format!("Listening for phones on port {port}."),
        ),
        Status::DriverMissing { message } => (
            StatusKind::DriverMissing,
            "Virtual gamepad driver not found".into(),
            message.clone(),
        ),
        Status::Failed { message } => (
            StatusKind::Failed,
            "Could not start".into(),
            message.clone(),
        ),
    }
}

fn set_if_changed<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() != rows.len() {
        model.set_vec(rows);
        return;
    }
    // Updating in place keeps each row's own state, such as a half-typed nickname.
    for (index, row) in rows.into_iter().enumerate() {
        if model.row_data(index).as_ref() != Some(&row) {
            model.set_row_data(index, row);
        }
    }
}

fn render_qr(uri: &str) -> Option<Image> {
    let code = QrCode::new(uri.as_bytes()).ok()?;
    let width = code.width();
    let side = (width + QR_QUIET_ZONE * 2) * QR_SCALE;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(side as u32, side as u32);
    for (index, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let module_x = (index % side) / QR_SCALE;
        let module_y = (index / side) / QR_SCALE;
        let inside = |m: usize| (QR_QUIET_ZONE..width + QR_QUIET_ZONE).contains(&m);
        let dark = inside(module_x)
            && inside(module_y)
            && code[(module_x - QR_QUIET_ZONE, module_y - QR_QUIET_ZONE)] == Color::Dark;
        let value = if dark { 0 } else { 255 };
        *pixel = Rgba8Pixel::new(value, value, value, 255);
    }
    Some(Image::from_rgba8(buffer))
}
