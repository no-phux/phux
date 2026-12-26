//! The `phux.pane-occupant/v1` record: what runs in a pane, its shell's last
//! command, the icon a program set, and the branch of the pane's folder.

use std::collections::HashMap;
use std::path::PathBuf;

use phux_core::ids::ResourceId;
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{RESOURCE_AGENT_KEY, RESOURCE_PANE_OCCUPANT_KEY, Scope};
use phux_terminal_api::agent_detect::PaneOccupant;
use tokio::sync::Semaphore;

use crate::state::{AppSlot, ServerState, SharedState};

/// Branches read at once. A folder may be on a disk that does not answer.
static READERS: Semaphore = Semaphore::const_new(4);
/// Bytes of a branch's name that are told.
const MAX_BRANCH: usize = 256;

/// What the parts of a pane's record come from.
#[derive(Debug, Default)]
pub(super) struct Seen {
    /// `None` before the detector's first reading: there is no record yet.
    pub(super) occupant: Option<PaneOccupant>,
    pub(super) icon: Option<String>,
    /// The `HEAD` file of the pane's checkout, and the branch it names.
    branch: Option<(PathBuf, String)>,
    /// The folder to read the branch of.
    unread: Option<PathBuf>,
    /// A task reads branches for this pane until `unread` is empty.
    reading: bool,
}

#[derive(Debug, Default)]
struct Occupants(HashMap<WireResourceId, Seen>);

impl AppSlot for Occupants {
    fn forget_resource(&mut self, _: ResourceId, wire: Option<&WireResourceId>) {
        if let Some(wire) = wire {
            self.0.remove(wire);
        }
    }
}

/// Change what is known of `pane` and write its record anew.
pub(super) fn update(s: &mut ServerState, pane: &WireResourceId, change: impl FnOnce(&mut Seen)) {
    let seen = s
        .app_slot_mut::<Occupants>()
        .0
        .entry(pane.clone())
        .or_default();
    change(seen);
    let Some(mut record) = seen.occupant.clone() else {
        return;
    };
    record.icon.clone_from(&seen.icon);
    record.branch = seen.branch.as_ref().map(|(_, name)| name.clone());
    publish(s, pane, record);
}

/// Write `record`. A shell or interpreter hosting an agent that declared a
/// name (`phux agent set --name`, `PHUX_AGENT_NAME`) is named after it, so
/// lists read `fox · repo`, not `sh · repo`; a later host in another process
/// group is not.
fn publish(s: &mut ServerState, pane: &WireResourceId, mut record: PaneOccupant) {
    let scope = Scope::Resource(pane.clone());
    if let Some(name) = record
        .host
        .then(|| declared_name(s, pane, &scope))
        .flatten()
        && s.agent_records_mut().hosts_declaration(pane, record.group)
    {
        record.foreground = name;
    }
    if let Ok(bytes) = serde_json::to_vec(&record) {
        s.metadata_set(&scope, RESOURCE_PANE_OCCUPANT_KEY, bytes);
    }
}

/// The agent name a writer declared in the pane's `phux.agent/v1` record,
/// never the detector's manifest name, and only one a client accepts as a
/// foreground.
fn declared_name(
    s: &ServerState,
    wire_terminal_id: &WireResourceId,
    scope: &Scope,
) -> Option<String> {
    if !s.agent_records().has_explicit_identity(wire_terminal_id) {
        return None;
    }
    let bytes = s.metadata().get(scope, RESOURCE_AGENT_KEY)?;
    let name = phux_agent_session::agent_record::AgentRecordJson::decode(&bytes)?.name;
    let name = name.trim();
    (!name.is_empty() && !name.contains('/') && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

/// The program in `pane` settled in `folder`, or a command ended there.
/// Whether a task has to begin [reading](read_branch).
pub(super) fn settled(s: &mut ServerState, pane: &WireResourceId, folder: PathBuf) -> bool {
    let seen = s
        .app_slot_mut::<Occupants>()
        .0
        .entry(pane.clone())
        .or_default();
    seen.unread = Some(folder);
    !std::mem::replace(&mut seen.reading, true)
}

/// Read the branch of the folder `pane` settled in, and again while it settled
/// meanwhile. Off the server's thread, as a disk may not answer.
pub(super) async fn read_branch(state: SharedState, pane: WireResourceId) {
    while let Some(folder) = state.with_mut(|s| next_folder(s, &pane)) {
        let Ok(permit) = READERS.acquire().await else {
            return;
        };
        let read = tokio::task::spawn_blocking(move || {
            // Held until the disk answers.
            let _permit = permit;
            phux_git::head(&folder)
        });
        let head = read.await.ok().flatten();
        state.with_mut(|s| found_branch(s, &pane, head));
    }
}

/// The folder to read next; `None` ends the task.
fn next_folder(s: &mut ServerState, pane: &WireResourceId) -> Option<PathBuf> {
    let seen = s.app_slot_mut::<Occupants>().0.get_mut(pane)?;
    let folder = seen.unread.take();
    seen.reading = folder.is_some();
    folder
}

/// `pane` is on the branch in `head`, and so is every pane of that checkout.
fn found_branch(s: &mut ServerState, pane: &WireResourceId, head: Option<(PathBuf, String)>) {
    let head = head.map(|(file, mut name)| {
        name.truncate(name.floor_char_boundary(MAX_BRANCH));
        (file, name)
    });
    let beside = |seen: &Seen| matches!((&seen.branch, &head), (Some(a), Some(b)) if a.0 == b.0);
    let panes: Vec<WireResourceId> = s
        .app_slot_mut::<Occupants>()
        .0
        .iter()
        .filter(|(id, seen)| (*id == pane || beside(seen)) && seen.branch != head)
        .map(|(id, _)| id.clone())
        .collect();
    for pane in panes {
        update(s, &pane, |seen| seen.branch.clone_from(&head));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A branch that is changed in one pane is told for every pane of that
    /// checkout, and for no other; a folder that is left takes it along.
    #[tokio::test]
    async fn panes_of_one_checkout_change_their_branch_together() -> std::io::Result<()> {
        let repo = tempfile::tempdir()?;
        let elsewhere = tempfile::tempdir()?;
        let checkout = |branch: &str| {
            std::fs::create_dir_all(repo.path().join(".git"))?;
            let head = format!("ref: refs/heads/{branch}\n");
            std::fs::write(repo.path().join(".git/HEAD"), head)
        };
        let state = SharedState::new();
        let panes = [1, 2, 3].map(WireResourceId::new);
        for pane in &panes {
            let shell = Some(PaneOccupant::default());
            state.with_mut(|s| update(s, pane, |seen| seen.occupant = shell));
        }
        let settle = async |at: usize, folder: &std::path::Path| {
            assert!(state.with_mut(|s| settled(s, &panes[at], folder.to_owned())));
            read_branch(state.clone(), panes[at].clone()).await;
        };
        let told = || {
            panes.clone().map(|pane| {
                let scope = Scope::Resource(pane);
                let record = state.with(|s| s.metadata().get(&scope, RESOURCE_PANE_OCCUPANT_KEY));
                let record: serde_json::Value =
                    serde_json::from_slice(&record.unwrap_or_default())
                        .unwrap_or_default();
                record["branch"].as_str().unwrap_or_default().to_owned()
            })
        };

        checkout("main")?;
        settle(0, repo.path()).await;
        settle(1, repo.path()).await;
        settle(2, elsewhere.path()).await;
        assert_eq!(told(), ["main", "main", ""]);
        checkout("work")?;
        settle(1, repo.path()).await;
        assert_eq!(told(), ["work", "work", ""]);
        settle(0, elsewhere.path()).await;
        assert_eq!(told(), ["", "work", ""]);
        Ok(())
    }
}
