// SPDX-License-Identifier: GPL-3.0-or-later

//! Owns the host and the view on the UI thread and routes every change through the reducer.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use confey_host::network::default_name;
use confey_host::service::{HostEvent, Options};
use confey_host::{BackendError, HostHandle, InputBackend, Store};
use slint::ComponentHandle;

use crate::autostart;
use crate::state::{HostView, Input, StartFailure};
use crate::ui::Screen;

const PORT: u16 = 47890;

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

pub struct App {
    screen: Screen,
    view: RefCell<HostView>,
    host: RefCell<Option<HostHandle>>,
}

/// Runs `f` with the app. Must be called on the UI thread. Does nothing once the app is gone.
pub fn with_app(f: impl FnOnce(&App)) {
    if let Some(app) = APP.with(|slot| slot.borrow().clone()) {
        f(&app);
    }
}

/// Queues `f` for the UI thread, for callers on other threads.
pub fn on_ui(f: impl FnOnce(&App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with_app(f));
}

/// Brings the window back from the tray or from behind other windows, from any thread.
pub fn request_show() {
    on_ui(App::show_window);
}

pub fn install(screen: Screen) {
    let app = Rc::new(App {
        screen,
        view: RefCell::new(HostView::new(Instant::now())),
        host: RefCell::new(None),
    });
    APP.with(|slot| *slot.borrow_mut() = Some(app));
}

pub fn uninstall() {
    if let Some(app) = APP.with(|slot| slot.borrow_mut().take()) {
        app.shutdown();
    }
}

#[cfg(windows)]
fn make_backend() -> Result<impl InputBackend, BackendError> {
    confey_host::vigem::ViGEmBackend::connect()
}

#[cfg(not(windows))]
fn make_backend() -> Result<impl InputBackend, BackendError> {
    Ok(confey_host::logging::LogBackend)
}

impl App {
    pub fn render(&self) {
        self.screen.show(&self.view.borrow());
    }

    fn apply(&self, input: Input) {
        self.view.borrow_mut().apply(input);
        self.render();
    }

    fn warn(&self, text: String) {
        self.apply(Input::Host(HostEvent::Warning(text)));
    }

    pub fn show_window(&self) {
        let window = self.screen.window.window();
        window.set_minimized(false);
        let _ = self.screen.window.show();
    }

    pub fn tick(&self) {
        self.apply(Input::Tick(Instant::now()));
    }

    pub fn start(&self) {
        if let Some(old) = self.host.take() {
            old.stop();
        }
        self.apply(Input::Starting);
        let store = match open_store() {
            Ok(store) => store,
            Err(message) => return self.apply(Input::StartFailed(StartFailure::Other(message))),
        };
        let options = Options {
            bind: ([0, 0, 0, 0], PORT).into(),
            name: default_name(),
        };
        std::thread::spawn(move || {
            let result = HostHandle::start(store, options, make_backend, |event| {
                on_ui(move |app| app.host_event(event));
            })
            .map_err(|err| StartFailure::from(&err));
            on_ui(move |app| app.started(result));
        });
    }

    fn started(&self, result: Result<HostHandle, StartFailure>) {
        match result {
            Ok(host) => {
                *self.host.borrow_mut() = Some(host);
                self.reload_devices();
            }
            Err(failure) => self.apply(Input::StartFailed(failure)),
        }
    }

    fn host_event(&self, event: HostEvent) {
        let paired = matches!(event, HostEvent::Paired(_));
        self.apply(Input::Host(event));
        if paired {
            self.reload_devices();
        }
    }

    pub fn pair(&self) {
        let offer = self.host.borrow().as_ref().map(HostHandle::start_pairing);
        match offer {
            Some(Ok(offer)) => self.apply(Input::PairingOffered(offer)),
            Some(Err(err)) => self.warn(format!("Could not start pairing: {err}")),
            None => {}
        }
    }

    pub fn cancel_pairing(&self) {
        if let Some(host) = self.host.borrow().as_ref() {
            host.cancel_pairing();
        }
        self.apply(Input::PairingCancelled);
    }

    pub fn rename(&self, index: usize, text: &str) {
        let Some(key) = self.device_key(index) else {
            return;
        };
        let nickname = Some(text.trim()).filter(|text| !text.is_empty());
        let result = self
            .host
            .borrow()
            .as_ref()
            .map(|host| host.rename(&key, nickname.map(str::to_owned)));
        if let Some(Err(err)) = result {
            self.warn(format!("Could not rename the phone: {err}"));
        }
        self.reload_devices();
    }

    pub fn unpair(&self, index: usize) {
        let Some(key) = self.device_key(index) else {
            return;
        };
        let result = self.host.borrow().as_ref().map(|host| host.unpair(&key));
        if let Some(Err(err)) = result {
            self.warn(format!("Could not unpair the phone: {err}"));
        }
        self.reload_devices();
    }

    pub fn load_autostart(&self) {
        match autostart::is_enabled() {
            Ok(enabled) => self.apply(Input::AutostartChanged(enabled)),
            Err(err) => self.warn(format!(
                "Could not read the Start with Windows setting: {err}"
            )),
        }
    }

    pub fn set_autostart(&self, enabled: bool) {
        match autostart::set_enabled(enabled) {
            Ok(()) => self.apply(Input::AutostartChanged(enabled)),
            Err(err) => {
                let word = if enabled { "on" } else { "off" };
                self.warn(format!("Could not turn Start with Windows {word}: {err}"));
            }
        }
    }

    pub fn shutdown(&self) {
        if let Some(host) = self.host.take() {
            host.stop();
        }
    }

    fn device_key(&self, index: usize) -> Option<confey_net::PublicKey> {
        self.view
            .borrow()
            .devices
            .get(index)
            .map(|device| device.key)
    }

    fn reload_devices(&self) {
        let devices = self.host.borrow().as_ref().map(HostHandle::devices);
        match devices {
            Some(Ok(devices)) => self.apply(Input::DevicesLoaded(devices)),
            Some(Err(err)) => self.warn(format!("Could not read the paired phones: {err}")),
            None => {}
        }
    }
}

fn open_store() -> Result<Arc<Store>, String> {
    let dir = Store::default_dir().ok_or("Could not find a folder to keep confey's data.")?;
    Store::open(dir)
        .map(Arc::new)
        .map_err(|err| format!("Could not open confey's data folder: {err}"))
}
