// SPDX-License-Identifier: GPL-3.0-or-later

include!("../../build-support/windows_resources.rs");

fn main() {
    embed_windows_resources();
    let config = slint_build::CompilerConfiguration::new().with_style("material".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("failed to compile the UI");
}
