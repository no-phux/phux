//! A tab that runs a command line, as the palette's "Run in New Tab" does.

use super::super::Desk;

/// A pane's argv running `line` through the login shell, as typed into a
/// terminal, then staying on that shell.
pub(in crate::desk) fn shell_then_stay(line: &str) -> Vec<String> {
    let script = r#"shell="${SHELL:-/bin/sh}"; "$shell" -lic "$0"; exec "$shell" -l"#;
    ["/bin/sh", "-c", script, line].map(str::to_owned).to_vec()
}

impl Desk {
    /// A new tab running `line` through the login shell, which stays open
    /// on a shell afterwards so the output stays on screen, in the focused
    /// terminal's folder.
    pub fn run_in_new_tab(&mut self, line: &str) {
        let cwd = self
            .shown_resource()
            .filter(|id| id.is_local())
            .and_then(|_| self.focused_cwd());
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
