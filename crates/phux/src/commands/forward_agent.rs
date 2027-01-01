//! `phux forward --agent`: serve this machine's ssh-agent to the panes on
//! a phux server (`docs/ssh.md#ssh-agent`). Runs until Ctrl-C.
//!
//! The server sends each pane request as an event;
//! [`AgentServing`] answers it from the local agent, a signature only after
//! the user says yes to it here (or ran with `--yes`).

use std::io::{BufRead as _, IsTerminal as _};
use std::sync::Arc;

use phux_client_runtime::agent_forward::{AgentServing, Consent, Question, local_agent};

/// Ask on stderr, read the answer from stdin.
fn ask_terminal(question: &Question) {
    eprint!(
        "phux: let {} sign with {}? [y/N] ",
        question.asker(None),
        question.key
    );
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    let yes = matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes");
    if !yes {
        info!("refused");
    }
    question.answer(yes);
}

/// The keys `host`'s `[[remote]]` entry limits it to.
pub(super) fn allowed_keys(host: &str) -> Option<Vec<String>> {
    let target = super::remote_target::parse_target(host).ok()?;
    let entry = super::remote_target::find_entry(&target)?;
    phux_config::loader::load()
        .ok()?
        .remote
        .into_iter()
        .nth(entry.index)?
        .forward_agent_keys
}

/// This computer's agent, as a server gets it.
pub(super) struct Served {
    pub(super) serving: Arc<AgentServing>,
    /// How a signature gets its yes, for the person.
    pub(super) how: &'static str,
    /// What the server is called.
    pub(super) host: String,
}

/// The agent here for `host`, or why there is none. `yes` signs all.
pub(super) fn of_this_computer(host: Option<String>, yes: bool) -> Result<Served, String> {
    let agent = local_agent(None)?;
    let (consent, how) = if yes {
        (Consent::Always, "signing without asking")
    } else if std::io::stdin().is_terminal() {
        let ask = Consent::Ask(Box::new(|question| ask_terminal(&question)));
        (ask, "each signature is asked here")
    } else {
        let how = "listing keys only: stdin is not a terminal, so every signature is refused \
                   (--yes signs without asking)";
        (Consent::Never, how)
    };
    let keys = host.as_deref().and_then(allowed_keys);
    let host = host.unwrap_or_else(|| "the local phux server".to_owned());
    let serving = Arc::new(AgentServing::new(agent, host.clone(), keys, consent));
    Ok(Served { serving, how, host })
}
