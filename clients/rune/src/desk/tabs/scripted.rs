//! A tab that runs a command line handed in from outside the window
//! (`AppleScript`'s `run command`).

use std::path::Path;

use super::super::{Desk, NoticeKind};

/// A pane's argv running `line` through the login shell, as typed into a
/// terminal, then staying on that shell.
pub(in crate::desk) fn shell_then_stay(line: &str) -> Vec<String> {
    let script = r#"shell="${SHELL:-/bin/sh}"; "$shell" -lic "$0"; exec "$shell" -l"#;
    ["/bin/sh", "-c", script, line].map(str::to_owned).to_vec()
}

impl Desk {
    /// A new tab running `line` through the login shell, which stays open
    /// on a shell afterwards so the output stays on screen. The line is the
    /// script's to choose, as typed into a shell; `folder` (else the focused
    /// terminal's) is where it runs.
    pub fn run_in_new_tab(&mut self, line: &str, folder: Option<&Path>) {
        if folder.is_some() && self.machines.current.is_some() {
            return self.say(
                NoticeKind::Error,
                "That folder is on this Mac, and this window shows another host.",
            );
        }
        let here = || {
            self.shown_resource()
                .filter(|id| id.is_local())
                .and_then(|_| self.focused_cwd())
        };
        let cwd = folder.map_or_else(here, |folder| Some(folder.display().to_string()));
        self.new_tab_at(cwd, Some(shell_then_stay(line)));
    }
}

#[cfg(test)]
mod tests {
    use super::shell_then_stay;

    #[test]
    fn a_scripted_command_runs_in_the_login_shell_and_stays_on_it() {
        let argv = shell_then_stay("echo ran");
        let out = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .env("SHELL", "/bin/sh")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("ran"));
        assert!(argv[2].ends_with(r#"exec "$shell" -l"#), "then a shell");
    }
}
