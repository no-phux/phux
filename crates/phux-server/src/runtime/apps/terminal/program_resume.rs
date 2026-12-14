//! OSC 7577 records on a pane's launch spec, and the global index `phux ls -l`
//! and `phux restore --dry-run` read. The per-pane token never enters either.

use phux_core::{LaunchSpec, ProgramResume, ProgramResumeUpdate};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{PROGRAM_RESUME_INDEX_KEY, Scope};
use tokio::sync::mpsc;

use crate::state::{ServerState, SharedState};

/// How long an owner may look exited before the record is dropped, so a
/// process that dies with the terminal can still be resumed.
const OWNER_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// Apply each report, and drop a record whose owner has been gone for [`OWNER_GRACE`].
pub(in crate::runtime) fn spawn_drain(
    state: SharedState,
    terminal: ResourceId,
    mut rx: mpsc::UnboundedReceiver<ProgramResumeUpdate>,
) {
    tokio::task::spawn_local(async move {
        let mut gone_since = None;
        loop {
            tokio::select! {
                update = rx.recv() => {
                    let Some(update) = update else { break };
                    state.with_mut(|server| apply(server, &terminal, update));
                }
                () = tokio::time::sleep(std::time::Duration::from_millis(500)) => {
                    state.with_mut(|server| {
                        watch_owner(server, &terminal, &mut gone_since);
                    });
                }
            }
        }
    });
}

fn apply(server: &mut ServerState, terminal: &ResourceId, update: ProgramResumeUpdate) {
    if server.shutting_down() || !server.config().restore.program_resume {
        return;
    }
    let changed = match update {
        ProgramResumeUpdate::Put(record) => put(server, terminal, record),
        ProgramResumeUpdate::Clear { pid } => clear(server, terminal, pid),
    };
    if changed {
        publish_program_resumes(server);
    }
}

fn put(server: &mut ServerState, terminal: &ResourceId, mut record: ProgramResume) -> bool {
    if !record.is_valid() {
        return false;
    }
    if record.trusted {
        record.env = owner_env(&record, &server.config().restore.program_env_names());
    }
    let stale = current(server, terminal)
        .is_some_and(|stored| stored.pid == record.pid && record.time < stored.time);
    if stale {
        return false;
    }
    super::resume::update_launch(server, terminal, |launch| {
        settle(launch);
        launch.program_resume = Some(Box::new(record));
    })
    .is_ok()
}

/// The owner's `names`, read only while `record.pid` is still that process.
fn owner_env(record: &ProgramResume, names: &[&str]) -> Vec<(String, String)> {
    let Ok(pid) = i32::try_from(record.pid) else {
        return Vec::new();
    };
    if phux_resource::proc_query::process_start_time(pid) != Some(record.started) {
        return Vec::new();
    }
    phux_resource::proc_query::process_env(pid, names).unwrap_or_default()
}

fn clear(server: &mut ServerState, terminal: &ResourceId, pid: u32) -> bool {
    let matches = current(server, terminal).is_some_and(|stored| stored.pid == pid);
    if !matches {
        return false;
    }
    super::resume::update_launch(server, terminal, |launch| {
        settle(launch);
        launch.program_resume = None;
    })
    .is_ok()
}

/// A resumed command's pane continues as its shell, so once its tried record
/// is replaced or cleared a later restore starts that shell, not the argv.
fn settle(launch: &mut phux_core::TerminalLaunch) {
    if launch
        .program_resume
        .as_ref()
        .is_some_and(|record| record.tried && record.argv == launch.argv)
    {
        launch.argv.clear();
        launch.env.clear();
    }
}

fn current(server: &ServerState, terminal: &ResourceId) -> Option<ProgramResume> {
    let id = server.idspace.resource_from_wire(terminal)?;
    let record = server.registry().record(id)?;
    match record.launch.as_ref() {
        Some(LaunchSpec::Terminal(launch)) => launch.program_resume.as_deref().cloned(),
        _ => None,
    }
}

fn watch_owner(
    server: &mut ServerState,
    terminal: &ResourceId,
    gone_since: &mut Option<std::time::Instant>,
) {
    let Some(record) = current(server, terminal) else {
        *gone_since = None;
        return;
    };
    if !owner_gone(&record) {
        *gone_since = None;
        return;
    }
    let since = gone_since.get_or_insert_with(std::time::Instant::now);
    if since.elapsed() >= OWNER_GRACE && clear(server, terminal, record.pid) {
        *gone_since = None;
        publish_program_resumes(server);
    }
}

fn owner_gone(record: &ProgramResume) -> bool {
    let Ok(pid) = i32::try_from(record.pid) else {
        return true;
    };
    phux_resource::proc_query::process_start_time(pid)
        .is_none_or(|started| record.started != 0 && started != record.started)
}

/// Republish every pane's escaped resume command. The token is not in the record.
pub(in crate::runtime) fn publish_program_resumes(server: &mut ServerState) {
    let mut index = serde_json::Map::new();
    for resource in server.org().resources() {
        let Some(LaunchSpec::Terminal(launch)) = resource.launch.as_ref() else {
            continue;
        };
        let Some(record) = launch
            .program_resume
            .as_ref()
            .filter(|record| record.is_valid())
        else {
            continue;
        };
        index.insert(
            resource.key.to_string(),
            serde_json::json!({
                "command": record.escaped_command(),
                "trusted": record.trusted,
                "tried": record.tried,
            }),
        );
    }
    let bytes = serde_json::to_vec(&index).unwrap_or_else(|_| b"{}".to_vec());
    server.metadata_set(&Scope::Global, PROGRAM_RESUME_INDEX_KEY, bytes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_core::{Actor, ExitPolicy, TerminalLaunch};

    fn record(trusted: bool) -> ProgramResume {
        ProgramResume {
            argv: vec!["nvim".into(), "-S".into(), "/tmp/session.vim".into()],
            cwd: Some("/tmp".into()),
            pid: 7,
            started: 1,
            uid: rustix::process::geteuid().as_raw(),
            time: 1_795_543_200,
            tried: false,
            trusted,
            env: Vec::new(),
        }
    }

    fn saved(state: &SharedState, pane: phux_core::ids::ResourceId) -> Option<ProgramResume> {
        state.with(|server| {
            match server
                .registry()
                .record(pane)
                .and_then(|record| record.launch.clone())
            {
                Some(LaunchSpec::Terminal(launch)) => launch.program_resume.as_deref().cloned(),
                _ => None,
            }
        })
    }

    #[test]
    fn a_report_is_stored_and_config_off_stores_nothing_and_the_token_is_absent() {
        let state = SharedState::new();
        let pane = state.with_mut(|server| {
            server.config_mut().restore.program_resume = true;
            let (_, id) = server
                .create_terminal(
                    crate::state::TerminalTarget::NewSession {
                        name: "resume",
                        lifetime: phux_core::SessionLifetime::Persistent,
                    },
                    TerminalLaunch::default(),
                    ExitPolicy::Retain,
                    &Actor::owner(),
                )
                .expect("create");
            id
        });
        let wire = state.with_mut(|server| server.idspace.intern_resource(pane));
        let secret = "token-must-not-leak";
        state.with_mut(|server| {
            apply(server, &wire, ProgramResumeUpdate::Put(record(true)));
        });
        let stored = saved(&state, pane).expect("record");
        assert!(stored.trusted);
        assert!(!format!("{stored:?}").contains(secret));
        state.with(|server| {
            let value = server
                .metadata()
                .get(&Scope::Global, PROGRAM_RESUME_INDEX_KEY)
                .unwrap_or_default();
            let text = String::from_utf8_lossy(&value);
            assert!(text.contains("nvim"));
            assert!(!text.contains(secret));
            let launch = serde_json::to_string(&stored).expect("json");
            assert!(!launch.contains(secret));
        });
        state.with_mut(|server| {
            server.config_mut().restore.program_resume = false;
            apply(server, &wire, ProgramResumeUpdate::Put(record(false)));
        });
        assert!(saved(&state, pane).expect("unchanged").trusted);
    }

    #[test]
    fn a_resumed_pane_becomes_its_shell_once_its_record_changes() {
        let state = SharedState::new();
        let mut tried = record(true);
        tried.tried = true;
        tried.env = vec![("CLAUDE_CONFIG_DIR".into(), "/tmp/x".into())];
        let resumed = TerminalLaunch {
            argv: tried.argv.clone(),
            env: tried.env.clone(),
            program_resume: Some(Box::new(tried)),
            ..TerminalLaunch::default()
        };
        let (pane, wire) = state.with_mut(|server| {
            server.config_mut().restore.program_resume = true;
            let (_, id) = server
                .create_terminal(
                    crate::state::TerminalTarget::NewSession {
                        name: "resumed",
                        lifetime: phux_core::SessionLifetime::Persistent,
                    },
                    resumed,
                    ExitPolicy::Retain,
                    &Actor::owner(),
                )
                .expect("create");
            (id, server.idspace.intern_resource(id))
        });
        let launch = |state: &SharedState| {
            state.with(
                |server| match server.registry().record(pane)?.launch.clone() {
                    Some(LaunchSpec::Terminal(launch)) => Some(launch),
                    _ => None,
                },
            )
        };
        state.with_mut(|server| apply(server, &wire, ProgramResumeUpdate::Clear { pid: 7 }));
        let settled = launch(&state).unwrap();
        assert!(settled.argv.is_empty() && settled.env.is_empty());
        assert!(settled.program_resume.is_none());
    }

    /// Linux only: macOS hides a platform binary's environment, `/bin/sh`'s too.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_trusted_report_keeps_only_the_listed_environment_of_its_owner()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::io::Read as _;
        use std::process::Stdio;

        let state = SharedState::new();
        let (pane, wire) = state.with_mut(|server| {
            server.config_mut().restore.program_resume = true;
            server.config_mut().restore.program_env = vec!["AGENT_PROFILE".into()];
            let (_, id) = server
                .create_terminal(
                    crate::state::TerminalTarget::NewSession {
                        name: "env",
                        lifetime: phux_core::SessionLifetime::Persistent,
                    },
                    TerminalLaunch::default(),
                    ExitPolicy::Retain,
                    &Actor::owner(),
                )
                .expect("create");
            (id, server.idspace.intern_resource(id))
        });
        // Read /proc only after exec. Keep that same shell blocked in a
        // builtin so a second exec cannot race the environment snapshot.
        let mut owner = std::process::Command::new("/bin/sh")
            .args(["-c", "echo ready; read _"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .env_clear()
            .env("CLAUDE_CONFIG_DIR", "/tmp/x")
            .env("AGENT_PROFILE", "kept")
            .env("UNLISTED_SECRET", "dropped")
            .spawn()?;
        let mut ready = [0; 6];
        owner
            .stdout
            .take()
            .ok_or("missing owner stdout")?
            .read_exact(&mut ready)?;
        assert_eq!(&ready, b"ready\n");
        let pid = owner.id();
        let mut report = record(true);
        report.pid = pid;
        report.started = phux_resource::proc_query::process_start_time(i32::try_from(pid)?)
            .ok_or("missing owner start time")?;
        state.with_mut(|server| apply(server, &wire, ProgramResumeUpdate::Put(report.clone())));
        let kept = saved(&state, pane).unwrap().env;
        report.trusted = false;
        report.time += 1;
        state.with_mut(|server| apply(server, &wire, ProgramResumeUpdate::Put(report)));
        let untrusted = saved(&state, pane).unwrap().env;
        owner.wait()?;
        assert_eq!(
            kept,
            [
                ("CLAUDE_CONFIG_DIR".to_owned(), "/tmp/x".to_owned()),
                ("AGENT_PROFILE".to_owned(), "kept".to_owned()),
            ]
        );
        assert!(untrusted.is_empty(), "an untrusted report carries nothing");
        Ok(())
    }

    #[test]
    fn an_older_time_is_ignored_and_clear_removes_only_that_owner() {
        let state = SharedState::new();
        let (pane, wire) = state.with_mut(|server| {
            server.config_mut().restore.program_resume = true;
            let (_, id) = server
                .create_terminal(
                    crate::state::TerminalTarget::NewSession {
                        name: "clock",
                        lifetime: phux_core::SessionLifetime::Persistent,
                    },
                    TerminalLaunch::default(),
                    ExitPolicy::Retain,
                    &Actor::owner(),
                )
                .expect("create");
            let wire = server.idspace.intern_resource(id);
            (id, wire)
        });
        state.with_mut(|server| apply(server, &wire, ProgramResumeUpdate::Put(record(true))));
        let mut older = record(true);
        older.time -= 1;
        state.with_mut(|server| apply(server, &wire, ProgramResumeUpdate::Put(older)));
        assert_eq!(saved(&state, pane).unwrap().time, record(true).time);
        state.with_mut(|server| apply(server, &wire, ProgramResumeUpdate::Clear { pid: 8 }));
        assert!(saved(&state, pane).is_some());
        state.with_mut(|server| apply(server, &wire, ProgramResumeUpdate::Clear { pid: 7 }));
        assert!(saved(&state, pane).is_none());
    }
}
