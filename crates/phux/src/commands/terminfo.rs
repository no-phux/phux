//! `phux terminfo`: install and inspect xterm-phux, the terminfo entry a
//! pane presents (`phux_terminal_api::terminfo`).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use phux_config::loader as config_loader;
use phux_terminal_api::terminfo::{self, NAME, SOURCE};

use crate::commands::TerminfoAction;
use crate::commands::json_err::{Refusal, codes};
use crate::exit_codes::{EXIT_FAILURE, ssh_exit};

/// The guard `setup` writes: ssh from a pane sends a TERM every host knows.
const SSH_GUARD: &str = "\
# Written by `phux terminfo setup`. Source it from your shell's startup file.
# A pane's TERM is xterm-phux; ssh carries TERM to a host that may not know
# it, so ssh from a pane sends xterm-256color. `phux terminfo host HOST`
# installs xterm-phux on a host.
if [ \"$TERM\" = xterm-phux ]; then
  ssh() { TERM=xterm-256color command ssh \"$@\"; }
fi
";

/// The script `host` runs on the far side, with the source on stdin.
const REMOTE_TIC: &str = "mkdir -p \"$HOME/.terminfo\" && tic -x -o \"$HOME/.terminfo\" -";

pub(crate) fn run(action: &TerminfoAction) -> ExitCode {
    let result = match action {
        TerminfoAction::Setup { json } => setup(*json),
        TerminfoAction::Status { json } => Ok(status(*json)),
        TerminfoAction::Show => {
            out!("{SOURCE}");
            Ok(ExitCode::SUCCESS)
        }
        TerminfoAction::Host { destination, json } => host(destination, *json),
    };
    let json = match action {
        TerminfoAction::Setup { json }
        | TerminfoAction::Status { json }
        | TerminfoAction::Host { json, .. } => *json,
        TerminfoAction::Show => false,
    };
    result.unwrap_or_else(|refusal| refusal.emit(json))
}

/// The `defaults.term` this user's config sets; `auto` when it cannot be read.
fn configured_term() -> String {
    config_loader::load().map_or_else(|_| terminfo::AUTO.to_owned(), |cfg| cfg.defaults.term)
}

fn status(json: bool) -> ExitCode {
    let configured = configured_term();
    let entry = terminfo::installed();
    let (term, reason) = terminfo::resolve_with(&configured, entry.is_some());
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "term": term,
            "configured": configured,
            "reason": reason.as_str(),
            "entry": entry.map(|path| path.display().to_string()),
        }));
    }
    outln!("TERM for new panes: {term}");
    match (reason, entry) {
        (terminfo::Reason::Configured, _) => {
            outln!(
                "defaults.term = {} names it.",
                crate::output::quoted(&configured)
            );
        }
        (_, Some(path)) => outln!("{NAME} is installed at {}.", path.display()),
        (_, None) => {
            outln!("{NAME} is not installed, so `auto` falls back.");
            hint!("`phux terminfo setup` installs it");
        }
    }
    ExitCode::SUCCESS
}

fn setup(json: bool) -> Result<ExitCode, Refusal> {
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| failed("HOME is not set, so there is no ~/.terminfo to install into"))?;
    let dir = home.join(".terminfo");
    std::fs::create_dir_all(&dir)
        .map_err(|err| failed(&format!("could not create {}: {err}", dir.display())))?;
    compile_into(&dir)?;
    let entry = terminfo::compiled_in(&dir).ok_or_else(|| {
        failed(&format!(
            "tic ran but wrote no {NAME} under {}",
            dir.display()
        ))
    })?;
    let guard = guard_path();
    write_guard(&guard)?;
    let configured = configured_term();
    let (term, _) = terminfo::resolve_with(&configured, true);
    if json {
        return Ok(crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "entry": entry.display().to_string(),
            "ssh_guard": guard.display().to_string(),
            "term": term,
        })));
    }
    ok!("installed {NAME} at {}", entry.display());
    if configured == terminfo::AUTO {
        outln!("New panes get TERM={NAME}.");
    } else {
        outln!(
            "defaults.term = {} still wins; set it to 'auto' to use {NAME}.",
            crate::output::quoted(&configured)
        );
    }
    outln!("For ssh to hosts without it, add this to your shell's startup file:");
    outln!(
        "  . {}",
        crate::commands::sh_quote(&guard.display().to_string())
    );
    Ok(ExitCode::SUCCESS)
}

/// `ssh-term.sh` beside the config file.
fn guard_path() -> PathBuf {
    let config = config_loader::config_path();
    config.parent().map_or_else(
        || PathBuf::from("ssh-term.sh"),
        |dir| dir.join("ssh-term.sh"),
    )
}

fn write_guard(path: &Path) -> Result<(), Refusal> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|err| failed(&format!("could not create {}: {err}", dir.display())))?;
    }
    std::fs::write(path, SSH_GUARD)
        .map_err(|err| failed(&format!("could not write {}: {err}", path.display())))
}

/// Compile [`SOURCE`] into `dir` with the system `tic`.
fn compile_into(dir: &Path) -> Result<(), Refusal> {
    let mut tic = Command::new("tic");
    tic.arg("-x").arg("-o").arg(dir).arg("-");
    pipe_source(tic).map_err(|why| failed(&format!("tic could not compile {NAME}: {why}")))
}

/// Run local `command` with [`SOURCE`] on stdin; its stderr when it fails.
fn pipe_source(mut command: Command) -> Result<(), String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| err.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(SOURCE.as_bytes())
            .map_err(|err| err.to_string())?;
    }
    let output = child.wait_with_output().map_err(|err| err.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(failure_detail(
        &String::from_utf8_lossy(&output.stderr),
        output.status,
    ))
}

/// A failed command's stderr, trimmed, or its exit status when it said nothing.
fn failure_detail(stderr: &str, status: std::process::ExitStatus) -> String {
    let stderr = stderr.trim();
    if stderr.is_empty() {
        status.to_string()
    } else {
        stderr.to_owned()
    }
}

/// Compile [`SOURCE`] into the far host's `~/.terminfo` over phux's batch
/// ssh; its stderr when it fails.
fn compile_on(ssh_destination: &str) -> Result<(), String> {
    let output =
        super::enroll::ssh_run_with_stdin(ssh_destination, &[REMOTE_TIC], SOURCE.as_bytes())?;
    if output.status.success() {
        return Ok(());
    }
    Err(failure_detail(&output.stderr, output.status))
}

fn host(destination: &str, json: bool) -> Result<ExitCode, Refusal> {
    if destination.is_empty() || destination.starts_with('-') {
        return Err(Refusal::new(
            codes::USAGE_ERROR,
            format!(
                "expected a machine name or ssh destination, got {}",
                crate::output::quoted(destination)
            ),
            "name a machine from `phux host ls`, or user@host",
            crate::exit_codes::EXIT_USAGE,
        ));
    }
    let ssh_destination = crate::commands::remote::find(destination).map_or_else(
        || destination.to_owned(),
        |entry| entry.ssh.clone().unwrap_or_else(|| entry.ssh_destination()),
    );
    // Opens phux's ssh master (one password or 2FA prompt) that the batch
    // run below rides; that run has a connect timeout, so a dead host fails
    // in seconds.
    super::enroll::login(&ssh_destination);
    if let Err(why) = compile_on(&ssh_destination) {
        return Err(Refusal::new(
            codes::TRANSPORT,
            format!("could not install {NAME} on {ssh_destination}: {why}"),
            "check `ssh HOST` works and that the host has `tic` (ncurses)",
            ssh_exit(&why),
        ));
    }
    if json {
        return Ok(crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "host": ssh_destination,
            "installed": NAME,
        })));
    }
    ok!("installed {NAME} on {ssh_destination}");
    Ok(ExitCode::SUCCESS)
}

fn failed(message: &str) -> Refusal {
    Refusal::new(
        codes::CLI_ERROR,
        message,
        "install ncurses' `tic`, or keep `defaults.term = \"xterm-256color\"`",
        EXIT_FAILURE,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ssh_guard_is_valid_sh_and_only_touches_xterm_phux_panes() {
        let status = Command::new("sh")
            .args(["-n", "-c", SSH_GUARD])
            .status()
            .expect("run sh");
        assert!(status.success(), "the guard must parse as sh");
        assert!(SSH_GUARD.contains("\"$TERM\" = xterm-phux"));
        assert!(SSH_GUARD.contains("TERM=xterm-256color command ssh"));
    }

    #[test]
    fn the_remote_script_compiles_from_stdin_into_the_users_terminfo() {
        assert!(REMOTE_TIC.ends_with("tic -x -o \"$HOME/.terminfo\" -"));
    }
}
