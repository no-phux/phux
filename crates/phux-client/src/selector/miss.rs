//! Why a target named nothing.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

use super::{GroupRef, Selector, nearest};
use crate::read::kind_label;
use crate::state::Degradation;

/// The most names a miss offers in place of the one that was asked for.
const OFFERED: usize = 3;

/// A target that named nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Miss {
    /// Which part of the target is not there, and what is nearest to it.
    /// `None` when that is not known.
    pub why: Option<String>,
    /// What the snapshot could not see. When it is not complete, the target
    /// may exist, and `why` is `None`.
    pub degradation: Degradation,
}

impl Miss {
    /// Look up in `snapshot` what `selector` got wrong.
    #[must_use]
    pub fn new(selector: &Selector, snapshot: &SessionSnapshot, degradation: Degradation) -> Self {
        let why = degradation
            .is_complete()
            .then(|| why(selector, snapshot))
            .flatten();
        Self { why, degradation }
    }

    /// `name` is none of the `sessions`, all of which are known.
    #[must_use]
    pub fn of_session(name: &str, sessions: &[&str]) -> Self {
        Self {
            why: Some(no_session(name, sessions)),
            degradation: Degradation::default(),
        }
    }
}

fn no_session(name: &str, sessions: &[&str]) -> String {
    offering(
        format!("no session is called '{name}'"),
        &nearest(name, sessions),
    )
}

fn why(selector: &Selector, snapshot: &SessionSnapshot) -> Option<String> {
    let session = |name: &str| snapshot.sessions.iter().any(|s| s.name == name);
    let sessions: Vec<&str> = snapshot.sessions.iter().map(|s| s.name.as_str()).collect();
    let ids = || snapshot.resources.iter().map(|resource| &resource.id);
    Some(match selector {
        Selector::Current | Selector::Agent(_) => return None,
        Selector::Session(name) if session(name) => format!("session '{name}' has no pane"),
        Selector::Session(name) => offering(
            format!("no session or pane label is called '{name}'"),
            &nearest(name, &sessions),
        ),
        Selector::Group(name, _) | Selector::Pane(name, ..) if !session(name) => {
            no_session(name, &sessions)
        }
        Selector::Group(name, GroupRef::Index(tab)) => format!("session '{name}' has no tab {tab}"),
        Selector::Group(name, GroupRef::Tag(tab)) => {
            format!("session '{name}' has no tab or pane called '{tab}'")
        }
        Selector::Pane(name, tab, pane) => format!("session '{name}' has no pane {tab}.{pane}"),
        // The pane of that number on another computer is another pane.
        Selector::ResourceId(wanted) => {
            let there = snapshot
                .resources
                .iter()
                .find(|resource| resource.id == ResourceId::local(*wanted));
            there.map_or_else(
                || format!("no pane here has the id @{wanted}"),
                |it| format!("@{wanted} is {}", kind_label(it.kind)),
            )
        }
        Selector::SatelliteResourceId { host, id } => {
            let hosts: Vec<&str> = ids()
                .filter_map(|id| id.host().map(phux_protocol::ids::SatelliteHost::as_str))
                .collect();
            if hosts.contains(&host.as_str()) {
                format!("'{host}' has no pane @{id}")
            } else {
                offering(
                    format!("no linked computer '{host}' has a pane"),
                    &nearest(host, &hosts),
                )
            }
        }
        Selector::Tag(tag) => format!("no pane has the tag '{tag}'"),
        Selector::Key(prefix) => format!("no session or pane here has a key like ^{prefix}"),
    })
}

fn offering(what: String, near: &[&str]) -> String {
    if near.is_empty() {
        return what;
    }
    let near = &near[..near.len().min(OFFERED)];
    format!("{what}; nearest: {}", near.join(", "))
}
