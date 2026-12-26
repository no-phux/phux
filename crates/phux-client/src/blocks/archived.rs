//! A block in a session archive. The archive only knows terminals: a pane is
//! one, with the directory it is in.

use phux_client_core::blocks::{Live, Opening};
use phux_core::block::Block;
use phux_core::resource::TerminalLaunch;
use phux_protocol::v2::terminal::CREATOR;

use super::launch::terminal;
use super::link::LinkError;
use crate::archive::WorkspacePane;

/// The pane that a block is in an archive, without what it runs: that is
/// private. `None` for a block that an archive has no word for.
#[must_use]
pub fn archived(block: &Block, live: Option<&Live>) -> Option<WorkspacePane> {
    if block.made_by.creator.as_str() != CREATOR {
        return None;
    }
    let status = live.and_then(|live| live.status.as_ref());
    let size = live.and_then(|live| live.size.as_ref());
    let cells = |count: u32| u16::try_from(count).unwrap_or(u16::MAX);
    Some(WorkspacePane {
        active: false,
        title: status.and_then(|status| status.title.clone()),
        cwd: status.and_then(|status| status.directory.clone()),
        command: None,
        agent_session: None,
        native_launch: None,
        env: std::collections::BTreeMap::new(),
        cols: size.map_or(0, |owner| cells(owner.size.width)),
        rows: size.map_or(0, |owner| cells(owner.size.height)),
    })
}

/// What opens a pane of an archive again: its command, or a shell where it
/// was.
///
/// # Errors
///
/// [`LinkError::Nonsense`], for a launch that can't be written.
pub fn from_archive(pane: &WorkspacePane) -> Result<Opening, LinkError> {
    terminal(TerminalLaunch {
        argv: pane.command.clone().unwrap_or_default(),
        cwd: pane.cwd.as_ref().map(Into::into),
        env: pane.env.clone().into_iter().collect(),
        ..TerminalLaunch::default()
    })
}
