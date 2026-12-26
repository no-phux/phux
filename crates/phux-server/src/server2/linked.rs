//! Which host each linked computer is. A tile of another computer is stored
//! with that computer's host key, and a client reaches it by its name.
//!
//! It is learnt from the first answer on a way there, and kept in a file, so
//! that a tile finds its computer again after a restart.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use phux_core::block::HostKey;
use phux_protocol::v2::{self as wire, HostLine, Link};

use super::host::Server;
use crate::autosave::write_atomic;

const FILE: &str = "linked.json";

#[derive(Debug, Default)]
pub(super) struct Linked {
    file: PathBuf,
    hosts: BTreeMap<String, HostKey>,
}

impl Linked {
    pub(super) fn read(dir: &Path) -> Self {
        let file = dir.join(FILE);
        let hosts = std::fs::read(&file).map_or_else(
            |_| BTreeMap::new(),
            |bytes| {
                serde_json::from_slice(&bytes).unwrap_or_else(|why| {
                    // It is learnt anew with the next way to each.
                    tracing::warn!(file = %file.display(), %why, "can't be read");
                    BTreeMap::new()
                })
            },
        );
        Self { file, hosts }
    }
}

impl Server {
    /// Tell clients of the computers known from before.
    pub(super) fn list_linked(&mut self, linked: Linked) {
        self.linked = linked;
        let known: Vec<_> = self.linked.hosts.clone().into_iter().collect();
        for (computer, host) in known {
            self.tell_link(computer, host, Link::Unreachable);
        }
    }

    /// `computer` answered, and is this host.
    pub(super) fn reached(&mut self, computer: &str, host: wire::HostKey) {
        let host = HostKey::from_bytes(*host.as_bytes());
        let before = self.linked.hosts.insert(computer.to_owned(), host);
        if before != Some(host) {
            let bytes = serde_json::to_vec(&self.linked.hosts).unwrap_or_default();
            if let Err(why) = write_atomic(&self.linked.file, &bytes) {
                tracing::warn!(file = %self.linked.file.display(), %why, "can't be written");
            }
            // Another computer has that name now.
            if let Some(before) = before {
                let news = self.live.link_gone(before);
                self.announce(&news);
            }
        }
        self.tell_link(computer.to_owned(), host, Link::Up);
    }

    fn tell_link(&mut self, name: String, host: HostKey, link: Link) {
        let news = self.live.link(HostLine {
            host: wire::HostKey::from_bytes(*host.as_bytes()),
            name,
            link: link.into(),
            note: None,
        });
        self.announce(&news);
    }
}
