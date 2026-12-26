//! Which host each linked computer is. A tile of another computer is stored
//! with that computer's host key, and a client reaches it by its name.
//!
//! It is learnt from the first answer on a way there, and kept in a file, so
//! that a tile finds its computer again after a restart.
//!
//! A host key is what the computer says it is. One that a person linked could
//! name the key of another, and would then be shown in the tiles of that one.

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

impl Linked {
    /// `computer` is this host, which has no other name then. Returns the host
    /// that had the name before, and has none now.
    fn learn(&mut self, computer: &str, host: HostKey) -> Option<HostKey> {
        if self.hosts.get(computer) == Some(&host) {
            return None;
        }
        self.hosts.retain(|_, known| *known != host);
        let before = self.hosts.insert(computer.to_owned(), host);
        let bytes = serde_json::to_vec(&self.hosts).unwrap_or_default();
        if let Err(why) = write_atomic(&self.file, &bytes) {
            tracing::warn!(file = %self.file.display(), %why, "can't be written");
        }
        before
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
        if let Some(before) = self.linked.learn(computer, host) {
            let news = self.live.link_gone(before);
            self.announce(&news);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_goes_by_the_name_it_was_reached_by_last() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let [mini, other] = [[1; 16], [2; 16]].map(HostKey::from_bytes);
        let mut linked = Linked::read(dir.path());
        assert_eq!(linked.learn("box", mini), None);
        // Renamed: the old name is refused by now.
        assert_eq!(linked.learn("abox", mini), None);
        let names = |linked: &Linked| linked.hosts.clone().into_iter().collect::<Vec<_>>();
        let kept = Linked::read(dir.path());
        assert_eq!(names(&kept), [("abox".to_owned(), mini)]);
        // Set up anew: another computer has the name.
        assert_eq!(linked.learn("abox", other), Some(mini));
        assert_eq!(names(&linked), [("abox".to_owned(), other)]);
        Ok(())
    }
}
