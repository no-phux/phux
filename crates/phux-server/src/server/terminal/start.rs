//! What a terminal is started with.

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use phux_config::loader;
use phux_config::socket::{TERMINAL_ID_ENV, TERMINAL_SERVER_ENV};
use phux_core::block::{BlockKey, FlavorName, Opaque, RunId};
use phux_core::{LaunchSpec, LaunchStage, TerminalLaunch, escape_command};
use phux_resource::creator::{
    BlockPort, MAX_DIRECTORY_BYTES, Refused, Review, Size, SizeUnit, Start, StartFailed,
    StartSummary, Started, Status,
};
use phux_terminal_api::launch::{
    LaunchCommand, apply_program_resume_token, apply_server_socket, apply_term,
    default_shell_command, mint_program_resume_token,
};
use phux_terminal_api::{
    EngineBuild, EngineBundle, EngineReports, EngineSource, TerminalActorError,
};
use tokio_util::sync::CancellationToken;

use super::super::sizes::UNSEEN;
use super::again::{self, Ways, folder, folders};
use super::kept::OneKept;
use super::last::{Last, Saved};
use super::question::{Question, lost};
use super::run::{Before, Run, Told};
use super::says::opaque;
use super::{BELL, COMMAND, OPTIONS, Terminals, lock, named};

/// What a person should know of an agent that can't go on.
const ANEW: &str = "Its conversation can't be taken up, so it would begin a new one.";

/// Events of the engine that may wait. It says of itself what it dropped.
const EVENTS: usize = 64;

/// What the options say. No bytes is the shell.
pub(super) fn launch(flavor: &str, options: &Opaque) -> Result<TerminalLaunch, String> {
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
    // A program that was tried again leaves its place to the shell.
    let leaves = launch.program_resume.is_some();
    if flavor == COMMAND && launch.argv.is_empty() && !leaves {
        return Err("a command needs something to run".to_owned());
    }
    Ok(launch)
}

/// The options without what an earlier run left in them. A terminal that was
/// converted has its last folder there, and how a program wanted to go on.
/// Those of anything else stay as they are.
pub(in crate::server) fn as_made(options: Opaque) -> Opaque {
    let Ok(mut launch) = launch("", &options) else {
        return options;
    };
    let had_program = forgets(&mut launch);
    if launch.last_cwd.is_none() && launch.resume.is_none() && !had_program {
        return options;
    }
    let made = TerminalLaunch {
        last_cwd: None,
        resume: None,
        ..launch
    };
    // What was read from text can be written as text.
    written(made).unwrap_or(options)
}

/// The options of a terminal that ran here already. A program that 1.x had on
/// record may be long over, so it is not tried any more.
pub(in crate::server) fn has_run(options: Opaque) -> Opaque {
    let Ok(mut launch) = launch("", &options) else {
        return options;
    };
    if !forgets(&mut launch) {
        return options;
    }
    written(launch).unwrap_or(options)
}

/// Take out the program that 1.x had on record, unless it was tried: that one
/// says that the shell is next. Whether there was one.
fn forgets(launch: &mut TerminalLaunch) -> bool {
    let record = &mut launch.program_resume;
    record.take_if(|record| !record.tried).is_some()
}

fn written(launch: TerminalLaunch) -> Result<Opaque, serde_json::Error> {
    Ok(Opaque {
        format: OPTIONS.into(),
        bytes: serde_json::to_vec(&LaunchSpec::Terminal(launch))?.into(),
    })
}

/// What an engine hands over, and whose reports of how to start it again it
/// believes.
#[derive(Default)]
pub(super) struct Reports {
    pub(super) token: Option<String>,
    /// The program that reported last, and when.
    pub(super) clock: Option<(u32, u64)>,
    /// Where its last lines go, if they are kept.
    pub(super) kept: Option<OneKept>,
}

/// What a program meets, beside how it is launched.
struct Around<'a> {
    /// The shell, and whether it is a login shell.
    shell: (&'a str, bool),
    term: &'a str,
    folder: Option<PathBuf>,
    socket: &'a Path,
    /// Where it finds an ssh-agent.
    agent: Option<&'a Path>,
}

fn command(launch: TerminalLaunch, around: Around<'_>) -> LaunchCommand {
    let then_shell = again::then_shell(&launch, around.shell);
    let (shell, login) = around.shell;
    let mut argv = launch.argv.into_iter();
    let shell = || default_shell_command(shell, login);
    let started = || {
        argv.next().map_or_else(shell, |program| {
            let mut command = LaunchCommand::new(program);
            command.args(argv);
            command
        })
    };
    let mut command = then_shell.unwrap_or_else(started);
    apply_term(&mut command, around.term);
    // Where this server was started may be a pane of a 1.x phux. What runs
    // here belongs to this one.
    let names: Vec<_> = command.environment().keys().cloned().collect();
    for name in names {
        // The one that is for the shell, from its integration just above.
        if name != *"PHUX_ZDOTDIR" && name.as_encoded_bytes().starts_with(b"PHUX_") {
            command.env_remove(name);
        }
    }
    apply_server_socket(&mut command, Some(around.socket));
    if let Some(agent) = around.agent {
        command.env("SSH_AUTH_SOCK", agent);
    }
    for (name, value) in launch.env {
        command.env(name, value);
    }
    if let Some(cwd) = around.folder {
        command.cwd(cwd);
    }
    command
}

/// Whether a program can begin in this folder.
fn enters(folder: &Path) -> io::Result<()> {
    if !std::fs::metadata(folder)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(rustix::fs::access(folder, rustix::fs::Access::EXEC_OK)?)
}

/// The first of its folders that a command can begin in, or why not in the last.
/// One that was given none begins at home.
fn first_of(own: Vec<PathBuf>) -> Result<Option<PathBuf>, (PathBuf, io::Error)> {
    let mut withheld = None;
    for there in own {
        match enters(&there) {
            Ok(()) => return Ok(Some(there)),
            Err(why) => withheld = Some((there, why)),
        }
    }
    withheld.map_or(Ok(None), Err)
}

/// A name can hold what a terminal obeys.
fn safe_name(folder: &Path) -> String {
    folder.to_string_lossy().escape_debug().to_string()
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
    /// What a terminal that ran with these options and left `kept` runs when it
    /// is started now. Nobody but the owner says that a command runs again.
    pub(super) fn look(
        &self,
        flavor: &FlavorName,
        options: &Opaque,
        kept: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        let launch = launch(flavor.as_str(), options).map_err(Refused::new)?;
        let saved = Saved::of(kept);
        let settings = self.settings.now();
        let ways = Ways {
            restore: &settings.restore,
            shell: (&settings.shell, self.login),
            config: &loader::config_path(),
        };
        let (next, needs_owner) = ways.next(&launch, &saved);
        let is_new = needs_owner && ways.is_agent(&launch, &saved);
        let options = if next == launch {
            options.clone()
        } else {
            written(next.clone()).map_err(|why| Refused::new(why.to_string()))?
        };
        let shell = escape_command(std::slice::from_ref(&settings.shell));
        let summary = StartSummary {
            directory: folder(&next, &saved),
            note: is_new.then(|| ANEW.to_owned()),
            whole: if next.argv.is_empty() {
                Some(format!("your shell, {shell}"))
            } else {
                again::tried(&next).map(|_| format!("and then your shell, {shell}"))
            },
            argv: next.argv,
            ..StartSummary::default()
        };
        Ok(Review {
            options,
            needs_owner,
            summary: summary.sets(next.env),
        })
    }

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
        let (cols, rows) = size.unwrap_or(UNSEEN);
        let saved = Saved::of(start.saved.as_ref());
        let kept = self.kept.as_ref();
        let kept = kept.and_then(|kept| kept.of(key.0, &launch));
        let settings = self.settings.now();
        let hears = settings.restore.program_resume;
        let token = hears.then(mint_program_resume_token);
        let from = start.hints.directory.clone();
        let mut folder = if launch.argv.is_empty() {
            folder(&launch, &saved).or(from)
        } else {
            // At home a command would do what was meant for its folder.
            let mut own = folders(&launch, &saved);
            if own.is_empty() {
                own.extend(from);
            }
            first_of(own).map_err(|(there, why)| StartFailed {
                errno: why.raw_os_error(),
                ..failed(
                    "cwd",
                    format!("can't enter \"{}\": {why}", safe_name(&there)),
                )
            })?
        };
        // Where a person types, it may begin at home.
        let mut note = None;
        if let Some(there) = folder.as_deref().filter(|_| launch.argv.is_empty())
            && let Err(why) = enters(there)
        {
            let there = safe_name(there);
            note = Some(format!(
                "phux: can't enter \"{there}\", so this shell began at home: {why}\r\n"
            ));
            folder = None;
        }
        let mut command = command(
            launch,
            Around {
                shell: (&settings.shell, self.login),
                term: &settings.term,
                folder,
                socket: &self.socket,
                agent: start.ssh_keys.as_deref(),
            },
        );
        if let Some(alias) = start.alias {
            command.env(TERMINAL_ID_ENV, alias.0.to_string());
            command.env(TERMINAL_SERVER_ENV, &self.socket);
        }
        if let Some(token) = &token {
            apply_program_resume_token(&mut command, token);
        }
        let directory = command.get_cwd().map(PathBuf::from);
        let directory = directory.filter(|path| path.as_os_str().len() <= MAX_DIRECTORY_BYTES);
        let shown = kept.as_ref().filter(|_| !start.hints.as_made);
        let mut seed = shown.map_or_else(Vec::new, |kept| kept.seed(rows));
        seed.extend(note.unwrap_or_default().into_bytes());
        let ended = lost::line(&saved.asked);
        seed.extend(ended.iter().flat_map(|line| line.bytes()));
        let source = EngineSource::Fresh {
            command: Some(command),
            seed,
        };
        let reports = Reports {
            token,
            clock: None,
            kept,
        };
        let left = Last::of(saved);
        let before = Before {
            question: Question::after(left.now().asked.clone()),
            told: Told {
                last: left,
                status: Status {
                    directory,
                    ..Status::default()
                },
                ..Told::default()
            },
            ..Before::default()
        };
        let engine = self.engine((cols, rows), source, reports, &before.session)?;
        let run =
            Run::begin(self, key, engine, port, before).map_err(|why| failed("engine", why))?;
        lock(&self.runs).insert(key, run.clone());
        if ended.is_some() {
            // Whoever looks at no more than a list finds the line there too.
            run.port.event(named(BELL), opaque(BELL, Vec::new()));
        }
        Ok(Run::started(&run))
    }

    /// What draws a terminal, with the program in it. It goes by what it sees
    /// of an agent only while that has no `session`.
    pub(super) fn engine(
        &self,
        (cols, rows): (u16, u16),
        source: EngineSource,
        heard: Reports,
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
                keep_scrollback: heard.kept.map(OneKept::ask),
                program_resume_token: heard.token,
                program_resume_clock: heard.clock,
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
    use super::{Around, command, launch};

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
            Around {
                shell: ("/bin/sh", false),
                term: "vt220",
                folder: Some("/tmp".into()),
                socket: "/run/this.sock".as_ref(),
                agent: None,
            },
        );
        assert_eq!(made.get_env("PHUX_SOCKET"), Some("/run/this.sock".as_ref()));
        assert_eq!(made.get_env("PHUX_PANE"), Some("mine".as_ref()));
        assert_eq!(made.get_env("HOME"), Some("/home/me".as_ref()));
        assert_eq!(made.get_cwd(), Some(&"/tmp".into()));
        assert_eq!(made.get_env("TERM"), Some("vt220".as_ref()));
        assert_eq!(made.get_argv().len(), 2);
    }

    #[test]
    fn with_nothing_to_run_it_is_the_shell() {
        let made = command(
            TerminalLaunch::default(),
            Around {
                shell: ("/opt/fish", false),
                term: "vt220",
                folder: None,
                socket: "/run/this.sock".as_ref(),
                agent: None,
            },
        );
        assert_eq!(*made.get_argv(), ["/opt/fish"]);
        assert_eq!(made.get_env("TERM"), Some("vt220".as_ref()));
    }
}
