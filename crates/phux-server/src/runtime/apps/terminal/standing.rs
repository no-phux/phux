//! Standing mirrors (`[[mirrors]]`, `docs/resource-kinds.md#standing-mirrors`)
//! and producers (`[[producers]]`, `docs/resource-kinds.md#standing-producers`).
//!
//! One task keeps each entry's command running in a pane of its own
//! ephemeral session: an exited pane is replaced after a backoff, a hot
//! upgrade's carried pane is adopted, one whose binary was replaced since it
//! started is restarted, and a config reload closes removed entries and
//! restarts changed ones. It touches only panes it started: a person's
//! session that happens to have an entry's name, or their split beside a
//! producer, is left alone. On macOS the pane only holds the session and Rune
//! runs the mirror into it, so the TCC prompts are Rune's.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use phux_config::mirror::MIRROR_SESSION_PREFIX;
use phux_config::{MirrorConfigEntry, ProducerConfigEntry};
use phux_core::{LaunchSpec, PrincipalId, Resource, ResourceKey, SessionKey};
use phux_terminal_api::actor::TerminalResource as _;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::runtime::commands::terminal::seed::{
    SpawnOwnership, seed_session, spawn_pane_with_pty_and_colors,
};
use crate::runtime::commands::terminal::spawn::launch_of;
use crate::runtime::commands::{SeedOrigin, SpawnAttribution};
use crate::runtime::standing::{MirrorSource, Slot, StandingEntries, StandingHandle, TICK};
use crate::state::{ServerState, SharedState};

/// What a macOS mirror session's pane runs while Rune mirrors into it.
const MACOS_HOLDER: &str = "echo 'The phux app keeps this mirror: macOS gives Screen Recording to the app that captures. Keep it open.'; exec tail -f /dev/null";

/// One entry: its restart bookkeeping and the pane that runs it.
#[derive(Debug, Default)]
struct Unit {
    slot: Slot,
    own: Option<Own>,
    /// Why the last start failed.
    failed: Option<String>,
}

/// A pane this supervisor started, or recognized as its predecessor's, and
/// the session it was started in. The session's name proves nothing: anyone
/// may use it.
#[derive(Debug, Clone, Copy)]
struct Own {
    session: SessionKey,
    pane: ResourceKey,
}

/// The entries and what runs for them. The supervisor's own pass and a reload
/// that reports what it did share it.
#[derive(Default)]
struct Standing {
    entries: StandingEntries,
    running: BTreeMap<String, Unit>,
}

/// Start the supervisor for `source` on the current `LocalSet`.
pub(crate) fn install(state: &SharedState, source: &MirrorSource, root_token: &CancellationToken) {
    let wake = Arc::new(Notify::new());
    let mut standing = Standing::default();
    let _ = standing.read(source);
    let standing = Arc::new(Mutex::new(standing));
    let reload = {
        let (standing, source, root_token) = (standing.clone(), source.clone(), root_token.clone());
        move |state: &SharedState| {
            let mut standing = standing.lock().unwrap_or_else(PoisonError::into_inner);
            let mut kept: Vec<_> = standing.read(&source).err().into_iter().collect();
            standing.retry_failed();
            kept.extend(standing.pass(state, &BTreeSet::new(), &root_token));
            kept
        }
    };
    let handle = StandingHandle::new(wake.clone(), reload);
    state.with_mut(|s| s.set_standing(handle));
    tokio::task::spawn_local(supervise(state.clone(), standing, wake, root_token.clone()));
}

async fn supervise(
    state: SharedState,
    standing: Arc<Mutex<Standing>>,
    wake: Arc<Notify>,
    root_token: CancellationToken,
) {
    let lock = || standing.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        let recognized = {
            let standing = lock();
            recognized(&standing.running, &standing.wanted(&state).0)
        };
        let outdated = outdated(&state, recognized).await;
        let _ = lock().pass(&state, &outdated, &root_token);
        tokio::select! {
            () = root_token.cancelled() => return,
            () = tokio::time::sleep(TICK) => {}
            () = wake.notified() => {}
        }
    }
}

impl Standing {
    /// Take the entries `source` names now, or keep these and say why.
    fn read(&mut self, source: &MirrorSource) -> Result<(), String> {
        match source.read() {
            Ok(entries) => {
                if cfg!(target_os = "macos") && !entries.0.is_empty() {
                    info!(
                        "[[mirrors]]: a macOS server cannot hold Screen Recording access; the desktop app runs the mirrors into their sessions while it is open"
                    );
                }
                self.entries = entries;
                Ok(())
            }
            Err(error) => {
                warn!(%error, "[[mirrors]] reload failed; keeping the running mirrors");
                Err(format!("mirrors and producers: {error}"))
            }
        }
    }

    /// Owe no wait for a start that failed: a reload may follow its repair.
    fn retry_failed(&mut self) {
        for unit in self.running.values_mut() {
            if unit.failed.take().is_some() {
                unit.slot = Slot::default();
            }
        }
    }

    /// Every standing session to keep, and the entries that ask for none.
    fn wanted(&self, state: &SharedState) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
        let mirrors = state.with_mut(|s| {
            s.mirror_demand_mut().config.clone_from(&self.entries.0);
            s.mirror_demand().wanted()
        });
        units(&mirrors, &self.entries.1)
    }

    /// Bring what runs in line with the entries. Returns every entry that
    /// could not be, with the reason.
    fn pass(
        &mut self,
        state: &SharedState,
        outdated: &BTreeSet<String>,
        root_token: &CancellationToken,
    ) -> Vec<String> {
        let (wanted, mut kept) = self.wanted(state);
        let running = &mut self.running;
        kept.extend(tick(
            state,
            wanted,
            running,
            outdated,
            Instant::now(),
            root_token,
        ));
        kept
    }
}

/// Every standing session to keep, by name, with the argv it runs, and why any
/// entry asks for none; a first word `phux` is this server's own binary.
pub(crate) fn units(
    mirrors: &[MirrorConfigEntry],
    producers: &[ProducerConfigEntry],
) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
    let mut skipped = Vec::new();
    let mirrors = mirrors.iter().map(|entry| {
        let mut argv = vec!["phux".to_owned()];
        argv.extend(entry.args());
        (entry.session_name(), argv)
    });
    let producers = producers
        .iter()
        .map(|entry| (entry.session_name(), entry.command.clone()));
    let mut wanted = BTreeMap::new();
    for (name, argv) in mirrors.chain(producers) {
        if argv.first().is_none_or(String::is_empty) {
            skipped.push(format!("{name}: the entry has no command"));
        } else if wanted.insert(name.clone(), argv).is_some() {
            skipped.push(format!(
                "{name}: two entries use this session; the last one runs"
            ));
        }
    }
    (wanted, skipped)
}

/// The panes running this server's `phux` that it recognized rather than
/// started, by entry.
fn recognized(
    running: &BTreeMap<String, Unit>,
    wanted: &BTreeMap<String, Vec<String>>,
) -> Vec<(String, Own)> {
    let is_phux = |name: &String| {
        wanted
            .get(name)
            .and_then(|argv| argv.first())
            .is_some_and(|word| word == "phux")
            && !(cfg!(target_os = "macos") && name.starts_with(MIRROR_SESSION_PREFIX))
    };
    running
        .iter()
        .filter(|(name, unit)| is_phux(name) && !unit.slot.was_started())
        .filter_map(|(name, unit)| Some((name.clone(), unit.own?)))
        .collect()
}

/// The entries among `recognized` whose process runs a binary replaced since
/// it started.
async fn outdated(state: &SharedState, recognized: Vec<(String, Own)>) -> BTreeSet<String> {
    let Ok(installed) = state.with(|s| s.config().native_host_executable()) else {
        return BTreeSet::new();
    };
    let mut outdated = BTreeSet::new();
    for (name, own) in recognized {
        let Some(terminal) = terminal(state, own) else {
            continue;
        };
        let process = crate::runtime::commands::terminal::query_process_facet(&terminal).await;
        let Some(child) = process.and_then(|p| p.exit.is_none().then_some(p.child?)) else {
            continue;
        };
        if phux_resource::proc_query::runs_replaced_executable(child.pid, &installed) == Some(true)
        {
            outdated.insert(name);
        }
    }
    outdated
}

/// The handle of the pane `own` names.
fn terminal(state: &SharedState, own: Own) -> Option<phux_terminal_api::actor::TerminalHandle> {
    state.with(|s| {
        let pane = s.registry().resource_id(&own.pane)?;
        s.resources().handle(pane)?.terminal().ok().cloned()
    })
}

/// Stop what no entry asks for, replace what is not what its entry says, and
/// start what does not run. Returns each entry that does not run, with why.
fn tick(
    state: &SharedState,
    wanted: BTreeMap<String, Vec<String>>,
    running: &mut BTreeMap<String, Unit>,
    outdated: &BTreeSet<String>,
    now: Instant,
    root_token: &CancellationToken,
) -> Vec<String> {
    running.retain(|name, unit| {
        let keep = wanted.contains_key(name);
        if !keep && let Some(own) = unit.own.filter(|own| named(state, *own, name)) {
            info!(session = %name, "standing session removed from config; stopping it");
            stop(state, own);
        }
        keep
    });
    let mut down = Vec::new();
    for (name, args) in wanted {
        let unit = running.entry(name.clone()).or_default();
        if unit.own.is_none_or(|own| !named(state, own, &name)) {
            unit.own = adopt(state, &name, &args);
        }
        let mut alive = unit.own.filter(|own| state.with(|s| is_live(s, *own)));
        // A reload may have started another pane since `outdated` looked.
        let replaced = outdated.contains(&name) && !unit.slot.was_started();
        if let Some(own) = alive
            && (replaced || !unit.is_current(state, own, &name, &args))
        {
            if replaced {
                info!(session = %name, "standing session runs a replaced phux binary; restarting it");
            } else {
                info!(session = %name, "standing mirror changed; restarting it");
            }
            stop(state, own);
            alive = None;
            unit.slot = Slot::default();
        } else if unit.slot.changed(&args) {
            // What failed was the command before the edit: no wait is owed.
            unit.slot = Slot::default();
        }
        if unit.slot.due(alive.is_some(), now) {
            unit.slot.started(now, args.clone());
            unit.failed = None;
            match start(state, &name, args, unit.own, root_token) {
                Ok(own) => {
                    alive = Some(own);
                    unit.own = alive;
                }
                Err(error) => {
                    warn!(session = %name, %error, "standing mirror failed to start");
                    unit.failed = Some(error);
                }
            }
        }
        if alive.is_none() {
            let why = unit
                .failed
                .as_deref()
                .unwrap_or("it ended and waits to be started again");
            down.push(format!("{name}: {why}"));
        }
    }
    down
}

impl Unit {
    /// Whether `own` runs what the entry says. A pane this supervisor started
    /// is held to the arguments it was started with, a recognized one to the
    /// command it was launched with.
    fn is_current(&self, state: &SharedState, own: Own, name: &str, args: &[String]) -> bool {
        if self.slot.was_started() {
            return !self.slot.changed(args);
        }
        // Without the server's binary nothing better could be started.
        let Ok(wanted) = command(state, name, args.to_vec()) else {
            return true;
        };
        let phux = args.first().is_some_and(|word| word == "phux");
        state.with(|s| {
            let pane = s.org().resource(&own.pane);
            pane.and_then(launched)
                .is_some_and(|argv| same_command(argv, &wanted, phux))
        })
    }
}

/// The command a pane was launched with.
fn launched(pane: &Resource) -> Option<&[String]> {
    match &pane.launch {
        Some(LaunchSpec::Terminal(launch)) => Some(&launch.argv),
        _ => None,
    }
}

/// Whether `own`'s session still exists under `name`. One a person renamed
/// is theirs.
fn named(state: &SharedState, own: Own, name: &str) -> bool {
    state.with(|s| {
        s.org()
            .session_by_name(name)
            .is_some_and(|session| session.key == own.session)
    })
}

/// The pane an earlier supervisor started for this entry, found after a hot
/// upgrade or a cold start. It is ours when the server itself created it in the
/// throwaway session `name`, whatever it runs: the entry may have been edited
/// since. A person's session never matches, because they created its pane.
fn adopt(state: &SharedState, name: &str, args: &[String]) -> Option<Own> {
    let wanted = command(state, name, args.to_vec()).ok();
    let phux = args.first().is_some_and(|word| word == "phux");
    // Servers before this one also recorded the shell `phux attach` starts in
    // a new session as their own.
    let shell = crate::runtime::apps::terminal::launch::named_session_command(
        state,
        name,
        None,
        None,
        BTreeMap::new(),
    );
    let shell = launch_of(Some(&shell)).argv;
    state.with(|s| {
        let org = s.org();
        let session = org.session_by_name(name)?;
        let ephemeral = session.lifetime == phux_core::SessionLifetime::Ephemeral;
        let panes = session.members.iter().filter_map(|key| org.resource(key));
        panes
            .filter(|pane| pane.provenance.created_by.principal == PrincipalId::System)
            .filter(|pane| {
                launched(pane).is_some_and(|argv| {
                    let wanted = wanted.as_ref();
                    (ephemeral && argv != shell)
                        || wanted.is_some_and(|wanted| same_command(argv, wanted, phux))
                })
            })
            .map(|pane| Own {
                session: session.key,
                pane: pane.key,
            })
            .max_by_key(|own| is_live(s, *own))
    })
}

/// Whether two launches run the same command. The server's own binary may
/// have moved in an update.
fn same_command(launched: &[String], wanted: &[String], ours: bool) -> bool {
    let (Some((old, old_args)), Some((new, new_args))) =
        (launched.split_first(), wanted.split_first())
    else {
        return false;
    };
    let file = |path: &str| {
        std::path::Path::new(path)
            .file_name()
            .map(ToOwned::to_owned)
    };
    old_args == new_args && (old == new || (ours && file(old) == file(new)))
}

/// Whether `own`'s process still runs, in the session it was started in.
fn is_live(s: &ServerState, own: Own) -> bool {
    s.org()
        .resource(&own.pane)
        .is_some_and(|pane| pane.session == own.session)
        && s.registry().resource_id(&own.pane).is_some_and(|pane| {
            s.resources().handle(pane).is_some() && s.retained().exit(pane).is_none()
        })
}

/// Close the entry's pane; its ephemeral session goes with the last.
fn stop(state: &SharedState, own: Own) {
    state.with_mut(|s| {
        if !is_live(s, own) {
            return;
        }
        let Some(pane) = s.registry().resource_id(&own.pane) else {
            return;
        };
        s.mark_terminating(pane);
        let _ = s.mark_and_cancel(
            &[pane],
            phux_protocol::wire::frame::CloseReason::Killed,
            crate::state::CloseAttribution::default(),
        );
    });
}

/// What the entry `name` with `args` runs.
fn command(state: &SharedState, name: &str, args: Vec<String>) -> Result<Vec<String>, String> {
    if cfg!(target_os = "macos") && name.starts_with(MIRROR_SESSION_PREFIX) {
        // `phux agent surface standing` (Rune's child) mirrors into this pane.
        return Ok(["/bin/sh", "-c", MACOS_HOLDER].map(str::to_owned).into());
    }
    if args.first().is_none_or(|word| word != "phux") {
        return Ok(args);
    }
    let exe = state
        .with(|s| s.config().native_host_executable())
        .map_err(|err| err.to_string())?;
    let mut command = vec![exe.to_string_lossy().into_owned()];
    command.extend(args.into_iter().skip(1));
    Ok(command)
}

/// Start the mirror in a new session `name`, or in the existing one a
/// retained exit or a cold start left behind, after removing its ended panes.
/// A session of that name that is not `own`'s is a person's: nothing starts
/// in it.
fn start(
    state: &SharedState,
    name: &str,
    args: Vec<String>,
    own: Option<Own>,
    root_token: &CancellationToken,
) -> Result<Own, String> {
    if own.is_none() && state.with(|s| s.org().session_by_name(name).is_some()) {
        return Err(format!(
            "a session named {name} already exists and was not started for this entry; rename it"
        ));
    }
    let command = command(state, name, args)?;
    let cmd = crate::runtime::apps::terminal::launch::named_session_command(
        state,
        name,
        Some(command),
        None,
        BTreeMap::new(),
    );
    let scrollback = state.with(|s| s.config().scrollback);
    let existing = state.with_mut(|s| {
        // A cold start leaves the previous run's ended panes in the session.
        let session = s.sessions().find_by_name(name)?;
        let ended: Vec<_> = s
            .registry()
            .session(session)?
            .members
            .iter()
            .filter(|key| {
                s.registry()
                    .resource_id(key)
                    .is_none_or(|id| s.resources().handle(id).is_none())
            })
            .copied()
            .collect();
        for resource in ended {
            if let Err(refusal) = s.commit_system(phux_core::Op::ResourceRemove { resource }) {
                warn!(session = %name, %refusal, "an ended standing mirror pane was not removed");
            }
        }
        s.sessions().find_by_name(name)
    });
    let started = match existing {
        Some(session) => spawn_pane_with_pty_and_colors(
            state,
            &SpawnOwnership::Session(session),
            cmd,
            scrollback,
            root_token,
            None,
            None,
            None,
            SpawnAttribution::default(),
        )
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "its session refused the pane".to_owned())?,
        None => seed_session(
            state,
            name,
            Some(cmd),
            scrollback,
            root_token,
            None,
            SeedOrigin {
                lifetime: phux_core::SessionLifetime::Ephemeral,
                ..SeedOrigin::default()
            },
        )
        .map_err(|err| err.to_string())?,
    };
    info!(session = %name, "standing mirror started");
    state
        .with(|s| {
            let pane = s.registry().record(started)?;
            Some(Own {
                session: pane.session,
                pane: pane.key,
            })
        })
        .ok_or_else(|| "its pane ended at once".to_owned())
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
