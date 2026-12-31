// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod autostart;
mod single_instance;
mod state;
mod ui;

use std::time::Duration;

use app::{App, request_show, with_app};
use single_instance::Claim;
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};

slint::include_modules!();

/// Passed by the autostart entry so the window stays in the tray at sign-in.
const MINIMIZED_FLAG: &str = "--minimized";

fn started_minimized() -> bool {
    std::env::args().any(|arg| arg == MINIMIZED_FLAG)
}

fn main() -> Result<(), slint::PlatformError> {
    #[cfg(feature = "skia")]
    slint::BackendSelector::new()
        .renderer_name("skia".into())
        .select()?;
    let _guard = match single_instance::claim(single_instance::default_addr(), request_show) {
        Claim::AlreadyRunning => return Ok(()),
        Claim::First(guard) => Some(guard),
        Claim::Unguarded => None,
    };
    let screen = ui::Screen::new()?;
    let tray = Tray::new()?;
    let window = &screen.window;

    window.on_retry(|| with_app(App::start));
    window.on_pair(|| with_app(App::pair));
    window.on_cancel_pairing(|| with_app(App::cancel_pairing));
    window.on_rename(|index, text| with_app(|app| app.rename(index as usize, text.as_str())));
    window.on_unpair(|index| with_app(|app| app.unpair(index as usize)));
    window.on_autostart_toggled(|enabled| with_app(|app| app.set_autostart(enabled)));
    window
        .window()
        .on_close_requested(|| CloseRequestResponse::HideWindow);
    let weak = window.as_weak();
    window.on_close_window(move || {
        if let Some(window) = weak.upgrade() {
            let _ = window.hide();
        }
    });

    tray.on_show_window(|| with_app(App::show_window));
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), || {
        with_app(App::tick);
    });

    if !started_minimized() {
        window.show()?;
    }
    app::install(screen);
    with_app(App::start);
    with_app(App::load_autostart);
    let result = slint::run_event_loop_until_quit();
    drop(timer);
    app::uninstall();
    result
}
