//! Requests about a child 1.x lists in another session than its parent. Only
//! an older store has one, and random histories seldom get this far with it.

use phux_core::{
    AgentLaunch, Attrs, ExitPolicy, LaunchMode, LaunchSpec, NewResource, Op, OperationId, Reply,
    ResourceKey, Revision, SessionKey, SessionLifetime, Stamp, TerminalLaunch, block,
};

use super::super::given::Asker;
use super::super::take::block_key;
use super::super::translate::translate;
use super::super::{Followed, Step, agree};
use super::keeping::{INTAKE, Server};

fn new(launch: LaunchSpec, parent: Option<ResourceKey>) -> NewResource {
    NewResource {
        kind: launch.kind(),
        name: None,
        launch: Some(launch),
        on_exit: ExitPolicy::Retain,
        parent,
        launch_mode: LaunchMode::Deferred,
    }
}

/// A terminal in the intake, and a session that shows only its child.
struct Apart {
    server: Server,
    terminal: ResourceKey,
    child: ResourceKey,
    /// Where 1.x lists the child.
    other: SessionKey,
}

impl Apart {
    fn new() -> Result<Self, String> {
        let mut server = Server::new();
        let terminal = new(LaunchSpec::Terminal(TerminalLaunch::default()), None);
        let made = server.in_step(&Op::ResourceCreate {
            session: Some(INTAKE),
            resource: terminal,
            placement: Some(phux_core::CreatePlacement::NewGroup),
        })?;
        let Reply::Ok { created, .. } = made.1 else {
            return Err("no answer".to_owned());
        };
        let terminal = created.resource.ok_or("no terminal")?;
        let child = LaunchSpec::Agent(AgentLaunch {
            provider: "someone".to_owned(),
            native_id: None,
        });
        let made = server.in_step(&Op::SessionCreate {
            name: "other".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Attrs::default(),
            resource: Some(new(child, Some(terminal))),
        })?;
        let Reply::Ok { created, .. } = made.1 else {
            return Err("no answer".to_owned());
        };
        let apart = Self {
            server,
            terminal,
            child: created.resource.ok_or("no child")?,
            other: created.session.ok_or("no session")?,
        };
        assert_eq!(apart.child_is_in()?, (INTAKE, false), "with its parent");
        Ok(apart)
    }

    /// The child's session, and whether a tab shows it.
    fn child_is_in(&self) -> Result<(SessionKey, bool), String> {
        let model = self.server.kept.model().map_err(ToString::to_string)?;
        let child = model.block(block_key(self.child)).ok_or("no child")?;
        Ok((child.session, child.detached.is_none()))
    }

    fn revision(&self, session: SessionKey) -> Revision {
        let row = self.server.org.session(&session);
        row.map_or(Revision::ZERO, |row| row.revision)
    }

    fn undo(&mut self, original: OperationId) -> Result<OperationId, String> {
        let op = Op::OrganizationUndo {
            original,
            expected: Vec::new(),
        };
        Ok(self.server.in_step(&op)?.0)
    }
}

#[test]
fn a_child_shows_again_whenever_its_parent_comes() -> Result<(), String> {
    let mut apart = Apart::new()?;
    let moved = Op::ResourceMove {
        resource: apart.terminal,
        from: INTAKE,
        from_expected: apart.revision(INTAKE),
        to: apart.other,
        to_expected: apart.revision(apart.other),
    };
    let there = (apart.other, true);
    let (moved, _) = apart.server.in_step(&moved)?;
    assert_eq!(apart.child_is_in()?, there);
    let back = apart.undo(moved)?;
    assert_eq!(apart.child_is_in()?, (INTAKE, false));
    // 1.x changes no layout for this: it shows the child all along.
    apart.undo(back)?;
    assert_eq!(apart.child_is_in()?, there);
    Ok(())
}

#[test]
fn a_child_shows_where_1x_lists_it_once_its_parent_is_gone() -> Result<(), String> {
    let mut apart = Apart::new()?;
    apart.server.in_step(&Op::ResourceRemove {
        resource: apart.terminal,
    })?;
    assert_eq!(apart.child_is_in()?, (apart.other, true));
    assert!(matches!(
        apart.server.follow(&Op::ResourceRemove {
            resource: apart.child,
        })?,
        Followed::InStep
    ));
    Ok(())
}

/// A release looks only at what changed. 1.x says nothing of a child that
/// went with its parent, so the tab that shows it now must be looked at too.
#[test]
fn a_release_looks_at_the_tab_a_child_came_to() -> Result<(), String> {
    let mut apart = Apart::new()?;
    let (child, other) = (block_key(apart.child), apart.other);
    let before = apart.server.kept.model().map_err(ToString::to_string)?;
    let before = before.clone();
    let op = Op::ResourceMove {
        resource: apart.terminal,
        from: INTAKE,
        from_expected: apart.revision(INTAKE),
        to: other,
        to_expected: apart.revision(other),
    };
    let applied = apart.server.commit(op.clone())?;
    let step = Step {
        op: &op,
        transition: &applied.transition,
        org: &apart.server.org,
        now: Stamp(2),
    };
    let mut next = translate(&before, &step).map_err(|off| format!("{off:?}"))?;
    assert_eq!(agree::touched(&before, &next, &step), []);
    // The same, but the child is in no tab.
    let hidden = block::Op::Place {
        block: child,
        at: block::PlaceAt::Detached {
            session: other,
            why: block::Why::NotPlaced,
        },
    };
    let mut old = Asker::new(apart.server.org.instance(), Stamp(2));
    let asked = old.ask(&mut next, hidden, None, &[]);
    asked.map_err(|refused| format!("{refused:?}"))?;
    assert_ne!(agree::touched(&before, &next, &step), []);
    Ok(())
}
