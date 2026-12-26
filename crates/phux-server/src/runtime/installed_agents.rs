//! `phux.agents.installed/v1`: which agents this computer has
//! (`docs/building.md#which-agents-are-installed`).
//!
//! The person's own shell knows where they put things, and this process does
//! not, so that shell is asked, when a client asks.

use std::process::Stdio;
use std::time::Duration;

use phux_core::ids::ResourceId;
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{INSTALLED_AGENTS_KEY, Scope};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::time::Instant;

use crate::state::{AppSlot, SharedState};

/// How long a shell has to start and answer.
const ANSWER: Duration = Duration::from_secs(15);
/// An answer this old is still taken for true.
const FRESH: Duration = Duration::from_secs(10);
/// Most bytes read of what the shell says. Its startup files may print, too.
const MOST_SAID: u64 = 64 * 1024;
/// Stands before each path, as startup files print what they like.
const MARK: &str = "phux-agent:";

/// Before this the server does not look again.
#[derive(Debug, Default)]
struct Looked(Option<Instant>);

impl AppSlot for Looked {
    fn forget_resource(&mut self, _: ResourceId, _: Option<&WireResourceId>) {}
}

/// Look again if `key` is the one that says so, unless that was just done.
/// What is found goes to the subscribers of the key when it is another list.
pub(super) fn look_if_asked(state: &SharedState, scope: &Scope, key: &str) {
    if !matches!(scope, Scope::Global) || key != INSTALLED_AGENTS_KEY {
        return;
    }
    let shell = state.with_mut(|s| {
        let looked = s.app_slot_mut::<Looked>();
        let now = Instant::now();
        if looked.0.is_some_and(|until| now < until) {
            return None;
        }
        looked.0 = Some(now + ANSWER);
        Some((s.config().shell.clone(), s.config().login_shell))
    });
    let Some((shell, login)) = shell else { return };
    let state = state.clone();
    tokio::task::spawn_local(async move {
        let names = phux_agent_rules::rules::global().programs();
        let found = tokio::time::timeout(ANSWER, ask(&shell, login, &names)).await;
        let json = found
            .ok()
            .flatten()
            .and_then(|found| serde_json::to_vec(&found).ok());
        state.with_mut(|s| {
            s.app_slot_mut::<Looked>().0 = Some(Instant::now() + FRESH);
            if let Some(json) = json {
                s.metadata_set(&Scope::Global, INSTALLED_AGENTS_KEY, json);
            }
        });
    });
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
