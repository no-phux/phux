//! Every step of the model in `blood/model/numbers.blood`, done to a server
//! with a real store. The model says which `@N` each pane has after it.

use std::error::Error;
use std::fmt::Write as _;
use std::future::ready;

use phux_core::{Actor, Op, TerminalLaunch};

use super::*;
use crate::model_walk::{Real, Step, walk_all};
use crate::runtime::{apps::terminal::test_support::terminal_state, startup::open_org_store};
use crate::state::TerminalTarget;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

struct Pane {
    key: phux_core::ResourceKey,
    number: Option<u32>,
}

struct Play {
    dir: tempfile::TempDir,
    state: SharedState,
    panes: Vec<Pane>,
}

fn open(dir: &tempfile::TempDir) -> Tested<SharedState> {
    let state = terminal_state();
    let path = dir.path().join("org.sqlite3");
    open_org_store(&state, &crate::OrgStoreLocation::Path(path))?;
    state.with_mut(ServerState::reserve_pane_ids);
    Ok(state)
}

impl Real for Play {
    fn start(&mut self) -> Tested {
        *self = Self::new()?;
        Ok(())
    }

    fn act(&mut self, step: &Step) -> impl Future<Output = Tested<bool>> {
        ready(self.does(step).map(|()| true))
    }

    fn seen(&mut self) -> Tested<String> {
        let mut out = "@".to_owned();
        for pane in &self.panes {
            let is_there = self.state.with(|s| s.registry().resource_id(&pane.key));
            match (is_there, pane.number) {
                (None, _) => out.push_str(",x"),
                (_, None) => out.push_str(",-"),
                (_, Some(number)) => write!(out, ",{number}")?,
            }
        }
        Ok(out)
    }
}

impl Play {
    fn new() -> Tested<Self> {
        let dir = tempfile::tempdir()?;
        let state = open(&dir)?;
        state.with_mut(ServerState::persist_first_start)?;
        Ok(Self {
            dir,
            state,
            panes: Vec::new(),
        })
    }

    fn does(&mut self, step: &Step) -> Tested {
        match step.act {
            'M' => self.make()?,
            'R' => self.relaunch(step.at)?,
            'G' => {
                let id = self.id(step.at)?;
                let number = self.state.with_mut(|s| s.idspace.intern_resource(id));
                self.panes[step.at].number = number.local_id();
            }
            'S' => self.save(step.at)?,
            'E' => {
                let id = self.id(step.at)?;
                let how = phux_core::ExitOutcome::exited(0);
                self.state.with_mut(|s| s.retire_record(id, how));
            }
            // Dropped without a stop.
            'C' => {
                self.state = open(&self.dir)?;
                self.panes.iter_mut().for_each(|pane| pane.number = None);
            }
            other => return Err(format!("no step is called {other}").into()),
        }
        Ok(())
    }

    fn id(&self, at: usize) -> Tested<phux_core::ids::ResourceId> {
        let id = self
            .state
            .with(|s| s.registry().resource_id(&self.panes[at].key));
        id.ok_or_else(|| "a pane that is gone".into())
    }

    fn make(&mut self) -> Tested {
        let name = format!("p{}", self.panes.len());
        let token = self.state.with_mut(|s| {
            let target = TerminalTarget::NewSession {
                name: &name,
                lifetime: phux_core::SessionLifetime::Persistent,
            };
            let keep = phux_core::ExitPolicy::Retain;
            let owner = Actor::owner();
            let made = s.create_terminal(target, TerminalLaunch::default(), keep, &owner);
            made.map(|(_, id)| s.activation_token(id))
        });
        let token = token.map_err(|refusal| refusal.to_string())?;
        let key = token.ok_or("no activation")?.resource;
        self.panes.push(Pane { key, number: None });
        Ok(())
    }

    /// The store learns the number, as it does with the first launch report.
    fn save(&self, at: usize) -> Tested {
        let id = self.id(at)?;
        let report = self.state.with_mut(|s| {
            let token = s.activation_token(id)?;
            let launch = TerminalLaunch {
                pane_id: self.panes[at].number,
                ..TerminalLaunch::default()
            };
            Some(s.commit_system(Op::ResourceLaunchReported {
                resource: token.resource,
                activation: token.activation,
                launch: phux_core::LaunchSpec::Terminal(launch),
            }))
        });
        let report = report.ok_or("no activation")?;
        report
            .map(drop)
            .map_err(|refusal| refusal.to_string().into())
    }

    fn relaunch(&self, at: usize) -> Tested {
        let id = self.id(at)?;
        let done = self.state.with_mut(|s| {
            let before = s.activation_token(id)?;
            s.activation_ended(before, phux_core::ExitOutcome::exited(0), false);
            let expected = s.registry().record(id)?.revision;
            Some(s.commit_system(Op::ResourceRelaunch {
                resource: before.resource,
                expected,
                launch: None,
            }))
        });
        let done = done.ok_or("no record")?;
        done.map(drop).map_err(|refusal| refusal.to_string().into())
    }
}

#[test]
fn the_server_numbers_its_panes_as_the_model_says() -> Tested {
    run(async { walk_all(&mut Play::new()?, include_str!("numbers.graph")).await })
}
