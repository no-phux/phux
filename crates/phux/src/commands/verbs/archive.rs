//! `phux archive`: its sessions as a file, and back.

use std::path::Path;

use phux_client::archive::{WorkspaceLayoutNode, WorkspaceSplitDir};
use phux_client::blocks::{archived, from_archive, same};
use phux_client_core::blocks::{OpenStack, OpenTab, Opening, Request, SessionView};
use phux_core::block::{Axis, BlockKey, LayoutNode, Share, Stack, StartNow, Tab};
use phux_core::{Attrs, SessionLifetime};

use super::aim::{SessionLine, last_shown};
use super::{Done, LinkError, Refusal, Server};
use crate::commands::archive::model::{
    ARCHIVE_SCHEMA_VERSION, CreateRequest, FailedRestore, RESTORE_SUMMARY_SCHEMA_VERSION,
    RestoreSummary, RestoreWarning, WorkspaceArchive, WorkspacePane, WorkspaceSession,
    WorkspaceWindow, restore_plan,
};
use crate::commands::archive::{fail, load_archive, print_summary, write_out};
use crate::commands::{ArchiveAction, ArchiveArgs};

pub(super) async fn run(server: Server, args: ArchiveArgs) -> Done {
    match args.action {
        ArchiveAction::Export { output } => export(server, output.as_deref()).await,
        ArchiveAction::Import { archive, .. } => import(server, &archive).await,
    }
}

async fn export(mut server: Server, output: Option<&Path>) -> Done {
    let host = server.link.host().await?;
    let used = last_shown(&host, None);
    let mut sessions = Vec::new();
    // Every server has an intake of its own.
    let is_saved = |line: &&SessionLine| {
        line.host == host.host && (line.blocks > 0 || line.session.key != host.intake)
    };
    for line in host.sessions.iter().filter(is_saved) {
        let shown = last_shown(&host, Some(line.session.key));
        let front = shown.map(|block| same(&block.block)).transpose();
        let front = front.map_err(LinkError::from)?;
        server.watch(line).await?;
        let Some(view) = server.link.mirror().view() else {
            continue;
        };
        let mut session = saved(line, view, front)?;
        session.active = shown.is_some() && shown == used;
        sessions.push(session);
    }
    let archive = WorkspaceArchive {
        schema_version: ARCHIVE_SCHEMA_VERSION,
        sessions,
    };
    Ok(match serde_json::to_string_pretty(&archive) {
        Ok(text) => write_out(&text, output),
        Err(why) => fail(&format!("could not render the archive: {why}")),
    })
}

/// A session as the archive has it. `front` is the block that has the
/// keyboard.
fn saved(
    line: &SessionLine,
    view: &SessionView,
    front: Option<BlockKey>,
) -> Result<WorkspaceSession, LinkError> {
    let session: phux_core::block::Session = same(&line.session)?;
    let mut saving = Saving {
        view,
        front,
        rest: Vec::new(),
        left_out: Vec::new(),
    };
    let mut windows: Vec<_> = view.tabs().filter_map(|tab| saving.window(tab)).collect();
    let hidden = view.detached().into_iter().map(|block| block.key);
    let hidden = hidden.filter(|key| view.popup_of(*key).is_none());
    hidden.for_each(|key| saving.aside(key));
    windows.extend(saving.unplaced(&session.name));
    if !saving.left_out.is_empty() {
        warn!(
            "archive export: {} of session {} are no terminals, and are not in the archive",
            saving.left_out.join(", "),
            crate::output::quoted(&session.name),
        );
    }
    let attrs = &session.attrs;
    let directory = attrs.directory.as_ref();
    let cwd = front.and_then(|key| saving.pane(key)?.cwd);
    Ok(WorkspaceSession {
        name: session.name.clone(),
        active: false,
        cwd: directory.map(|at| at.display().to_string()).or(cwd),
        host: attrs.host_label.clone(),
        project: attrs.project.clone(),
        project_link: attrs.project_link.clone(),
        command: None,
        windows,
    })
}

struct Saving<'a> {
    view: &'a SessionView,
    front: Option<BlockKey>,
    /// Panes that no window shows.
    rest: Vec<WorkspacePane>,
    /// What the archive has no word for.
    left_out: Vec<String>,
}

impl Saving<'_> {
    fn window(&mut self, tab: &Tab) -> Option<WorkspaceWindow> {
        let mut panes = Vec::new();
        let layout = self.layout(&tab.layout, &mut panes)?;
        let shown = self.front.and_then(|key| self.view.tab_of(key));
        Some(WorkspaceWindow {
            name: tab.name.clone().unwrap_or_default(),
            active: shown == Some(tab.key),
            layout: Some(layout),
            panes,
        })
    }

    /// The layout without the spots that show no pane.
    fn layout(
        &mut self,
        node: &LayoutNode<Stack>,
        panes: &mut Vec<WorkspacePane>,
    ) -> Option<WorkspaceLayoutNode> {
        let split = match node {
            LayoutNode::Leaf(stack) => return self.spot(stack, panes),
            LayoutNode::Split(split) => split,
        };
        let first = self.layout(&split.first, panes);
        let second = self.layout(&split.second, panes);
        let (Some(left), Some(right)) = (first.clone(), second.clone()) else {
            return first.or(second);
        };
        Some(WorkspaceLayoutNode::Split {
            dir: match split.axis {
                Axis::Row => WorkspaceSplitDir::Horizontal,
                Axis::Column => WorkspaceSplitDir::Vertical,
            },
            ratio: f32::from(split.share.get()) / f32::from(Share::WHOLE),
            left: Box::new(left),
            right: Box::new(right),
        })
    }

    /// The archive has one pane in each spot: the one in front.
    fn spot(
        &mut self,
        stack: &Stack,
        panes: &mut Vec<WorkspacePane>,
    ) -> Option<WorkspaceLayoutNode> {
        let shown = self.front.filter(|key| stack.holds(*key));
        let front = shown.unwrap_or_else(|| stack.default_front());
        let behind = stack.blocks().iter().filter(|key| **key != front);
        behind.for_each(|key| self.aside(*key));
        let Some(pane) = self.pane(front) else {
            self.leave_out(front);
            return None;
        };
        panes.push(pane);
        let pane = panes.len() - 1;
        Some(WorkspaceLayoutNode::Pane { pane })
    }

    fn pane(&self, key: BlockKey) -> Option<WorkspacePane> {
        let pane = archived(self.view.block(key)?, self.view.live_of(key))?;
        let active = self.front == Some(key);
        Some(WorkspacePane { active, ..pane })
    }

    fn aside(&mut self, key: BlockKey) {
        match self.pane(key) {
            Some(pane) => self.rest.push(pane),
            None => self.leave_out(key),
        }
    }

    fn leave_out(&mut self, key: BlockKey) {
        let block = self.view.block(key);
        let words = block.map(|block| format!("@{} ({})", block.alias.0, block.made_by.flavor));
        self.left_out.extend(words);
    }

    /// The panes that no window shows, in one of their own.
    fn unplaced(&mut self, session: &str) -> Option<WorkspaceWindow> {
        if self.rest.is_empty() {
            return None;
        }
        warn!(
            "archive export: {} pane(s) of session {} are not on the screen, and go in a window \
             called 'unplaced'",
            self.rest.len(),
            crate::output::quoted(session),
        );
        Some(WorkspaceWindow {
            name: "unplaced".to_owned(),
            active: false,
            layout: None,
            panes: std::mem::take(&mut self.rest),
        })
    }
}

async fn import(mut server: Server, path: &Path) -> Done {
    let archive = match load_archive(path) {
        Ok(archive) => archive,
        Err(said) => return Ok(said),
    };
    let plan = match restore_plan(&archive, &server.session_names().await?) {
        Ok(plan) => plan,
        Err(why) => return Ok(fail(&why)),
    };
    let mut summary = RestoreSummary {
        schema_version: RESTORE_SUMMARY_SCHEMA_VERSION,
        restored: Vec::new(),
        skipped_existing: plan.skipped_existing,
        failed: Vec::new(),
        warnings: Vec::new(),
    };
    for create in plan.creates {
        let made = match request(&create) {
            Ok(request) => server.link.done(&request).await,
            Err(why) => Err(why),
        };
        let name = create.name.clone();
        match made {
            Ok(_) => {
                summary.warnings.extend(agents(&create));
                summary.restored.push(name);
            }
            Err(why) if why.is_lost() => return Err(why.into()),
            Err(why) => summary.failed.push(FailedRestore {
                name,
                reason: Refusal::from(why).err.message,
            }),
        }
    }
    Ok(print_summary(&summary))
}

/// The session with all that is in it, made in one step. Nothing in it is
/// started.
fn request(create: &CreateRequest) -> Result<Request, LinkError> {
    let mut windows = create.windows.clone();
    if windows.is_empty() && (create.command.is_some() || has_agent(&seed(create))) {
        windows.push(WorkspaceWindow {
            name: String::new(),
            active: true,
            layout: None,
            panes: vec![seed(create)],
        });
    } else if let Some((window, pane)) = create.seed_position {
        windows[window].panes[pane] = seed(create);
    }
    let tabs = windows.iter().filter_map(|window| tab(window).transpose());
    let tabs = tabs.collect::<Result<Vec<_>, _>>()?;
    let attrs = Attrs {
        project: create.project.clone(),
        directory: create.directory.as_ref().map(Into::into),
        host_label: create.host.clone(),
        project_link: create.project_link.clone(),
        ..Attrs::default()
    };
    let lifetime = SessionLifetime::Persistent;
    let name = create.name.clone();
    Ok(Request::create_session(name, lifetime, attrs, &tabs))
}

fn tab(window: &WorkspaceWindow) -> Result<Option<OpenTab>, LinkError> {
    let later = |pane: &WorkspacePane| {
        let mut opening = from_archive(pane)?;
        opening.block.start = StartNow::Later;
        Ok(Some(opening))
    };
    let panes = window.panes.iter().map(later);
    let mut panes = panes.collect::<Result<Vec<_>, LinkError>>()?;
    let mut placed = panes.clone();
    let layout = window.layout.as_ref();
    let layout = layout.and_then(|layout| laid_out(layout, &mut placed));
    // One that does not have every pane once is not used.
    let layout = layout.filter(|_| placed.iter().all(Option::is_none));
    let in_a_row = || {
        let all = panes.iter_mut().rev().filter_map(Option::take).map(spot);
        all.reduce(|rest, one| LayoutNode::split(Axis::Row, Share::HALF, one, rest))
    };
    Ok(layout.or_else(in_a_row).map(|layout| OpenTab {
        name: Some(window.name.clone()).filter(|name| !name.is_empty()),
        locked: false,
        layout,
    }))
}

fn laid_out(
    node: &WorkspaceLayoutNode,
    panes: &mut [Option<Opening>],
) -> Option<LayoutNode<OpenStack>> {
    let (dir, ratio, left, right) = match node {
        WorkspaceLayoutNode::Pane { pane } => return panes.get_mut(*pane)?.take().map(spot),
        WorkspaceLayoutNode::Split {
            dir,
            ratio,
            left,
            right,
        } => (dir, ratio, left, right),
    };
    let axis = match dir {
        WorkspaceSplitDir::Horizontal => Axis::Row,
        WorkspaceSplitDir::Vertical => Axis::Column,
    };
    let first = laid_out(left, panes)?;
    let second = laid_out(right, panes)?;
    Some(LayoutNode::split(axis, share(*ratio), first, second))
}

/// As near as a side may be to nothing in 1.x.
pub(crate) fn share(ratio: f32) -> Share {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is between 500 and 9,500, or 0 for what is no number"
    )]
    let part = (ratio.clamp(0.05, 0.95) * f32::from(Share::WHOLE)).round() as u16;
    Share::new(part).unwrap_or(Share::HALF)
}

fn spot(block: Opening) -> LayoutNode<OpenStack> {
    LayoutNode::Leaf(OpenStack {
        blocks: vec![block],
        front: 0,
    })
}

const fn has_agent(pane: &WorkspacePane) -> bool {
    pane.agent_session.is_some() || pane.native_launch.is_some()
}

/// The server does not go on with a conversation from an archive.
fn agents(create: &CreateRequest) -> Option<RestoreWarning> {
    let panes = create.windows.iter().flat_map(|window| &window.panes);
    let count = panes.filter(|pane| has_agent(pane)).count();
    (count > 0).then(|| RestoreWarning {
        session: create.name.clone(),
        message: format!(
            "{count} pane(s) had an agent, which the server does not resume from an archive; \
             what is left of them is their command, or a shell"
        ),
    })
}

/// The pane that a session starts with.
fn seed(create: &CreateRequest) -> WorkspacePane {
    WorkspacePane {
        active: true,
        title: None,
        cwd: create.cwd.clone(),
        command: create.command.clone(),
        agent_session: create.agent_session.clone(),
        native_launch: create.native_launch.clone(),
        env: create.env.clone(),
        cols: 0,
        rows: 0,
    }
}
