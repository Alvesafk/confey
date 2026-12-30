// SPDX-License-Identifier: GPL-3.0-or-later

//! PCs this phone has paired with, remembered between runs.

use std::net::SocketAddr;
use std::path::Path;

use confey_net::PublicKey;
use confey_net::keyfile::{self, parse, read_optional, serialize, write_atomic};
use serde::{Deserialize, Serialize};

use crate::ClientError;

const HOSTS_FILE: &str = "hosts.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedHost {
    pub key: PublicKey,
    pub name: String,
    /// Where the PC was last reached, to try first.
    pub last_addr: Option<SocketAddr>,
}

impl SavedHost {
    pub(crate) fn new(key: PublicKey, name: &str, addr: SocketAddr) -> Self {
        Self {
            key,
            name: name.to_owned(),
            last_addr: Some(addr),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct HostRecord {
    key: String,
    name: String,
    last_addr: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct HostsFile {
    hosts: Vec<HostRecord>,
}

pub(crate) fn load(dir: &Path) -> Result<Vec<SavedHost>, ClientError> {
    let path = dir.join(HOSTS_FILE);
    let Some(text) = read_optional(&path)? else {
        return Ok(Vec::new());
    };
    let file: HostsFile = parse(&path, &text)?;
    file.hosts
        .into_iter()
        .map(|record| {
            let corrupt = |reason: String| keyfile::corrupt(&path, reason);
            Ok(SavedHost {
                key: PublicKey::from_hex(&record.key).map_err(|err| corrupt(err.to_string()))?,
                name: record.name,
                last_addr: record
                    .last_addr
                    .map(|addr| {
                        addr.parse()
                            .map_err(|_| corrupt(format!("bad address {addr}")))
                    })
                    .transpose()?,
            })
        })
        .collect()
}

fn store(dir: &Path, hosts: &[SavedHost]) -> Result<(), ClientError> {
    let file = HostsFile {
        hosts: hosts
            .iter()
            .map(|host| HostRecord {
                key: host.key.to_hex(),
                name: host.name.clone(),
                last_addr: host.last_addr.map(|addr| addr.to_string()),
            })
            .collect(),
    };
    Ok(write_atomic(&dir.join(HOSTS_FILE), &serialize(&file))?)
}

/// Adds the host, or updates it if its key is already saved.
pub(crate) fn save(dir: &Path, host: SavedHost) -> Result<(), ClientError> {
    let mut hosts = load(dir)?;
    match hosts.iter_mut().find(|saved| saved.key == host.key) {
        Some(saved) => *saved = host,
        None => hosts.push(host),
    }
    store(dir, &hosts)
}

/// Records the address a saved host was just reached at.
pub(crate) fn touch(dir: &Path, key: &PublicKey, addr: SocketAddr) -> Result<(), ClientError> {
    let mut hosts = load(dir)?;
    if let Some(saved) = hosts.iter_mut().find(|saved| saved.key == *key) {
        saved.last_addr = Some(addr);
        store(dir, &hosts)?;
    }
    Ok(())
}

pub(crate) fn remove(dir: &Path, key: &PublicKey) -> Result<bool, ClientError> {
    let mut hosts = load(dir)?;
    let before = hosts.len();
    hosts.retain(|saved| saved.key != *key);
    let removed = hosts.len() != before;
    if removed {
        store(dir, &hosts)?;
    }
    Ok(removed)
}
