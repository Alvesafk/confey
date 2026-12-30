// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod state;
mod ui;

use std::time::Duration;

use app::{App, with_app};
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let screen = ui::Screen::new()?;
    let tray = Tray::new()?;
    let window = &screen.window;

    window.on_retry(|| with_app(App::start));
    window.on_pair(|| with_app(App::pair));
    window.on_cancel_pairing(|| with_app(App::cancel_pairing));
    window.on_rename(|index, text| with_app(|app| app.rename(index as usize, text.as_str())));
    window.on_unpair(|index| with_app(|app| app.unpair(index as usize)));
    window
        .window()
        .on_close_requested(|| CloseRequestResponse::HideWindow);
    let weak = window.as_weak();
    window.on_close_window(move || {
        if let Some(window) = weak.upgrade() {
            let _ = window.hide();
        }
    });

    let weak = window.as_weak();
    tray.on_show_window(move || {
        if let Some(window) = weak.upgrade() {
            let _ = window.show();
        }
    });
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), || {
        with_app(App::tick);
    });

    window.show()?;
    app::install(screen);
    with_app(App::start);
    let result = slint::run_event_loop_until_quit();
    drop(timer);
    app::uninstall();
    result
}
