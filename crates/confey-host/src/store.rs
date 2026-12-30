// SPDX-License-Identifier: GPL-3.0-or-later

//! Files that survive restarts: the host's identity and its paired devices.

use std::path::PathBuf;

use confey_net::keyfile::{self, parse, read_optional, serialize, write_atomic};
use confey_net::{Identity, PublicKey};
use serde::{Deserialize, Serialize};

pub use confey_net::keyfile::StoreError;

const PAIRED_FILE: &str = "paired.json";

/// A paired phone. The name is the nickname the user gave it, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub key: PublicKey,
    pub name: Option<String>,
}

/// Files written before nicknames existed list bare keys, so both shapes load.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum DeviceEntry {
    BareKey(String),
    Named { key: String, name: Option<String> },
}

#[derive(Default, Serialize, Deserialize)]
struct PairedFile {
    devices: Vec<DeviceEntry>,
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
        Ok(self
            .devices()?
            .into_iter()
            .map(|device| device.key)
            .collect())
    }

    pub fn devices(&self) -> Result<Vec<Device>, StoreError> {
        let path = self.dir.join(PAIRED_FILE);
        let Some(text) = read_optional(&path)? else {
            return Ok(Vec::new());
        };
        let file: PairedFile = parse(&path, &text)?;
        file.devices
            .into_iter()
            .map(|entry| {
                let (key, name) = match entry {
                    DeviceEntry::BareKey(key) => (key, None),
                    DeviceEntry::Named { key, name } => (key, name),
                };
                let key = PublicKey::from_hex(&key)
                    .map_err(|err| keyfile::corrupt(&path, err.to_string()))?;
                Ok(Device { key, name })
            })
            .collect()
    }

    pub fn add_paired(&self, key: &PublicKey) -> Result<(), StoreError> {
        let mut devices = self.devices()?;
        if !devices.iter().any(|device| device.key == *key) {
            devices.push(Device {
                key: *key,
                name: None,
            });
            self.save_paired(&devices)?;
        }
        Ok(())
    }

    /// Sets or clears the nickname. Returns whether the device is paired.
    pub fn rename(&self, key: &PublicKey, name: Option<String>) -> Result<bool, StoreError> {
        let mut devices = self.devices()?;
        let Some(device) = devices.iter_mut().find(|device| device.key == *key) else {
            return Ok(false);
        };
        device.name = name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        self.save_paired(&devices)?;
        Ok(true)
    }

    pub fn remove_paired(&self, key: &PublicKey) -> Result<bool, StoreError> {
        let mut devices = self.devices()?;
        let before = devices.len();
        devices.retain(|device| device.key != *key);
        let removed = devices.len() != before;
        if removed {
            self.save_paired(&devices)?;
        }
        Ok(removed)
    }

    fn save_paired(&self, devices: &[Device]) -> Result<(), StoreError> {
        let file = PairedFile {
            devices: devices
                .iter()
                .map(|device| DeviceEntry::Named {
                    key: device.key.to_hex(),
                    name: device.name.clone(),
                })
                .collect(),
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
    fn nicknames_persist_and_can_be_cleared() {
        let (_dir, store) = store();
        let (a, b) = (key(), key());
        store.add_paired(&a).unwrap();
        assert!(store.rename(&a, Some("  Miguel's phone ".into())).unwrap());
        assert!(!store.rename(&b, Some("ghost".into())).unwrap());
        assert_eq!(
            store.devices().unwrap(),
            vec![Device {
                key: a,
                name: Some("Miguel's phone".into())
            }]
        );
        assert!(store.rename(&a, Some("   ".into())).unwrap());
        assert_eq!(store.devices().unwrap()[0].name, None);
    }

    #[test]
    fn files_from_before_nicknames_still_load_and_are_upgraded_on_save() {
        let (dir, store) = store();
        let (a, b) = (key(), key());
        let path = dir.path().join("confey").join(PAIRED_FILE);
        std::fs::write(&path, format!(r#"{{"devices": ["{}"]}}"#, a.to_hex())).unwrap();
        assert_eq!(store.paired().unwrap(), vec![a]);
        store.add_paired(&b).unwrap();
        store.rename(&a, Some("old phone".into())).unwrap();
        let reopened = store.devices().unwrap();
        assert_eq!(reopened[0].name.as_deref(), Some("old phone"));
        assert_eq!(reopened[1].key, b);
        assert!(std::fs::read_to_string(&path).unwrap().contains("\"name\""));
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
