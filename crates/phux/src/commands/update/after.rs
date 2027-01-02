//! What a person should know after an update, in the words of the build that
//! was installed. The one that installs it was made before, and can't know.

use std::io::Read as _;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use super::channel;
use super::source::Install;
use crate::commands::doctor::too_old::too_old;

/// No update waits longer for a sentence.
const SAYS_WITHIN: Duration = Duration::from_secs(3);

/// Let the phux at `installed` say it. One that does not know how, or does not
/// come to it, says nothing.
pub(super) fn ask(installed: &Path) {
    if let Some(said) = said_by(installed, SAYS_WITHIN) {
        outln!("{}", said.trim_end());
    }
}

fn said_by(installed: &Path, within: Duration) -> Option<String> {
    let mut asked = Command::new(installed);
    asked.args(["update", "--after"]).stdin(Stdio::null());
    // In a pane this names the server of that pane.
    asked.env_remove("PHUX_SOCKET");
    asked.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = asked.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (told, hears) = mpsc::channel();
    std::thread::spawn(move || {
        let mut said = String::new();
        let read = out.read_to_string(&mut said);
        told.send(read.ok().map(|_| said))
    });
    let said = hears.recv_timeout(within).ok().flatten();
    if said.is_none() {
        drop(child.kill());
    }
    let ended = child.wait().ok()?;
    said.filter(|said| ended.success() && !said.is_empty())
}

/// Say it as the build that was just installed.
pub(super) fn say(install: &Install) -> ExitCode {
    if let Some(old) = channel::rename(install) {
        outln!("{}", channel::new_name(old));
    }
    // A phux up to 2.1.0 updated the app under its former name, and could not know this one.
    for line in super::desktop::named(install.bin_dir()) {
        outln!("{}", super::outcome::about_the_app(&line));
    }
    if let Some(said) = words() {
        outln!("{said}");
    }
    for one in too_old() {
        outln!("{}", one.line());
    }
    ExitCode::SUCCESS
}

fn words() -> Option<String> {
    crate::commands::verbs::after_update()
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    use super::*;

    #[test]
    fn an_update_never_hangs_for_a_sentence() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let says = |name: &str, script: &str, within| -> std::io::Result<_> {
            let at = dir.path().join(name);
            let mut file = std::fs::OpenOptions::new();
            let mut file = file.write(true).create_new(true).mode(0o755).open(&at)?;
            write!(file, "#!/bin/sh\n{script}\n")?;
            drop(file);
            Ok(said_by(&at, within))
        };
        let long = Duration::from_secs(60);
        assert_eq!(says("new", "echo hello", long)?.as_deref(), Some("hello\n"));
        assert_eq!(says("old", "echo no such flag; exit 2", long)?, None);
        assert_eq!(
            says("stuck", "exec tail -f /dev/null", Duration::ZERO)?,
            None
        );
        Ok(())
    }
}
