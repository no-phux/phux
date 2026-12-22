//! Random requests of every kind 1.x knows, likely enough to be accepted.

use phux_core::command::MAX_MOVE_BATCH;
use phux_core::{
    ActivationId, AgentLaunch, Arrangement, ArrangementOwner, Attrs, CreatePlacement, EntryRef,
    EntryTarget, ExecState, ExitOutcome, ExitPolicy, FreshKeys, Group, LaunchDiagnostic,
    LaunchMode, LaunchSpec, LaunchStage, LayoutNode, NewResource, Op, OperationId, Org, Outcome,
    ProcIdentity, ProcessLaunch, Resource, ResourceKey, ResourceKind, Revision, RevisionPin,
    SequentialKeys, SessionKey, SessionLifetime, SourcePin, SplitDir, TerminalLaunch,
    TerminateMode,
};

use super::super::Kept;

/// A small generator of numbers, the same for the same seed.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let sides = u64::try_from(sides.max(1)).unwrap_or(1);
        usize::try_from((z ^ (z >> 31)) % sides).unwrap_or(0)
    }

    pub(super) fn one_in(&mut self, n: usize) -> bool {
        self.roll(n) == 0
    }

    pub(super) fn of<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        let at = self.roll(from.len());
        from.get(at).cloned()
    }
}

/// One 1.x server's records, and the model beside them: one that compares
/// everything, and one as a release has it.
pub(super) struct World {
    pub(super) dice: Dice,
    pub(super) org: Org,
    pub(super) kept: Kept,
    pub(super) release: Kept,
    pub(super) keys: SequentialKeys,
    pub(super) now: u64,
    pub(super) done: Vec<OperationId>,
    pub(super) tale: Vec<String>,
}

impl World {
    fn session(&mut self) -> Option<SessionKey> {
        let all: Vec<_> = self.org.sessions().map(|session| session.key).collect();
        self.dice.of(&all)
    }

    fn resource(&mut self) -> Option<Resource> {
        let all: Vec<_> = self.org.resources().cloned().collect();
        self.dice.of(&all)
    }

    fn arrangement(&self, session: SessionKey) -> Option<&Arrangement> {
        self.org
            .arrangement(&self.org.session(&session)?.arrangement?)
    }

    fn revision(&self, session: SessionKey) -> Revision {
        let row = self.org.session(&session);
        row.map_or(Revision::ZERO, |row| row.revision)
    }

    fn new_resource(&mut self) -> NewResource {
        let terminal = || {
            LaunchSpec::Terminal(TerminalLaunch {
                argv: vec!["top".to_owned()],
                ..TerminalLaunch::default()
            })
        };
        let kind = self.dice.roll(8);
        let launch = match kind {
            0 => LaunchSpec::Process(ProcessLaunch {
                argv: vec!["make".to_owned()],
                cwd: None,
                env: Vec::new(),
            }),
            1 | 2 => LaunchSpec::Agent(AgentLaunch {
                provider: "someone".to_owned(),
                native_id: None,
            }),
            3 => LaunchSpec::Document(phux_core::resource::DocumentLaunch {
                content_type: "text/plain".to_owned(),
            }),
            4 | 5 => LaunchSpec::Terminal(TerminalLaunch::default()),
            _ => terminal(),
        };
        let terminals = self.org.resources();
        let terminals = terminals.filter(|old| old.kind == ResourceKind::Terminal);
        let terminals: Vec<_> = terminals.map(|old| old.key).collect();
        let opened_from = self.dice.one_in(3) && launch.kind() == ResourceKind::Terminal;
        let parent = if launch.kind().requires_parent() || opened_from {
            self.dice.of(&terminals)
        } else {
            None
        };
        NewResource {
            kind: launch.kind(),
            name: self.dice.one_in(3).then(|| "named".to_owned()),
            launch: Some(launch),
            on_exit: self
                .dice
                .of(&[ExitPolicy::Remove, ExitPolicy::Retain])
                .unwrap_or_default(),
            parent,
            launch_mode: self
                .dice
                .of(&[
                    LaunchMode::Immediate,
                    LaunchMode::Immediate,
                    LaunchMode::Deferred,
                ])
                .unwrap_or_default(),
        }
    }

    fn lifetime(&mut self) -> SessionLifetime {
        if self.dice.one_in(2) {
            SessionLifetime::Ephemeral
        } else {
            SessionLifetime::Persistent
        }
    }

    fn placement(&mut self, session: SessionKey) -> Option<CreatePlacement> {
        if self.dice.one_in(3) {
            return None;
        }
        let entries: Vec<_> = self
            .arrangement(session)?
            .groups
            .iter()
            .flat_map(|group| group.tree.leaves())
            .cloned()
            .collect();
        let beside = self.dice.of(&entries).and_then(|entry| {
            let resource = entry.resource()?;
            let run = self.org.resource(&resource)?.activation.as_ref()?;
            Some((entry.entry, resource, run.instance, run.id))
        });
        let Some((entry, resource, instance, activation)) = beside else {
            return Some(CreatePlacement::NewGroup);
        };
        if self.dice.one_in(4) {
            return Some(CreatePlacement::NewGroup);
        }
        Some(CreatePlacement::Beside {
            entry,
            resource,
            instance,
            activation,
            dir: self.dir(),
            ratio: self.ratio(),
        })
    }

    fn dir(&mut self) -> SplitDir {
        if self.dice.one_in(2) {
            SplitDir::Horizontal
        } else {
            SplitDir::Vertical
        }
    }

    fn ratio(&mut self) -> f32 {
        let ratios = [0.5, 0.333_333_34, 0.1, 0.999_999, 0.000_001, 0.72];
        self.dice.of(&ratios).unwrap_or(0.5)
    }

    fn entry(&mut self, members: &[ResourceKey]) -> Option<EntryRef> {
        let target = if members.is_empty() || self.dice.one_in(6) {
            EntryTarget::Satellite {
                host: "attic".to_owned(),
                id: u32::try_from(self.dice.roll(3)).ok()?,
            }
        } else {
            EntryTarget::Member(self.dice.of(members)?)
        };
        Some(EntryRef::new(self.keys.fresh(), target))
    }

    fn slot(&mut self, members: &[ResourceKey]) -> Option<EntryRef> {
        let mut strip = vec![self.entry(members)?];
        while self.dice.one_in(3) {
            strip.push(self.entry(members)?);
        }
        let shown = self.dice.roll(strip.len());
        EntryRef::from_strip(strip, shown)
    }

    fn tree(&mut self, members: &[ResourceKey], deep: usize) -> Option<LayoutNode<EntryRef>> {
        if deep == 0 || self.dice.one_in(2) {
            return self.slot(members).map(LayoutNode::Leaf);
        }
        Some(LayoutNode::Split {
            dir: self.dir(),
            ratio: self.ratio(),
            left: Box::new(self.tree(members, deep - 1)?),
            right: Box::new(self.tree(members, deep - 1)?),
        })
    }

    /// A layout someone made up, or the one there is with something changed.
    fn groups(&mut self, session: SessionKey) -> Option<Vec<Group>> {
        let members = self.org.session(&session)?.members.clone();
        let members: Vec<_> = members
            .into_iter()
            .filter(|key| {
                let old = self.org.resource(key);
                old.is_some_and(|old| old.kind != ResourceKind::Process)
            })
            .collect();
        let mut groups = self.arrangement(session)?.groups.clone();
        if self.dice.one_in(4) {
            groups.clear();
        }
        if groups.len() > 1 && self.dice.one_in(2) {
            groups.rotate_left(1);
        }
        if self.dice.one_in(3) {
            groups.pop();
        }
        for _ in 0..self.dice.roll(3) {
            // Few enough ids that two sessions often pick the same.
            let id = [u8::try_from(self.dice.roll(5)).ok()?; 16];
            groups.retain(|group| group.id != id || group.locked);
            if groups.iter().any(|group| group.id == id) {
                continue;
            }
            let names = [None, Some("1"), Some(" "), Some("a\tb"), Some("\u{7}")];
            groups.push(Group {
                id,
                name: self.dice.of(&names)?.map(str::to_owned),
                tree: self.tree(&members, 3)?,
                locked: false,
            });
        }
        Some(groups)
    }

    fn about_session(&mut self) -> Option<Op> {
        let session = self.session()?;
        let name = format!("s{}", self.dice.roll(6));
        Some(match self.dice.roll(9) {
            0 | 1 => Op::SessionCreate {
                name,
                lifetime: self.lifetime(),
                attrs: Attrs::default(),
                resource: Some(self.new_resource()),
            },
            2 => Op::SessionEnsure {
                name,
                lifetime: self.lifetime(),
                attrs: Attrs::default(),
                resource: self.dice.one_in(2).then(|| self.new_resource()),
            },
            3 => Op::SessionRename { session, name },
            4 => Op::SessionSetProject {
                session,
                project: self.dice.one_in(2).then_some(name),
            },
            5 => Op::SessionSetLifetime {
                session,
                lifetime: self.lifetime(),
            },
            6 => {
                // One with nothing in it, when there is one.
                let empty = self.org.sessions().filter(|row| {
                    row.members.is_empty() && row.key != self.org.authority().intake_session()
                });
                let empty: Vec<_> = empty.map(|row| row.key).collect();
                let session = self.dice.of(&empty).unwrap_or(session);
                Op::SessionDelete { session }
            }
            7 if self.dice.one_in(3) => Op::SessionKill { session },
            _ => Op::InboxResolve {
                session,
                expected: self.revision(session),
            },
        })
    }

    fn about_layout(&mut self) -> Option<Op> {
        let session = self.session()?;
        let owner = ArrangementOwner::Session(session);
        if self.dice.one_in(4) {
            let groups = self.arrangement(session)?.groups.clone();
            return Some(Op::ArrangementLock {
                owner,
                group: self.dice.of(&groups)?.id,
                locked: !self.dice.one_in(3),
            });
        }
        Some(Op::ArrangementReplace {
            owner,
            expected: self.arrangement(session)?.revision,
            groups: self.groups(session)?,
            slot_tabs: self.dice.one_in(2),
        })
    }

    fn about_membership(&mut self) -> Option<Op> {
        let to = self.session()?;
        let resource = self.resource()?;
        let to_expected = self.revision(to);
        Some(match self.dice.roll(4) {
            0 | 1 => Op::ResourceMove {
                resource: resource.key,
                from: resource.session,
                from_expected: self.revision(resource.session),
                to,
                to_expected,
            },
            2 => {
                let from = self.org.session(&resource.session)?;
                Op::ResourceMoveMany {
                    resources: from.members.iter().copied().take(MAX_MOVE_BATCH).collect(),
                    sources: vec![SourcePin {
                        session: from.key,
                        expected: from.revision,
                    }],
                    to,
                    to_expected,
                }
            }
            _ => {
                // The newest that can be, as a person would: what it touched
                // must not have changed since.
                let undoable = |id: &&OperationId| {
                    let receipt = self.org.receipt(id);
                    receipt.is_some_and(|receipt| receipt.undo.is_some())
                };
                let original = *self.done.iter().rev().find(undoable)?;
                let undo = self.org.receipt(&original)?.undo.as_ref()?;
                let pins = undo.pins.iter().filter_map(|pin| {
                    let revision = self.org.revision_of(pin.record)?;
                    Some(RevisionPin { revision, ..*pin })
                });
                Op::OrganizationUndo {
                    original,
                    expected: pins.collect(),
                }
            }
        })
    }

    fn about_run(&mut self) -> Option<Op> {
        let old = self.resource()?;
        let resource = old.key;
        let run = old.activation.as_ref();
        let activation = run.map_or(ActivationId::FIRST, |run| run.id);
        Some(match self.dice.roll(12) {
            0 => Op::ResourceRename {
                resource,
                name: self.dice.one_in(2).then(|| "again".to_owned()),
            },
            1 => Op::ResourceTerminate {
                resource,
                activation,
                mode: if self.dice.one_in(2) {
                    TerminateMode::Force
                } else {
                    TerminateMode::Graceful
                },
            },
            2 => Op::ResourceRemove { resource },
            3 | 4 => Op::ResourceRelaunch {
                resource,
                expected: old.revision,
                launch: self.dice.one_in(3).then(|| old.launch.clone())?,
            },
            5..=7 => Op::ActivationStarted {
                resource,
                activation,
                proc: self.dice.one_in(2).then_some(ProcIdentity {
                    pid: 5,
                    pgid: 5,
                    start_raw: 6,
                    boot_id: [1; 16],
                }),
            },
            8 | 9 => self.end(resource, activation),
            10 => Op::ActivationLost {
                resource,
                activation,
            },
            _ => {
                let mut launch = old.launch?;
                if let LaunchSpec::Terminal(launch) = &mut launch {
                    launch.last_cwd = Some(format!("/{}", self.now).into());
                }
                Op::ResourceLaunchReported {
                    resource,
                    activation,
                    launch,
                }
            }
        })
    }

    fn end(&mut self, resource: ResourceKey, activation: ActivationId) -> Op {
        let outcomes = [
            Outcome::Exit(ExitOutcome::exited(0)),
            Outcome::Exit(ExitOutcome::signaled(9)),
            Outcome::Exit(ExitOutcome::UNKNOWN),
            Outcome::Unobserved,
        ];
        let failed = self.dice.one_in(3);
        Op::ActivationEnded {
            resource,
            activation,
            state: if failed {
                ExecState::Failed
            } else {
                ExecState::Completed
            },
            outcome: self.dice.of(&outcomes).unwrap_or(Outcome::Unobserved),
            diagnostic: (failed && self.dice.one_in(2)).then_some(LaunchDiagnostic {
                stage: LaunchStage::Exec,
                errno: Some(2),
            }),
        }
    }

    /// The next request, which 1.x may refuse.
    pub(super) fn op(&mut self) -> Option<Op> {
        match self.dice.roll(10) {
            0 | 1 => self.about_session(),
            2 | 3 => {
                let session = self.session()?;
                let resource = self.new_resource();
                let placement = self.placement(session);
                Some(Op::ResourceCreate {
                    session: Some(session),
                    resource,
                    placement,
                })
            }
            4 | 5 => self.about_layout(),
            6 => self.about_membership(),
            _ => self.about_run(),
        }
    }
}
