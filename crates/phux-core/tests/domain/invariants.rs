//! Random command sequences: every organization invariant holds after every
//! step, every refusal leaves state unchanged (both checked by the
//! harness), registry handles track the records exactly, and no step loses
//! a pane or a lock it did not name ([`crate::oracle`]).

use phux_core::{
    ActivationId, Actor, ArrangementOwner, Attrs, Command, EntryRef, ExecState, ExitOutcome, Group,
    LayoutNode, Op, Outcome, ResourceKey, Revision, SessionKey, SessionLifetime, SourcePin,
    SplitDir, TerminateMode,
};
use proptest::prelude::*;

use crate::known_faults::KNOWN;
use crate::layout_steps::{LayoutStep, layout_step};
use crate::oracle::{faults, terminal_of, undo_brings_back};
use crate::support::{Harness, job, shell};

#[derive(Debug, Clone)]
enum Step {
    Layout(LayoutStep),
    CreateSession {
        ephemeral: bool,
        name: u8,
    },
    Rename {
        s: usize,
        name: u8,
    },
    SetProject {
        s: usize,
        project: Option<u8>,
    },
    SetLifetime {
        s: usize,
        ephemeral: bool,
    },
    Delete {
        s: usize,
    },
    CreateResource {
        s: usize,
        retain: bool,
        inbox: bool,
    },
    Move {
        r: usize,
        s: usize,
        stale: bool,
    },
    MoveMany {
        rs: Vec<usize>,
        s: usize,
    },
    Resolve {
        s: usize,
    },
    Undo {
        op: usize,
    },
    Retry {
        op: usize,
    },
    Terminate {
        r: usize,
    },
    Remove {
        r: usize,
    },
    Relaunch {
        r: usize,
    },
    Arrange {
        s: usize,
        take: usize,
    },
    Started {
        r: usize,
    },
    Ended {
        r: usize,
        observed: bool,
        failed: bool,
    },
    Lost {
        r: usize,
    },
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        6 => layout_step().prop_map(Step::Layout),
        18 => plain_step(),
    ]
}

fn plain_step() -> impl Strategy<Value = Step> {
    let i = any::<usize>;
    prop_oneof![
        (any::<bool>(), 0..6_u8)
            .prop_map(|(ephemeral, name)| Step::CreateSession { ephemeral, name }),
        (i(), 0..6_u8).prop_map(|(s, name)| Step::Rename { s, name }),
        (i(), proptest::option::of(0..3_u8))
            .prop_map(|(s, project)| Step::SetProject { s, project }),
        (i(), any::<bool>()).prop_map(|(s, ephemeral)| Step::SetLifetime { s, ephemeral }),
        i().prop_map(|s| Step::Delete { s }),
        (i(), any::<bool>(), any::<bool>()).prop_map(|(s, retain, inbox)| Step::CreateResource {
            s,
            retain,
            inbox
        }),
        (i(), i(), any::<bool>()).prop_map(|(r, s, stale)| Step::Move { r, s, stale }),
        (proptest::collection::vec(i(), 1..4), i()).prop_map(|(rs, s)| Step::MoveMany { rs, s }),
        i().prop_map(|s| Step::Resolve { s }),
        i().prop_map(|op| Step::Undo { op }),
        i().prop_map(|op| Step::Retry { op }),
        i().prop_map(|r| Step::Terminate { r }),
        i().prop_map(|r| Step::Remove { r }),
        i().prop_map(|r| Step::Relaunch { r }),
        (i(), 0..4_usize).prop_map(|(s, take)| Step::Arrange { s, take }),
        i().prop_map(|r| Step::Started { r }),
        (i(), any::<bool>(), any::<bool>()).prop_map(|(r, observed, failed)| Step::Ended {
            r,
            observed,
            failed
        }),
        i().prop_map(|r| Step::Lost { r }),
    ]
}

pub fn pick<T: Copy>(items: &[T], i: usize) -> Option<T> {
    (!items.is_empty()).then(|| items[i % items.len()])
}

pub struct World {
    pub h: Harness,
    history: Vec<Command>,
    entries: u8,
}

impl World {
    pub fn sessions(&self) -> Vec<SessionKey> {
        self.h.reg.org().sessions().map(|s| s.key).collect()
    }

    pub fn resources(&self) -> Vec<ResourceKey> {
        self.h.reg.org().resources().map(|r| r.key).collect()
    }

    fn srev(&self, s: SessionKey) -> Revision {
        self.h.session(s).revision
    }

    fn rrev(&self, r: ResourceKey) -> Revision {
        self.h.resource(r).revision
    }

    pub fn activation(&self, r: ResourceKey) -> ActivationId {
        self.h
            .resource(r)
            .activation
            .map_or(ActivationId::FIRST, |a| a.id)
    }

    /// A new entry id, unique for the first 255.
    pub const fn entry_id(&mut self) -> [u8; 16] {
        self.entries = self.entries.wrapping_add(1);
        [self.entries; 16]
    }

    #[expect(
        clippy::too_many_lines,
        clippy::cognitive_complexity,
        reason = "one flat arm per step kind"
    )]
    fn op_for(&mut self, step: &Step) -> Option<(Actor, Op)> {
        let sessions = self.sessions();
        let resources = self.resources();
        let owner = Actor::owner();
        let system = Actor::system();
        let op = match step {
            Step::Layout(step) => (owner, self.layout_op(step)?),
            Step::CreateSession { ephemeral, name } => (
                owner,
                Op::SessionCreate {
                    name: format!("s{name}"),
                    lifetime: if *ephemeral {
                        SessionLifetime::Ephemeral
                    } else {
                        SessionLifetime::Persistent
                    },
                    attrs: Attrs::default(),
                    resource: ephemeral.then(shell),
                },
            ),
            Step::Rename { s, name } => {
                let s = pick(&sessions, *s)?;
                (
                    owner,
                    Op::SessionRename {
                        session: s,
                        name: format!("s{name}"),
                    },
                )
            }
            Step::SetProject { s, project } => {
                let s = pick(&sessions, *s)?;
                (
                    owner,
                    Op::SessionSetProject {
                        session: s,
                        project: project.map(|p| format!("p{p}")),
                    },
                )
            }
            Step::SetLifetime { s, ephemeral } => {
                let s = pick(&sessions, *s)?;
                let lifetime = if *ephemeral {
                    SessionLifetime::Ephemeral
                } else {
                    SessionLifetime::Persistent
                };
                (
                    owner,
                    Op::SessionSetLifetime {
                        session: s,
                        lifetime,
                    },
                )
            }
            Step::Delete { s } => {
                let s = pick(&sessions, *s)?;
                (owner, Op::SessionDelete { session: s })
            }
            Step::CreateResource { s, retain, inbox } => (
                owner,
                Op::ResourceCreate {
                    placement: None,
                    session: if *inbox {
                        None
                    } else {
                        Some(pick(&sessions, *s)?)
                    },
                    resource: if *retain { job() } else { shell() },
                },
            ),
            Step::Move { r, s, stale } => {
                let r = pick(&resources, *r)?;
                let to = pick(&sessions, *s)?;
                let from = self.h.resource(r).session;
                let to_rev = self.srev(to);
                (
                    owner,
                    Op::ResourceMove {
                        resource: r,
                        from,
                        from_expected: self.srev(from),
                        to,
                        to_expected: if *stale { to_rev.next() } else { to_rev },
                    },
                )
            }
            Step::MoveMany { rs, s } => {
                let picked: Vec<ResourceKey> =
                    rs.iter().filter_map(|i| pick(&resources, *i)).collect();
                let mut unique = Vec::new();
                for r in picked {
                    if !unique.contains(&r) {
                        unique.push(r);
                    }
                }
                if unique.is_empty() {
                    return None;
                }
                let to = pick(&sessions, *s)?;
                let mut sources: Vec<SourcePin> = Vec::new();
                for r in &unique {
                    let session = self.h.resource(*r).session;
                    if !sources.iter().any(|p| p.session == session) {
                        sources.push(SourcePin {
                            session,
                            expected: self.srev(session),
                        });
                    }
                }
                (
                    owner,
                    Op::ResourceMoveMany {
                        resources: unique,
                        sources,
                        to,
                        to_expected: self.srev(to),
                    },
                )
            }
            Step::Resolve { s } => {
                let s = pick(&sessions, *s)?;
                (
                    owner,
                    Op::InboxResolve {
                        session: s,
                        expected: self.srev(s),
                    },
                )
            }
            Step::Undo { op } => {
                let original = pick_cmd(&self.history, *op)?.operation;
                (
                    owner,
                    Op::OrganizationUndo {
                        original,
                        expected: vec![],
                    },
                )
            }
            Step::Retry { .. } => return None,
            Step::Terminate { r } => {
                let r = pick(&resources, *r)?;
                (
                    owner,
                    Op::ResourceTerminate {
                        resource: r,
                        activation: self.activation(r),
                        mode: TerminateMode::Graceful,
                    },
                )
            }
            Step::Remove { r } => {
                let r = pick(&resources, *r)?;
                (owner, Op::ResourceRemove { resource: r })
            }
            Step::Relaunch { r } => {
                let r = pick(&resources, *r)?;
                (
                    owner,
                    Op::ResourceRelaunch {
                        resource: r,
                        expected: self.rrev(r),
                        launch: None,
                    },
                )
            }
            Step::Arrange { s, take } => {
                let s = pick(&sessions, *s)?;
                let session = self.h.session(s);
                let members: Vec<ResourceKey> =
                    session.members.iter().take(*take).copied().collect();
                let expected = session
                    .arrangement
                    .and_then(|k| self.h.reg.org().arrangement(&k))
                    .map_or(Revision::ZERO, |a| a.revision);
                let mut tree: Option<LayoutNode<EntryRef>> = None;
                for resource in members {
                    self.entries = self.entries.wrapping_add(1);
                    let leaf = LayoutNode::Leaf(EntryRef::member([self.entries; 16], resource));
                    tree = Some(match tree {
                        None => leaf,
                        Some(t) => LayoutNode::Split {
                            dir: SplitDir::Vertical,
                            ratio: 0.5,
                            left: Box::new(t),
                            right: Box::new(leaf),
                        },
                    });
                }
                let groups = tree.map_or_default(|tree| {
                    vec![Group {
                        locked: false,
                        id: [self.entries; 16],
                        name: None,
                        tree,
                    }]
                });
                (
                    owner,
                    Op::ArrangementReplace {
                        owner: ArrangementOwner::Session(s),
                        expected,
                        groups,
                        slot_tabs: false,
                    },
                )
            }
            Step::Started { r } => {
                let r = pick(&resources, *r)?;
                (
                    system,
                    Op::ActivationStarted {
                        resource: r,
                        activation: self.activation(r),
                        proc: None,
                    },
                )
            }
            Step::Ended {
                r,
                observed,
                failed,
            } => {
                let r = pick(&resources, *r)?;
                (
                    system,
                    Op::ActivationEnded {
                        resource: r,
                        activation: self.activation(r),
                        diagnostic: None,
                        state: if *failed {
                            ExecState::Failed
                        } else {
                            ExecState::Completed
                        },
                        outcome: if *observed {
                            Outcome::Exit(ExitOutcome::exited(0))
                        } else {
                            Outcome::Unobserved
                        },
                    },
                )
            }
            Step::Lost { r } => {
                let r = pick(&resources, *r)?;
                (
                    system,
                    Op::ActivationLost {
                        resource: r,
                        activation: self.activation(r),
                    },
                )
            }
        };
        Some(op)
    }

    fn run(&mut self, step: &Step) {
        if let Step::Retry { op } = step {
            if let Some(cmd) = pick_cmd(&self.history, *op) {
                let actor = if cmd.op.is_report() {
                    Actor::system()
                } else {
                    Actor::owner()
                };
                let replay = self.h.run_cmd(&actor, &cmd).expect("a retry replays");
                assert!(replay.replayed && replay.transition.is_empty());
            }
            return;
        }
        let Some((actor, op)) = self.op_for(step) else {
            return;
        };
        self.retire_children(&op);
        let operation = self.h.next_op();
        let cmd = Command { operation, op };
        let before = self.h.reg.org().clone();
        if self.h.run_cmd(&actor, &cmd).is_err() {
            return;
        }
        let mut broken = faults(&before, self.h.reg.org(), &(&cmd.op).into());
        let mut known = KNOWN.to_vec();
        if let Op::OrganizationUndo { original, .. } = &cmd.op {
            known.extend(undo_brings_back(&before, original));
        }
        broken.retain(|fault| !known.contains(fault));
        assert!(broken.is_empty(), "{broken:?} after {:?}", cmd.op);
        if !cmd.op.is_report() {
            self.history.push(cmd);
        }
    }

    /// A resource that is about to end takes its bound children first, as
    /// the server's reap does (`ServerState::reap_resource`).
    fn retire_children(&mut self, op: &Op) {
        let (Op::ActivationEnded { resource, .. } | Op::ResourceRemove { resource }) = op else {
            return;
        };
        let bound: Vec<_> = self
            .resources()
            .into_iter()
            .filter(|r| self.h.resource(*r).provenance.parent == Some(*resource))
            .collect();
        for child in bound {
            let ended = Op::ActivationEnded {
                resource: child,
                activation: self.activation(child),
                diagnostic: None,
                state: ExecState::Completed,
                outcome: Outcome::Exit(ExitOutcome::UNKNOWN),
            };
            if self.h.report(ended).is_err() {
                let _ = self.h.report(Op::ResourceRemove { resource: child });
            }
        }
    }
}

fn pick_cmd(history: &[Command], i: usize) -> Option<Command> {
    (!history.is_empty()).then(|| history[i % history.len()].clone())
}

/// Every record has exactly one live handle and every handle resolves.
fn check_handles(h: &Harness) -> Result<(), TestCaseError> {
    let org = h.reg.org();
    prop_assert_eq!(h.reg.session_count(), org.sessions().count());
    prop_assert_eq!(h.reg.resources().count(), org.resources().count());
    for s in org.sessions() {
        let id = h.reg.session_id(&s.key);
        prop_assert!(id.is_some());
        let id = id.unwrap();
        prop_assert_eq!(h.reg.session_key(id), Some(s.key));
        prop_assert_eq!(h.reg.members(id).len(), s.members.len());
    }
    for r in org.resources() {
        let id = h.reg.resource_id(&r.key);
        prop_assert!(id.is_some());
        let id = id.unwrap();
        prop_assert_eq!(h.reg.session_of(id), h.reg.session_id(&r.session));
        let desc = h.reg.resource(id).unwrap();
        prop_assert_eq!(desc.kind, r.kind);
        let parent = terminal_of(h.reg.org(), r);
        let parent = parent.and_then(|p| h.reg.resource_id(&p.key));
        prop_assert_eq!(desc.parent, parent);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn invariants_hold_after_every_step(steps in proptest::collection::vec(step(), 0..80)) {
        let mut world = World { h: Harness::new(), history: Vec::new(), entries: 0 };
        for step in &steps {
            world.run(step);
            let org = world.h.reg.org();
            prop_assert!(org.check_invariants().is_ok(), "{:?}", org.check_invariants());
            for r in org.resources() {
                if let Some(a) = &r.activation {
                    prop_assert!(a.id >= ActivationId::FIRST);
                    prop_assert_eq!(a.ended.is_some(), !(a.state.is_current() || a.state == ExecState::Lost));
                }
            }
            check_handles(&world.h)?;
        }
    }
}
