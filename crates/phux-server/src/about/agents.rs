//! Which agents this computer has (`docs/building.md#which-agents-are-installed`).
//!
//! The person's own shell knows where they put things, and this process does
//! not, so that shell is asked, when a client asks.

use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::sync::Mutex;
use tokio::time::{Instant, timeout};

/// How long a shell has to start and answer.
const ANSWER: Duration = Duration::from_secs(15);
/// An answer this old is still taken for true.
const FRESH: Duration = Duration::from_secs(10);
/// Most bytes read of what the shell says. Its startup files may print, too.
const MOST_SAID: u64 = 64 * 1024;
/// Stands before each path, as startup files print what they like.
const MARK: &str = "phux-agent:";

/// What was last found, and until when that is true. Held while a shell is
/// asked, so that one is at a time.
static FOUND: Mutex<Option<(Instant, Option<Vec<String>>)>> = Mutex::const_new(None);

/// The agents that `shell` would run; `None` when it cannot be asked.
pub(crate) async fn installed(shell: &str, login: bool) -> Option<Vec<String>> {
    let mut found = FOUND.lock().await;
    if let Some((until, names)) = &*found
        && Instant::now() < *until
    {
        return names.clone();
    }
    let known = phux_agent_rules::rules::global().programs();
    let asked = timeout(ANSWER, ask(shell, login, &known)).await;
    let names = asked.ok().flatten();
    *found = Some((Instant::now() + FRESH, names.clone()));
    names
}

/// Whether nobody is asking a shell now.
pub(crate) fn is_idle() -> bool {
    FOUND.try_lock().is_ok()
}

/// Those of `names` that `shell` would run; `None` when it cannot be asked.
async fn ask(shell: &str, login: bool, names: &[String]) -> Option<Vec<String>> {
    let mut command = tokio::process::Command::new(shell);
    if login {
        command.arg("-l");
    }
    let mut child = command
        .args(["-i", "-c", &question(names)])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // An interactive shell would take the terminal of a server started by hand.
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut lines = BufReader::new(child.stdout.take()?.take(MOST_SAID)).lines();
    let mut found = Vec::new();
    while let Some(line) = lines.next_line().await.ok()? {
        match line.trim().strip_prefix(MARK) {
            // The end. What a startup file left running may keep the pipe open.
            Some("") => return Some(found),
            Some(name) if names.iter().any(|known| known == name) => found.push(name.to_owned()),
            _ => {}
        }
    }
    // It did not come to the end, so what is missing is not known.
    None
}

/// One line that every shell reads alike.
fn question(names: &[String]) -> String {
    use std::fmt::Write as _;
    let plain = |name: &&String| {
        name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    let mut line = String::new();
    for name in names.iter().filter(plain) {
        let _ = write!(line, "command -v {name} >/dev/null && echo {MARK}{name}; ");
    }
    line + "echo " + MARK
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is there counts and what is missing does not, and a name that is
    /// more than a name never reaches the shell.
    #[tokio::test]
    async fn the_shell_says_which_programs_it_would_run() {
        let names = ["cat", "no-such-agent", "ls; echo phux-agent:ls", "sh"].map(str::to_owned);
        let found = ask("/bin/sh", false, &names).await;
        assert_eq!(found, Some(["cat", "sh"].map(str::to_owned).to_vec()));
        assert_eq!(ask("/no/such/shell", false, &names).await, None);
        assert_eq!(ask("/bin/true", false, &names).await, None);
    }
}
