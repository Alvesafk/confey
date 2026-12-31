// SPDX-License-Identifier: GPL-3.0-or-later

//! The "Start with Windows" entry: one value under the per-user Run key.

use std::io;
use std::path::Path;

use crate::MINIMIZED_FLAG;

pub fn run_command(exe: &Path) -> String {
    format!("\"{}\" {MINIMIZED_FLAG}", exe.display())
}

pub fn is_enabled() -> io::Result<bool> {
    registry::exists()
}

pub fn set_enabled(enabled: bool) -> io::Result<()> {
    if enabled {
        let exe = std::env::current_exe()?;
        registry::write(&run_command(&exe))
    } else {
        registry::delete()
    }
}

#[cfg(windows)]
mod registry {
    use std::io;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_ANY, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "confey";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn check(status: WIN32_ERROR) -> io::Result<()> {
        match status {
            ERROR_SUCCESS => Ok(()),
            code => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }

    pub fn exists() -> io::Result<bool> {
        let (key, name) = (wide(RUN_KEY), wide(VALUE_NAME));
        // SAFETY: both strings are NUL-terminated and outlive the call, and the optional out
        // pointers are null.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_ANY,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        match status {
            ERROR_FILE_NOT_FOUND => Ok(false),
            other => check(other).map(|()| true),
        }
    }

    pub fn write(command: &str) -> io::Result<()> {
        let (key, name, data) = (wide(RUN_KEY), wide(VALUE_NAME), wide(command));
        let bytes = u32::try_from(data.len() * 2).map_err(io::Error::other)?;
        // SAFETY: the strings are NUL-terminated, and `data` is `bytes` long, terminator included.
        check(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                bytes,
            )
        })
    }

    pub fn delete() -> io::Result<()> {
        let (key, name) = (wide(RUN_KEY), wide(VALUE_NAME));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        match status {
            ERROR_FILE_NOT_FOUND => Ok(()),
            other => check(other),
        }
    }
}

#[cfg(not(windows))]
mod registry {
    use std::io;

    fn unsupported<T>() -> io::Result<T> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn exists() -> io::Result<bool> {
        unsupported()
    }

    pub fn write(_command: &str) -> io::Result<()> {
        unsupported()
    }

    pub fn delete() -> io::Result<()> {
        unsupported()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_the_path_and_appends_the_flag() {
        let command = run_command(Path::new(r"C:\Program Files\confey\confey-host-gui.exe"));
        assert_eq!(
            command,
            r#""C:\Program Files\confey\confey-host-gui.exe" --minimized"#
        );
    }

    #[test]
    fn quotes_paths_without_spaces_too() {
        let command = run_command(Path::new(r"C:\confey\confey-host-gui.exe"));
        assert_eq!(command, r#""C:\confey\confey-host-gui.exe" --minimized"#);
    }
}
