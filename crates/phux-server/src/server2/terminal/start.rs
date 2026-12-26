//! What a terminal is started with.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use phux_core::block::{BlockKey, FlavorName, Opaque, RunId};
use phux_core::{LaunchSpec, LaunchStage, TerminalLaunch};
use phux_resource::creator::{
    BlockPort, MAX_DIRECTORY_BYTES, Refused, Review, Size, SizeUnit, Start, StartFailed,
    StartSummary, Started, Status,
};
use phux_terminal_api::launch::{
    DEFAULT_TERM, LaunchCommand, apply_server_socket, apply_term, default_shell_command,
};
use phux_terminal_api::{
    EngineBuild, EngineBundle, EngineReports, EngineSource, TerminalActorError,
};
use tokio_util::sync::CancellationToken;

use super::last::{self, Last};
use super::run::{Before, Run, Told};
use super::{COMMAND, OPTIONS, Terminals, lock};

/// The size until someone shows it.
const COLS: u16 = 80;
const ROWS: u16 = 24;

/// Events of the engine that may wait. It says of itself what it dropped.
const EVENTS: usize = 64;

/// What the options say. No bytes is the shell.
fn launch(flavor: &str, options: &Opaque) -> Result<TerminalLaunch, String> {
    if *options.format != *OPTIONS {
        return Err(format!("a terminal's options are {OPTIONS}"));
    }
    let launch = if options.bytes.is_empty() {
        TerminalLaunch::default()
    } else {
        match serde_json::from_slice(&options.bytes) {
            Ok(LaunchSpec::Terminal(launch)) => launch,
            Ok(_) => return Err("the options are for something else".to_owned()),
            Err(why) => return Err(format!("the options can't be read: {why}")),
        }
    };
    if flavor == COMMAND && launch.argv.is_empty() {
        return Err("a command needs something to run".to_owned());
    }
    Ok(launch)
}

pub(super) fn review(flavor: &FlavorName, saved: &Opaque) -> Result<Review, Refused> {
    let launch = launch(flavor.as_str(), saved).map_err(Refused::new)?;
    Ok(Review {
        options: saved.clone(),
        needs_owner: !launch.argv.is_empty() || !launch.env.is_empty(),
        summary: StartSummary {
            argv: launch.argv,
            directory: launch.cwd,
            env_names: launch.env.into_iter().map(|(name, _)| name).collect(),
        },
    })
}

fn command(
    launch: TerminalLaunch,
    (shell, login): (&str, bool),
    last: Option<PathBuf>,
    near: Option<PathBuf>,
    socket: &Path,
    agent: Option<&Path>,
) -> LaunchCommand {
    let mut argv = launch.argv.into_iter();
    let shell = || default_shell_command(shell, login);
    let mut command = argv.next().map_or_else(shell, |program| {
        let mut command = LaunchCommand::new(program);
        command.args(argv);
        apply_term(&mut command, DEFAULT_TERM);
        command
    });
    // Where this server was started may be a pane of a 1.x phux. What runs
    // here belongs to this one.
    let names: Vec<_> = command.environment().keys().cloned().collect();
    for name in names {
        // The one that is for the shell, from its integration just above.
        if name != *"PHUX_ZDOTDIR" && name.as_encoded_bytes().starts_with(b"PHUX_") {
            command.env_remove(name);
        }
    }
    apply_server_socket(&mut command, Some(socket));
    if let Some(agent) = agent {
        command.env("SSH_AUTH_SOCK", agent);
    }
    for (name, value) in launch.env {
        command.env(name, value);
    }
    // A terminal that was converted has it in its launch.
    let before = launch.last_cwd.filter(|path| path.is_dir());
    if let Some(cwd) = last.or(before).or(launch.cwd).or(near) {
        command.cwd(cwd);
    }
    command
}

/// A size in cells that the engine can have.
pub(super) fn cells(size: Size) -> Result<(u16, u16), Refused> {
    let cells = |n: u32| u16::try_from(n).ok().filter(|n| *n > 0);
    match (size.unit, cells(size.width), cells(size.height)) {
        (SizeUnit::Cells, Some(cols), Some(rows)) => Ok((cols, rows)),
        _ => Err(Refused::new("not a size in cells")),
    }
}

impl Terminals {
    /// Start a program and what draws it. Called where tasks can be spawned
    /// on this thread.
    pub(super) fn begin(
        &self,
        key: (BlockKey, RunId),
        start: &Start,
        port: BlockPort,
    ) -> Result<Started, StartFailed> {
        let failed = |stage: &str, why: String| StartFailed {
            stage: stage.to_owned(),
            errno: None,
            why,
        };
        let launch = launch(start.flavor.as_str(), &start.options);
        let launch = launch.map_err(|why| failed("options", why))?;
        let size = start.size.map(cells).transpose();
        let size = size.map_err(|why| failed("size", why.why))?;
        let (cols, rows) = size.unwrap_or((COLS, ROWS));
        let saved = start.saved.as_ref();
        let near = start.hints.directory.clone();
        let shell = self.settings.now().shell;
        let mut command = command(
            launch,
            (&shell, self.login),
            last::directory(saved),
            near,
            &self.socket,
            start.ssh_keys.as_deref(),
        );
        if let Some(alias) = start.alias {
            command.env("PHUX_TERMINAL_ID", alias.0.to_string());
        }
        let directory = command.get_cwd().map(PathBuf::from);
        let directory = directory.filter(|path| path.as_os_str().len() <= MAX_DIRECTORY_BYTES);
        let source = EngineSource::Fresh {
            command: Some(command),
            seed: Vec::new(),
        };
        let before = Before {
            told: Told {
                last: Last::of(saved),
                status: Status {
                    directory,
                    ..Status::default()
                },
                ..Told::default()
            },
            ..Before::default()
        };
        let engine = self.engine(cols, rows, source, &before.session)?;
        let run =
            Run::begin(self, key, engine, port, before).map_err(|why| failed("engine", why))?;
        lock(&self.runs).insert(key, run.clone());
        Ok(Run::started(&run))
    }

    /// What draws a terminal, with the program in it. It goes by what it sees
    /// of an agent only while that has no `session`.
    pub(super) fn engine(
        &self,
        cols: u16,
        rows: u16,
        source: EngineSource,
        session: &Arc<AtomicBool>,
    ) -> Result<EngineBundle, StartFailed> {
        let session = session.clone();
        let engine = self.engine.build(EngineBuild {
            cols,
            rows,
            source,
            scrollback: self.settings.now().history,
            token: CancellationToken::new(),
            default_colors: *lock(&self.colors),
            reports: EngineReports {
                event_capacity: EVENTS,
                agent_capacity: EVENTS,
                live_session: Some(Rc::new(move || session.load(Ordering::Relaxed))),
                keep_scrollback: None,
                program_resume_token: None,
                program_resume_clock: None,
            },
        });
        engine.map_err(|why| not_started(&why))
    }
}

fn not_started(why: &TerminalActorError) -> StartFailed {
    let at = why.launch_diagnostic();
    let stage = match at.stage {
        LaunchStage::Exec => "exec",
        LaunchStage::Engine => "engine",
        _ => "spawn",
    };
    StartFailed {
        stage: stage.to_owned(),
        errno: at.errno,
        why: why.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use phux_core::block::Opaque;
    use phux_core::{LaunchSpec, TerminalLaunch};

    use super::super::{COMMAND, OPTIONS, SHELL};
    use super::{command, launch};

    fn options(bytes: impl Into<bytes::Bytes>) -> Opaque {
        Opaque {
            format: OPTIONS.into(),
            bytes: bytes.into(),
        }
    }

    #[test]
    fn options_are_a_launch_or_nothing() -> serde_json::Result<()> {
        assert_eq!(launch(SHELL, &options("")), Ok(TerminalLaunch::default()));
        launch(COMMAND, &options("")).unwrap_err();
        launch(SHELL, &options("{")).unwrap_err();
        let other = Opaque {
            format: "acme.app/1".into(),
            bytes: "".into(),
        };
        launch(SHELL, &other).unwrap_err();
        let cat = TerminalLaunch {
            argv: vec!["cat".to_owned()],
            ..TerminalLaunch::default()
        };
        let json = serde_json::to_vec(&LaunchSpec::Terminal(cat.clone()))?;
        assert_eq!(launch(COMMAND, &options(json)), Ok(cat));
        Ok(())
    }

    #[test]
    fn what_runs_gets_the_environment_it_was_given_and_no_other_phux() {
        phux_terminal_api::launch::inherit_on_this_thread(vec![
            ("PHUX_SOCKET".into(), "/run/other.sock".into()),
            ("HOME".into(), "/home/me".into()),
        ]);
        let made = command(
            TerminalLaunch {
                argv: vec!["cat".to_owned(), "-u".to_owned()],
                env: vec![("PHUX_PANE".to_owned(), "mine".to_owned())],
                ..TerminalLaunch::default()
            },
            ("/bin/sh", false),
            None,
            Some("/tmp".into()),
            "/run/this.sock".as_ref(),
            None,
        );
        assert_eq!(made.get_env("PHUX_SOCKET"), Some("/run/this.sock".as_ref()));
        assert_eq!(made.get_env("PHUX_PANE"), Some("mine".as_ref()));
        assert_eq!(made.get_env("HOME"), Some("/home/me".as_ref()));
        assert_eq!(made.get_cwd(), Some(&"/tmp".into()));
        assert_eq!(made.get_argv().len(), 2);
    }

    #[test]
    fn with_nothing_to_run_it_is_the_shell_where_it_was_last() {
        let made = |last: Option<&str>| {
            let launch = TerminalLaunch {
                cwd: Some("/tmp".into()),
                ..TerminalLaunch::default()
            };
            command(
                launch,
                ("/opt/fish", false),
                last.map(Into::into),
                None,
                "/run/this.sock".as_ref(),
                None,
            )
        };
        assert_eq!(*made(None).get_argv(), ["/opt/fish"]);
        assert_eq!(made(None).get_cwd(), Some(&"/tmp".into()));
        assert_eq!(made(Some("/usr")).get_cwd(), Some(&"/usr".into()));
    }
}
