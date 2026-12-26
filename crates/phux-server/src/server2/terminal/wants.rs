//! What the program in a terminal says of how to start it again: a signed
//! report (OSC 7577), or a token in the older way (OSC 7501).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_config::RestoreCfg;
use phux_core::{ProgramResume, ProgramResumeUpdate, ResumeToken};
use phux_resource::proc_query::{process_env, process_start_time};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use super::last::Last;
use super::lock;
use super::run::Told;

/// How often it is looked whether the program is still there.
const LOOKS_EVERY: Duration = Duration::from_millis(500);

/// How long it may be gone before it counts as having ended by itself. It
/// may have ended with its terminal, and is then to be started again.
const GOES_WITHIN: Duration = Duration::from_secs(2);

/// Hears it, and the program's end.
#[derive(Debug)]
pub(super) struct Wants {
    /// None once the engine is gone.
    token: Option<watch::Receiver<Option<ResumeToken>>>,
    program: mpsc::UnboundedReceiver<ProgramResumeUpdate>,
    /// What of its environment is kept, by name.
    env: Vec<String>,
    /// Since when the program that said it last is gone.
    gone: Option<Instant>,
    /// When it is looked for next.
    looks: Instant,
}

/// One change of it.
#[derive(Debug)]
pub(super) enum Want {
    Token(Option<ResumeToken>),
    Program(ProgramResumeUpdate),
}

impl Want {
    /// Note it, for the next run.
    pub(super) fn note(self, last: &mut Last) {
        match self {
            Self::Token(token) => last.asks(token),
            Self::Program(update) => last.wants(update),
        }
    }
}

impl Wants {
    pub(super) fn new(
        token: watch::Receiver<Option<ResumeToken>>,
        program: mpsc::UnboundedReceiver<ProgramResumeUpdate>,
        restore: &RestoreCfg,
    ) -> Self {
        let env = restore.program_env_names().into_iter();
        Self {
            token: Some(token),
            program,
            env: env.map(str::to_owned).collect(),
            gone: None,
            looks: Instant::now(),
        }
    }

    /// The next change. A call that is dropped loses nothing.
    pub(super) async fn next(&mut self, told: &Arc<Mutex<Told>>) -> Want {
        loop {
            let token = async {
                match &mut self.token {
                    Some(token) => token.changed().await.is_ok(),
                    None => std::future::pending().await,
                }
            };
            let had = lock(told).last.now().program.clone();
            let looks = self.looks;
            let look = async {
                match &had {
                    Some(_) => tokio::time::sleep_until(looks).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                is_there = token => {
                    let said = self.token.as_mut().filter(|_| is_there);
                    let said = said.map(|token| token.borrow_and_update().clone());
                    let Some(said) = said else {
                        self.token = None;
                        continue;
                    };
                    return Want::Token(said);
                }
                Some(update) = self.program.recv() => return Want::Program(self.with_env(update)),
                () = look => {
                    self.looks = Instant::now() + LOOKS_EVERY;
                    if let Some(over) = had.and_then(|had| self.over(&had)) {
                        return Want::Program(over);
                    }
                }
            }
        }
    }

    /// Keep what the config names of the environment of the program, while it
    /// is still that one.
    fn with_env(&self, update: ProgramResumeUpdate) -> ProgramResumeUpdate {
        let ProgramResumeUpdate::Put(record) = update else {
            return update;
        };
        let names: Vec<_> = self.env.iter().map(String::as_str).collect();
        let pid = pid(&record).filter(|_| record.trusted && !is_gone(&record));
        let env = pid.and_then(|pid| process_env(pid, &names));
        ProgramResumeUpdate::Put(ProgramResume {
            env: env.unwrap_or_default(),
            ..record
        })
    }

    /// Whether its program ended and its terminal did not.
    fn over(&mut self, had: &ProgramResume) -> Option<ProgramResumeUpdate> {
        if !is_gone(had) {
            self.gone = None;
            return None;
        }
        let since = *self.gone.get_or_insert_with(Instant::now);
        if since.elapsed() < GOES_WITHIN {
            return None;
        }
        self.gone = None;
        Some(ProgramResumeUpdate::Clear { pid: had.pid })
    }
}

fn pid(record: &ProgramResume) -> Option<i32> {
    i32::try_from(record.pid).ok()
}

fn is_gone(record: &ProgramResume) -> bool {
    let started = pid(record).and_then(process_start_time);
    started.is_none_or(|started| record.started != 0 && started != record.started)
}
