// SPDX-License-Identifier: GPL-3.0-or-later

//! Files that survive restarts: the host's identity and its paired devices.

use std::path::PathBuf;

use confey_net::keyfile::{self, parse, read_optional, serialize, write_atomic};
use confey_net::{Identity, PublicKey};
use serde::{Deserialize, Serialize};

pub use confey_net::keyfile::StoreError;

const PAIRED_FILE: &str = "paired.json";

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
        std::fs::create_dir_all(&dir).map_err(|source| keyfile::io_error(&dir, source))?;
        Ok(Self { dir })
    }

    /// Returns the stored identity, creating and saving one on first use.
    pub fn load_or_create_identity(&self) -> Result<Identity, StoreError> {
        keyfile::load_or_create_identity(&self.dir)
    }

    pub fn paired(&self) -> Result<Vec<PublicKey>, StoreError> {
        let path = self.dir.join(PAIRED_FILE);
        let Some(text) = read_optional(&path)? else {
            return Ok(Vec::new());
        };
        let file: PairedFile = parse(&path, &text)?;
        file.devices
            .iter()
            .map(|hex| {
                PublicKey::from_hex(hex).map_err(|err| keyfile::corrupt(&path, err.to_string()))
            })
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
}
