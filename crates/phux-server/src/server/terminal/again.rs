//! What a terminal runs when it is started again.
//!
//! A shell starts again as it was. A program goes on where it was if someone
//! said how: an agent's integration knows how to take up a conversation, and
//! other programs say it themselves and are listed in the person's config.
//! What is stored then only says which conversation or program it was, and the
//! command line comes from what the person has installed and configured now.
//! Any other command runs again only when the person who had it run agrees.

use std::path::{Path, PathBuf};

use phux_config::RestoreCfg;
use phux_core::{ProgramResume, TerminalLaunch};
use phux_plugin::{LaunchMode, ResolvedLaunch};
use phux_terminal_api::launch::{LaunchCommand, default_shell_command};
use serde::Deserialize;

use super::last::Saved;

/// What the person has configured now.
#[derive(Debug)]
pub(super) struct Ways<'a> {
    pub(super) restore: &'a RestoreCfg,
    /// The shell, and whether it is a login shell.
    pub(super) shell: (&'a str, bool),
    /// The config, which names the integrations.
    pub(super) config: &'a Path,
}

/// The conversation that `phux launch` gave an agent.
#[derive(Debug, Deserialize)]
struct Launched {
    #[serde(rename = "plugin_id")]
    plugin: String,
    #[serde(rename = "integration_id")]
    integration: String,
    #[serde(rename = "native_id")]
    conversation: String,
}

impl Ways<'_> {
    /// What is started now for what ran as `launch` and left `saved`, and
    /// whether that is for the owner to agree to.
    pub(super) fn next(&self, launch: &TerminalLaunch, saved: &Saved) -> (TerminalLaunch, bool) {
        let by_itself = if launch.restore.is_some() {
            self.launched(launch, saved)
        } else {
            self.program(launch, saved)
                .or_else(|| self.token(launch, saved))
                .or_else(|| self.shell(launch))
                .or_else(|| self.agent(launch, saved))
                .or_else(|| self.reported(launch, saved))
        };
        by_itself.map_or_else(|| (launch.clone(), true), |next| (next, false))
    }

    /// The agent goes on with the conversation it was given.
    fn launched(&self, launch: &TerminalLaunch, saved: &Saved) -> Option<TerminalLaunch> {
        let given: Launched = serde_json::from_slice(launch.restore.as_ref()?).ok()?;
        let folder = there(launch, saved)?;
        let mode = LaunchMode::Terminal;
        let resolved =
            phux_plugin::resolve_launch(self.config, &given.integration, &[], &folder, mode);
        let resolved = resolved.ok()?;
        if resolved.plugin_id != given.plugin {
            return None;
        }
        let next = resumed(launch, resolved, &given.conversation)?;
        // More was set than what names the conversation.
        let is_same = launch.env.is_empty() || launch.env == next.env;
        is_same.then_some(next)
    }

    /// The program that said itself how to start it again. It is tried once.
    fn program(&self, launch: &TerminalLaunch, saved: &Saved) -> Option<TerminalLaunch> {
        // A terminal that was converted has it in its launch.
        let record = saved.program.as_deref();
        let record = record.or(launch.program_resume.as_deref())?;
        let uid = rustix::process::geteuid();
        let was_tried = |tried: &ProgramResume| {
            tried.tried
                && (tried.pid, tried.started, tried.time)
                    == (record.pid, record.started, record.time)
        };
        let may = self.restore.program_resume
            && !uid.is_root()
            && record.uid == uid.as_raw()
            && record.trusted
            && record.is_valid()
            && self.restore.trusts_program(&record.argv)
            && !launch.program_resume.as_deref().is_some_and(was_tried);
        let folder = record.cwd.as_ref().filter(|folder| folder.is_dir());
        let folder = folder.filter(|_| may)?;
        // Only what the config still names, whatever the store says.
        let names = self.restore.program_env_names();
        let env = record.env.iter();
        let env = env.filter(|(name, _)| names.contains(&name.as_str()));
        Some(TerminalLaunch {
            argv: record.argv.clone(),
            cwd: Some(folder.clone()),
            env: env.cloned().collect(),
            last_cwd: None,
            resume: None,
            program_resume: Some(Box::new(ProgramResume {
                tried: true,
                ..record.clone()
            })),
            ..launch.clone()
        })
    }

    /// The same for one that said it in the older way.
    fn token(&self, launch: &TerminalLaunch, saved: &Saved) -> Option<TerminalLaunch> {
        // A terminal that was converted has it in its launch.
        let token = saved.token.as_ref().or(launch.resume.as_ref())?;
        if !token.is_valid() || !launch.env.is_empty() {
            return None;
        }
        Some(TerminalLaunch {
            argv: self.restore.resume_argv(&token.app, &token.token)?,
            resume: None,
            ..launch.clone()
        })
    }

    /// A shell is only where a person types, so it needs no word of theirs.
    fn shell(&self, launch: &TerminalLaunch) -> Option<TerminalLaunch> {
        if tried(launch).is_some() {
            // The program that was tried stood in the place of the shell.
            return Some(TerminalLaunch {
                argv: Vec::new(),
                env: Vec::new(),
                ..launch.clone()
            });
        }
        if launch.argv.is_empty() {
            return Some(launch.clone());
        }
        let shells = std::fs::read_to_string("/etc/shells").unwrap_or_default();
        let (shell, _) = self.shell;
        let is_shell = is_shell(&launch.argv, shells.lines().chain([shell]));
        (is_shell && launch.env.is_empty()).then(|| launch.clone())
    }

    /// The agent goes on with the conversation it said it has.
    fn agent(&self, launch: &TerminalLaunch, saved: &Saved) -> Option<TerminalLaunch> {
        let had = saved.conversation.as_ref()?;
        let folder = there(launch, saved)?;
        let mode = LaunchMode::Terminal;
        let config = self.config;
        let resolved =
            phux_plugin::resolve_launch_for_kind(config, None, &had.provider, &[], &folder, mode);
        resumed(launch, resolved.ok()?, &had.native_id)
    }

    /// The agent goes on with the conversation in its own report. Nothing that
    /// it reported is run: only which one it is counts, for its integration.
    fn reported(&self, launch: &TerminalLaunch, saved: &Saved) -> Option<TerminalLaunch> {
        let report = saved.program.as_ref();
        let report = report.filter(|_| self.restore.program_resume)?;
        let (program, args) = report.argv.split_first()?;
        let kind = Path::new(program).file_name()?.to_str()?;
        let folder = there(launch, saved)?;
        let mode = LaunchMode::Terminal;
        let resolved =
            phux_plugin::resolve_launch_for_kind(self.config, None, kind, &[], &folder, mode);
        let resolved = resolved.ok()?;
        let names_it = |id: &&String| {
            let resumes = resolved.resume_argv(id).unwrap_or_default();
            let words = resumes.strip_prefix(resolved.argv.as_slice());
            words.is_some_and(|words| args.starts_with(words))
        };
        let id = args.iter().find(names_it)?.clone();
        resumed(launch, resolved, &id)
    }

    /// Whether it is an agent. One that can't go on is not to begin another
    /// conversation by itself, or without a word.
    pub(super) fn is_agent(&self, launch: &TerminalLaunch, saved: &Saved) -> bool {
        launch.restore.is_some()
            || saved.conversation.is_some()
            || phux_plugin::is_launched(self.config, &launch.argv)
    }
}

/// `launch` as the integration takes up a conversation with it.
fn resumed(
    launch: &TerminalLaunch,
    resolved: ResolvedLaunch,
    native_id: &str,
) -> Option<TerminalLaunch> {
    let argv = resolved.resume_argv(native_id).ok()?;
    let identity = resolved.session_identity?;
    let is_able = identity.supports_native_restore();
    is_able.then(|| TerminalLaunch {
        argv,
        cwd: Some(resolved.cwd),
        env: vec![(identity.native_env, native_id.to_owned())],
        last_cwd: None,
        resume: None,
        ..launch.clone()
    })
}

/// Whether that is one of these shells, waiting for a person to type. A bare
/// name is the shell of that name.
fn is_shell<'a>(argv: &[String], mut shells: impl Iterator<Item = &'a str>) -> bool {
    let Some((program, flags)) = argv.split_first() else {
        return false;
    };
    let mut flags = flags.iter().map(String::as_str);
    flags.all(|flag| matches!(flag, "-l" | "--login" | "-i"))
        && shells.any(|shell| {
            let name = Path::new(shell).file_name();
            shell.starts_with('/') && (shell == program || name == Some(program.as_ref()))
        })
}

/// The record of the program that this starts again, if it does.
pub(super) fn tried(launch: &TerminalLaunch) -> Option<&ProgramResume> {
    let record = launch.program_resume.as_deref()?;
    (record.tried && launch.argv == record.argv).then_some(record)
}

/// The folder that something goes on in, which has to be there. What was not
/// given one began at home.
fn there(launch: &TerminalLaunch, saved: &Saved) -> Option<PathBuf> {
    let folder = folder(launch, saved).or_else(std::env::home_dir);
    folder.filter(|folder| folder.is_dir())
}

/// Where this is started: where it was last, or else where it was first.
pub(super) fn folder(launch: &TerminalLaunch, saved: &Saved) -> Option<PathBuf> {
    if tried(launch).is_some() {
        return launch.cwd.clone();
    }
    // A terminal that was converted has it in its launch.
    let before = launch.last_cwd.clone().filter(|folder| folder.is_dir());
    let last = saved.directory().or(before);
    last.or_else(|| launch.cwd.clone())
}

/// Every folder that a command may start in, the best first. At home it would do
/// what was meant for one of them.
pub(super) fn folders(launch: &TerminalLaunch, saved: &Saved) -> Vec<PathBuf> {
    let made = launch.cwd.clone();
    if tried(launch).is_some() {
        return made.into_iter().collect();
    }
    let last = saved.directory.as_ref().map(PathBuf::from);
    let all = [last, launch.last_cwd.clone(), made];
    all.into_iter().flatten().collect()
}

/// The command for a program that is tried again. `phux` waits for it in the
/// place of the shell and then becomes that shell.
pub(super) fn then_shell(launch: &TerminalLaunch, shell: (&str, bool)) -> Option<LaunchCommand> {
    let record = tried(launch)?;
    let phux = phux_config::instance::running_executable().ok()?;
    let shell = default_shell_command(shell.0, shell.1);
    let mut command = LaunchCommand::new(phux);
    command.arg("resume-then-shell");
    command.arg(shell.get_argv().len().to_string());
    command.args(shell.get_argv());
    command.args(&record.argv);
    for (name, value) in shell.environment() {
        command.env(name, value);
    }
    Some(command)
}

#[cfg(test)]
mod tests;
