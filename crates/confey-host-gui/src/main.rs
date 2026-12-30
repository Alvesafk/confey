// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(windows, windows_subsystem = "windows")]

use slint::ComponentHandle;

#[allow(dead_code)]
mod state;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    MainWindow::new()?.run()
}
