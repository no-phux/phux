//! Makes a default shell mark its prompts and commands (OSC 133).

use std::ffi::{OsStr, OsString};

use super::LaunchCommand;

/// Where the server keeps the files that make a shell mark its prompts and
/// commands (OSC 133); set once at start when `[defaults] shell-integration`
/// is on.
static SHELL_INTEGRATION: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Turn shell integration on for every default shell this process starts.
pub fn enable_shell_integration(dir: std::path::PathBuf) {
    let _ = SHELL_INTEGRATION.set(dir);
}

/// What bash runs before each prompt: the last command's exit code (after
/// the first prompt), then the prompt mark, leaving `$?` as it was.
const BASH_PROMPT: &str = "__phux_c=$?; [ -n \"$__phux_seen\" ] && printf '\\033]133;D;%s\\a' \"$__phux_c\"; \
    __phux_seen=1; printf '\\033]133;A\\a'; (exit $__phux_c)";

/// What bash runs last before each prompt: the end of the prompt is marked, too,
/// so that what is typed can be read.
const BASH_INPUT: &str = "case $PS1 in *'133;B'*) ;; *) PS1=$PS1'\\[\\e]133;B\\a\\]' ;; esac";

/// Each shell is reached the way it allows without touching the person's
/// startup files: zsh through `ZDOTDIR`, bash through the two prompt
/// variables it takes from the environment, fish through a vendor directory.
pub(super) fn apply_shell_integration(command: &mut LaunchCommand, shell: &str) {
    if let Some(dir) = SHELL_INTEGRATION.get() {
        // `sh` may be another name of dash.
        let real = std::fs::canonicalize(&command.argv[0]);
        let is_dash = real.is_ok_and(|path| path.file_name() == Some(OsStr::new("dash")));
        integrate(command, if is_dash { "dash" } else { shell }, dir);
    }
}

fn integrate(command: &mut LaunchCommand, shell: &str, dir: &std::path::Path) {
    let current = |key: &str| command.environment().get(OsStr::new(key)).cloned();
    match shell {
        "zsh" => {
            // The wrapper puts this back before it reads the person's own files.
            if let Some(theirs) = current("ZDOTDIR") {
                command.env("PHUX_ZDOTDIR", theirs);
            }
            command.env("ZDOTDIR", dir.join("zsh"));
        }
        "bash" => {
            let mut prompt = OsString::from(BASH_PROMPT);
            // On lines of their own, as theirs may end in `;`, `&` or a comment.
            prompt.push("\n");
            prompt.push(current("PROMPT_COMMAND").unwrap_or_default());
            prompt.push("\n");
            prompt.push(BASH_INPUT);
            command.env("PROMPT_COMMAND", prompt);
            // bash 4.4 and newer print this as a command starts.
            command.env("PS0", "\u{1b}]133;C\u{7}");
        }
        "dash" => {
            let usual = || {
                if rustix::process::geteuid().is_root() {
                    "# "
                } else {
                    "$ "
                }
            };
            let theirs = current("PS1").unwrap_or_else(|| usual().into());
            let mut prompt = OsString::from("\u{1b}]133;D;$?\u{7}\u{1b}]133;A\u{7}");
            prompt.push(theirs);
            prompt.push("\u{1b}]133;B\u{7}");
            command.env("PS1", prompt);
        }
        "fish" => {
            let mut dirs = OsString::from(dir.join("fish"));
            dirs.push(":");
            dirs.push(
                current("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
            );
            command.env("XDG_DATA_DIRS", dirs);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a person set before keeps running, whatever it ends in, and so do
    /// our marks, unless their own startup file puts another command in place.
    #[test]
    #[cfg(unix)]
    fn bash_runs_our_prompt_command_and_theirs() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let rc = dir.path().join("rc");
        let said = |theirs: Option<&str>, startup: &str| -> Result<String, std::io::Error> {
            std::fs::write(&rc, format!("PS1='$ '\n{startup}\n"))?;
            let mut command = LaunchCommand::new("bash");
            if let Some(theirs) = theirs {
                command.env("PROMPT_COMMAND", theirs);
            }
            integrate(&mut command, "bash", dir.path());
            let said = std::process::Command::new("bash")
                .arg("--rcfile")
                .arg(&rc)
                .arg("-i")
                .envs(command.environment())
                .stdin(std::process::Stdio::null())
                .output()?;
            let mut all = said.stdout;
            all.extend(said.stderr);
            Ok(String::from_utf8_lossy(&all).into_owned())
        };
        let marked = |said: &str| said.contains("133;A") && said.contains("133;B");
        for end in ["", ";", "; ", " &", " # why"] {
            let said = said(Some(&format!("echo theirs{end}")), "")?;
            assert!(marked(&said) && said.contains("theirs"), "{end:?}: {said}");
            assert!(!said.contains("syntax error"), "{end:?}: {said}");
        }
        for (theirs, startup) in [
            (None, ""),
            (Some(""), ""),
            (None, r#"PROMPT_COMMAND="echo theirs; $PROMPT_COMMAND""#),
            (None, r#"PROMPT_COMMAND="$PROMPT_COMMAND; echo theirs""#),
            (None, "PROMPT_COMMAND+=('echo theirs')"),
        ] {
            let said = said(theirs, startup)?;
            assert!(marked(&said), "{startup}: {said}");
            assert_eq!(said.contains("theirs"), !startup.is_empty(), "{startup}");
            assert!(!said.contains("syntax error"), "{startup}: {said}");
        }
        for startup in [
            "PROMPT_COMMAND='echo theirs'",
            "PROMPT_COMMAND=('echo theirs' :)",
        ] {
            let said = said(None, startup)?;
            assert!(
                said.contains("theirs") && !said.contains("syntax error"),
                "{said}"
            );
        }
        Ok(())
    }

    #[test]
    fn each_shell_is_integrated_its_own_way_and_keeps_what_was_set() {
        let dir = std::path::Path::new("/state/shell-integration");
        let value = |command: &LaunchCommand, key: &str| {
            let found = command.environment().get(OsStr::new(key));
            found.map(|value| value.to_string_lossy().into_owned())
        };

        let mut zsh = LaunchCommand::new("zsh");
        zsh.env("ZDOTDIR", "/home/me/.zsh");
        integrate(&mut zsh, "zsh", dir);
        assert_eq!(
            value(&zsh, "ZDOTDIR").as_deref(),
            Some("/state/shell-integration/zsh")
        );
        assert_eq!(
            value(&zsh, "PHUX_ZDOTDIR").as_deref(),
            Some("/home/me/.zsh")
        );

        let mut bash = LaunchCommand::new("bash");
        bash.env("PROMPT_COMMAND", "theirs");
        integrate(&mut bash, "bash", dir);
        let prompt = value(&bash, "PROMPT_COMMAND").unwrap_or_default();
        assert!(
            prompt.starts_with("__phux_c=$?") && prompt.contains("\ntheirs\n"),
            "{prompt}"
        );
        assert!(value(&bash, "PS0").is_some_and(|ps0| ps0.contains("133;C")));

        let mut fish = LaunchCommand::new("fish");
        fish.env("XDG_DATA_DIRS", "/opt/share");
        integrate(&mut fish, "fish", dir);
        assert_eq!(
            value(&fish, "XDG_DATA_DIRS").as_deref(),
            Some("/state/shell-integration/fish:/opt/share")
        );

        let mut dash = LaunchCommand::new("dash");
        dash.env("PS1", "box> ");
        integrate(&mut dash, "dash", dir);
        let prompt = value(&dash, "PS1").unwrap_or_default();
        assert!(
            prompt.contains("133;D;$?") && prompt.ends_with("box> \u{1b}]133;B\u{7}"),
            "{prompt}"
        );

        let mut other = LaunchCommand::new("nu");
        let before = other.clone();
        integrate(&mut other, "nu", dir);
        assert_eq!(other, before);
    }
}
