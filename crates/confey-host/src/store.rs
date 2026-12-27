// SPDX-License-Identifier: GPL-3.0-or-later

//! Files that survive restarts: the host's identity and its paired devices.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use confey_net::{Identity, PublicKey};
use serde::{Deserialize, Serialize};

const IDENTITY_FILE: &str = "identity.json";
const PAIRED_FILE: &str = "paired.json";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("storage i/o error at {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("corrupt file {path}: {reason}")]
    Corrupt { path: PathBuf, reason: String },
}

#[derive(Serialize, Deserialize)]
struct IdentityFile {
    private: String,
    public: String,
}

#[derive(Default, Serialize, Deserialize)]
struct PairedFile {
    devices: Vec<String>,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// Per-user data directory, e.g. `%APPDATA%\confey` on Windows.
    pub fn default_dir() -> Option<PathBuf> {
        directories::ProjectDirs::from("", "", "confey").map(|dirs| dirs.data_dir().to_path_buf())
    }

    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let dir = dir.into();
        fs::create_dir_all(&dir).map_err(|source| io_error(&dir, source))?;
        Ok(Self { dir })
    }

    /// Returns the stored identity, creating and saving one on first use.
    pub fn load_or_create_identity(&self) -> Result<Identity, StoreError> {
        let path = self.dir.join(IDENTITY_FILE);
        match read(&path)? {
            Some(text) => {
                let file: IdentityFile = parse(&path, &text)?;
                Identity::from_hex(&file.private, &file.public)
                    .map_err(|err| corrupt(&path, err.to_string()))
            }
            None => {
                let identity =
                    Identity::generate().map_err(|err| corrupt(&path, err.to_string()))?;
                let file = IdentityFile {
                    private: identity.private_hex(),
                    public: identity.public().to_hex(),
                };
                write_private(&path, &serialize(&file))?;
                Ok(identity)
            }
        }
    }

    pub fn paired(&self) -> Result<Vec<PublicKey>, StoreError> {
        let path = self.dir.join(PAIRED_FILE);
        let Some(text) = read(&path)? else {
            return Ok(Vec::new());
        };
        let file: PairedFile = parse(&path, &text)?;
        file.devices
            .iter()
            .map(|hex| PublicKey::from_hex(hex).map_err(|err| corrupt(&path, err.to_string())))
            .collect()
    }

    pub fn add_paired(&self, key: &PublicKey) -> Result<(), StoreError> {
        let mut devices = self.paired()?;
        if !devices.contains(key) {
            devices.push(*key);
            self.save_paired(&devices)?;
        }
        Ok(())
    }

    pub fn remove_paired(&self, key: &PublicKey) -> Result<bool, StoreError> {
        let mut devices = self.paired()?;
        let before = devices.len();
        devices.retain(|device| device != key);
        let removed = devices.len() != before;
        if removed {
            self.save_paired(&devices)?;
        }
        Ok(removed)
    }

    fn save_paired(&self, devices: &[PublicKey]) -> Result<(), StoreError> {
        let file = PairedFile {
            devices: devices.iter().map(PublicKey::to_hex).collect(),
        };
        write_atomic(&self.dir.join(PAIRED_FILE), &serialize(&file))
    }
}

fn serialize<T: Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).expect("plain structs serialize to JSON")
}

fn parse<T: for<'de> Deserialize<'de>>(path: &Path, text: &str) -> Result<T, StoreError> {
    serde_json::from_str(text).map_err(|err| corrupt(path, err.to_string()))
}

fn read(path: &Path) -> Result<Option<String>, StoreError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(io_error(path, source)),
    }
}

/// Writes through a temporary file so a crash never leaves a half-written file.
fn write_atomic(path: &Path, text: &str) -> Result<(), StoreError> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text).map_err(|source| io_error(&tmp, source))?;
    fs::rename(&tmp, path).map_err(|source| io_error(path, source))
}

fn write_private(path: &Path, text: &str) -> Result<(), StoreError> {
    write_atomic(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|source| io_error(path, source))?;
    }
    Ok(())
}

fn io_error(path: &Path, source: io::Error) -> StoreError {
    StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn corrupt(path: &Path, reason: String) -> StoreError {
    StoreError::Corrupt {
        path: path.to_path_buf(),
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("confey")).unwrap();
        (dir, store)
    }

    fn key() -> PublicKey {
        Identity::generate().unwrap().public()
    }

    #[test]
    fn identity_is_created_once_and_then_reused() {
        let (_dir, store) = store();
        let first = store.load_or_create_identity().unwrap();
        let second = store.load_or_create_identity().unwrap();
        assert_eq!(first.public(), second.public());
        assert_eq!(first.private_bytes(), second.private_bytes());
    }

    #[test]
    fn paired_devices_persist_without_duplicates() {
        let (_dir, store) = store();
        let (a, b) = (key(), key());
        assert!(store.paired().unwrap().is_empty());
        store.add_paired(&a).unwrap();
        store.add_paired(&b).unwrap();
        store.add_paired(&a).unwrap();
        assert_eq!(store.paired().unwrap(), vec![a, b]);
    }

    #[test]
    fn paired_devices_can_be_removed() {
        let (_dir, store) = store();
        let (a, b) = (key(), key());
        store.add_paired(&a).unwrap();
        store.add_paired(&b).unwrap();
        assert!(store.remove_paired(&a).unwrap());
        assert!(!store.remove_paired(&a).unwrap());
        assert_eq!(store.paired().unwrap(), vec![b]);
    }

    #[test]
    fn corrupt_files_are_reported_not_overwritten() {
        let (dir, store) = store();
        let path = dir.path().join("confey").join(IDENTITY_FILE);
        fs::write(&path, "not json").unwrap();
        assert!(matches!(
            store.load_or_create_identity(),
            Err(StoreError::Corrupt { .. })
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "not json");
    }

    #[test]
    fn data_survives_reopening_the_store() {
        let (dir, store) = store();
        let identity = store.load_or_create_identity().unwrap();
        let device = key();
        store.add_paired(&device).unwrap();
        let reopened = Store::open(dir.path().join("confey")).unwrap();
        assert_eq!(
            reopened.load_or_create_identity().unwrap().public(),
            identity.public()
        );
        assert_eq!(reopened.paired().unwrap(), vec![device]);
    }

    #[cfg(unix)]
    #[test]
    fn identity_file_is_private_to_the_owner() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, store) = store();
        store.load_or_create_identity().unwrap();
        let mode = fs::metadata(dir.path().join("confey").join(IDENTITY_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
