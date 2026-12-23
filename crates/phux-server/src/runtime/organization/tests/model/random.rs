//! Random steps through [`Model`], every one judged. [`known`] lists the
//! faults the run steps over, by the step that causes each. Every one is
//! reproduced by name in [`faults`](super::super::faults) or in core's
//! `known_faults.rs`.

use proptest::prelude::*;

use super::*;

/// The known faults `step` can cause. Any other step that breaks the same
/// rule fails the run.
fn known(model: &Model, step: &Step) -> Vec<Fault> {
    match step {
        Step::Move { .. } => vec![Fault::ChildMovedAlone],
        Step::Undo { n } => pick(&model.moves, *n).map_or_default(|undo| {
            let original = ow::core_operation(&undo);
            oracle::undo_brings_back(&model.org(), &original)
        }),
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone)]
enum Step {
    /// A running terminal, in no tab.
    Terminal {
        s: usize,
    },
    /// A conversation bound to a terminal.
    Child {
        r: usize,
    },
    /// `RESOURCE_CREATE` in a new tab, or beside a shown pane.
    Placed {
        s: usize,
        beside: Option<usize>,
    },
    /// Write a layout: tabs of slots, a slot of two being a stack.
    Tabs {
        s: usize,
        tabs: Vec<Vec<u8>>,
        remote: bool,
    },
    /// Read a layout and write it back; `aware` of slot tabs or not.
    Rewrite {
        s: usize,
        aware: bool,
    },
    /// Write a layout read before another client's edit.
    StaleWrite {
        s: usize,
    },
    Lock {
        s: usize,
        g: usize,
        locked: bool,
    },
    Move {
        rs: Vec<usize>,
        s: usize,
    },
    Undo {
        n: usize,
    },
    Terminate {
        r: usize,
    },
    Exit {
        r: usize,
    },
    /// `KILL_RESOURCES`, or `CLOSE_TAB_RESOURCES`.
    Kill {
        rs: Vec<usize>,
        tab: bool,
    },
    Hold {
        rs: Vec<usize>,
        end: bool,
    },
    Reopen {
        r: Option<usize>,
    },
    /// Let every held close run out.
    Expire,
    SessionKill {
        s: usize,
    },
}

fn step() -> impl Strategy<Value = Step> {
    let i = any::<usize>;
    let some = || proptest::collection::vec(any::<usize>(), 1..4);
    let tab = proptest::collection::vec(1..3_u8, 1..3);
    prop_oneof![
        3 => i().prop_map(|s| Step::Terminal { s }),
        2 => i().prop_map(|r| Step::Child { r }),
        2 => (i(), proptest::option::of(i())).prop_map(|(s, beside)| Step::Placed { s, beside }),
        3 => (i(), proptest::collection::vec(tab, 1..3), proptest::bool::weighted(0.2))
            .prop_map(|(s, tabs, remote)| Step::Tabs { s, tabs, remote }),
        1 => (i(), any::<bool>()).prop_map(|(s, aware)| Step::Rewrite { s, aware }),
        1 => i().prop_map(|s| Step::StaleWrite { s }),
        3 => (i(), i(), proptest::bool::weighted(0.8))
            .prop_map(|(s, g, locked)| Step::Lock { s, g, locked }),
        2 => (some(), i()).prop_map(|(rs, s)| Step::Move { rs, s }),
        1 => i().prop_map(|n| Step::Undo { n }),
        2 => i().prop_map(|r| Step::Terminate { r }),
        2 => i().prop_map(|r| Step::Exit { r }),
        1 => (some(), any::<bool>()).prop_map(|(rs, tab)| Step::Kill { rs, tab }),
        2 => (some(), proptest::bool::weighted(0.2)).prop_map(|(rs, end)| Step::Hold { rs, end }),
        1 => proptest::option::of(i()).prop_map(|r| Step::Reopen { r }),
        1 => Just(Step::Expire),
        1 => i().prop_map(|s| Step::SessionKill { s }),
    ]
}

impl Model {
    /// Whether the 2.0 block model did all that was done here.
    fn is_followed(&self) -> bool {
        self.state
            .with(crate::state::ServerState::block_model_is_followed)
    }

    /// Send what `step` says, and say what it asked for. `None` when it named
    /// nothing that exists.
    async fn send_step(&mut self, step: &Step) -> Option<Intent> {
        let mut intent = Intent::default();
        let session = |model: &Self, s: usize| pick(&model.sessions(), s);
        match step {
            Step::Terminal { s } => drop(self.terminal(session(self, *s)?)?),
            Step::Child { r } => self.child(pick(&self.resources(), *r)?)?,
            Step::Placed { s, beside } => drop(self.placed(session(self, *s)?, *beside)?),
            Step::Tabs { s, tabs, remote } => {
                let s = session(self, *s)?;
                let mut members = self.org().session(&s)?.members.clone().into_iter();
                let tabs: Vec<Vec<Vec<_>>> = tabs
                    .iter()
                    .map(|slots| {
                        (slots.iter())
                            .map(|size| members.by_ref().take(usize::from(*size)).collect())
                            .collect()
                    })
                    .collect();
                intent.rewrites = true;
                self.show(s, &tabs, *remote)?;
            }
            Step::Rewrite { s, aware } => self.rewrite(session(self, *s)?, *aware)?,
            Step::StaleWrite { s } => self.stale_write(session(self, *s)?)?,
            Step::Lock { s, g, locked } => {
                let s = session(self, *s)?;
                let ids: Vec<_> = self.layout(s).iter().map(|g| g.id).collect();
                intent.empties_locks = !locked;
                self.lock(s, pick(&ids, *g)?, *locked)?;
            }
            Step::Move { rs, s } => {
                intent.moves = true;
                self.move_to(&self.picked(rs), session(self, *s)?)?;
            }
            Step::Undo { n } => {
                let undo = pick(&self.moves, *n)?;
                let operation = self.operation()?;
                (intent.moves, intent.rewrites) = (true, true);
                self.send(Command::OrganizationUndo {
                    operation,
                    undo,
                    expected: Vec::new(),
                });
            }
            Step::Terminate { r } => {
                self.terminate(pick(&self.resources(), *r)?)?;
            }
            Step::Exit { r } => {
                intent.empties_locks = true;
                self.exit(pick(&self.resources(), *r)?);
            }
            Step::Kill { rs, tab: false } => drop(self.kill(&self.picked(rs)).await),
            Step::Kill { rs, tab: true } => {
                let ids = self.wires(&self.picked(rs));
                crate::runtime::commands::kill::handle_close_tab_resources(&self.state, &ids);
            }
            Step::Hold { rs, end } => {
                // One never started has no wire id to name it by.
                intent.hides = self.picked(rs);
                intent.hides.retain(|r| self.wire(*r).is_some());
                self.hold(&intent.hides, *end);
                if *end {
                    let session = |r| self.org().resource(r).map(|r| r.session);
                    self.closing.extend(intent.hides.iter().find_map(session));
                }
            }
            Step::Reopen { r } => {
                intent.rewrites = true;
                self.reopen(r.and_then(|r| pick(&self.resources(), r)));
            }
            Step::Expire => {
                intent.ends = std::mem::take(&mut self.closing);
                // As for a `SessionKill` below.
                intent.empties_locks = !intent.ends.is_empty();
                self.expire().await;
            }
            Step::SessionKill { s } => {
                let s = session(self, *s)?;
                intent.ends.push(s);
                // A child moved away from its pane still closes with it, in
                // whatever tab it is now ([`Fault::ChildMovedAlone`]).
                intent.empties_locks = true;
                let operation = self.operation()?;
                self.send(Command::SessionKill {
                    operation,
                    session: ow::session_key(s)?,
                });
            }
        }
        Some(intent)
    }

    /// Writing back what was just read changes nothing, whether or not the
    /// client knows slot tabs and locks.
    fn rewrite(&mut self, s: SessionKey, aware: bool) -> Option<()> {
        let read = self.read(s)?;
        let mut sent = read.document.clone();
        for group in &mut sent.groups {
            group.locked = false;
        }
        committed(self.write(&read, sent, aware)?);
        assert_eq!(self.read(s)?.document, read.document, "a rewrite edited");
        Some(())
    }

    /// A layout read before a peer's edit is refused and changes nothing.
    fn stale_write(&mut self, s: SessionKey) -> Option<()> {
        let read = self.read(s)?;
        let CommandResult::OkWith(_) = self.placed(s, None)? else {
            return None;
        };
        let before = self.org();
        let refused = self.write(&read, read.document.clone(), true)?;
        assert!(
            matches!(
                refused,
                CommandResult::Refused(WireRefusal::Conflict { .. })
            ),
            "{refused:?}"
        );
        assert_eq!(self.org(), before);
        Some(())
    }

    /// Run `step` and return the rules it broke.
    async fn judge(&mut self, step: &Step) -> Vec<Fault> {
        let before = self.org();
        let intent = self.send_step(step).await.unwrap_or_default();
        self.broken(&before, &intent)
    }
}

/// Whether the model still follows once a pane that is stopping, and is in a
/// locked tab, has the conversation bound to it moved to another tab.
fn a_child_leaves(model: &mut Model) -> Option<bool> {
    let s = model.session("one")?;
    let pane = *model.members("one").first()?;
    model.child(pane)?;
    let child = model.members("one").into_iter().find(|r| *r != pane)?;
    committed(model.show(s, &[vec![vec![pane], vec![child]]], false)?);
    model.terminate(pane)?;
    model.lock(s, [1; 16], true)?;
    let apart = [vec![vec![pane]], vec![vec![child]]];
    committed(model.show(s, &apart, false)?);
    Some(model.is_followed())
}

/// A conversation closes with the pane it is bound to, so once that is
/// stopping it no longer keeps a locked tab, and may be taken out of it.
#[test]
fn a_child_of_a_stopping_pane_may_leave_a_locked_tab() {
    run(async {
        tokio::time::pause();
        assert_eq!(a_child_leaves(&mut Model::new()), Some(true));
    });
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(256)
    })]

    #[test]
    fn every_command_keeps_the_rules(steps in proptest::collection::vec(step(), 0..60)) {
        run(async {
            tokio::time::pause();
            let mut model = Model::new();
            for step in &steps {
                let known = known(&model, step);
                let mut broken = model.judge(step).await;
                broken.retain(|fault| !known.contains(fault));
                assert!(broken.is_empty(), "{broken:?} after {step:?}");
                assert!(model.is_followed(), "the block model differs after {step:?}");
            }
        });
    }
}
