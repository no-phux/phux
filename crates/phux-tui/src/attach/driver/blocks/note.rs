//! What a person reads on a block that does not run, and what enter does
//! there.

use phux_client_core::blocks::{Request, SessionView};
use phux_core::block::{BlockKey, Outcome, Run, RunState};

/// What enter does to a block that does not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Enter {
    Starts,
    Ends,
    Nothing,
}

fn enter(view: &SessionView, key: BlockKey) -> Option<(Enter, Option<&Run>)> {
    let block = view.block(key)?;
    let run = block.run.as_deref();
    let does = match run.map(|run| run.state) {
        Some(RunState::Starting | RunState::Running | RunState::Stopping) => return None,
        Some(RunState::Lost) => Enter::Ends,
        None => Enter::Starts,
        Some(_) if block.facts.can_run_again => Enter::Starts,
        Some(_) => Enter::Nothing,
    };
    Some((does, run))
}

/// What its creator or the server says of it now.
fn said(view: &SessionView, key: BlockKey) -> Option<&str> {
    view.live_of(key)?.status.as_ref()?.note.as_deref()
}

/// What to say on a block, if it does not run.
pub(super) fn note(view: &SessionView, key: BlockKey) -> Option<String> {
    let (does, run) = enter(view, key)?;
    let what = match run {
        None => with_note("This was not started yet.", view, key),
        Some(run) if run.state == RunState::Lost => {
            "The server lost hold of this. It may still be running.".to_owned()
        }
        Some(run) => match run.outcome.as_ref().and_then(|outcome| outcome.known()) {
            Some(Outcome::Exited { code }) if *code != 0 => format!("This ended with code {code}."),
            Some(Outcome::Signaled { signal }) => format!("This was ended by signal {signal}."),
            Some(Outcome::NotStarted { .. }) => {
                let why = said(view, key).map_or_default(|why| format!(": {why}"));
                format!("This could not be started{why}.")
            }
            Some(Outcome::Unobserved) if run.server != view.server() => {
                with_note("This ended when the server was restarted.", view, key)
            }
            _ => "This ended.".to_owned(),
        },
    };
    let how = match does {
        Enter::Starts if run.is_none() => " Press Enter to start it.",
        Enter::Starts => " Press Enter to start it again.",
        Enter::Ends => " Press Enter to end it.",
        Enter::Nothing => "",
    };
    Some(what + how)
}

/// `what`, and what its creator says of starting it.
fn with_note(what: &str, view: &SessionView, key: BlockKey) -> String {
    said(view, key).map_or_else(|| what.to_owned(), |note| format!("{what} {note}"))
}

/// What to ask for when enter is pressed there.
pub(super) fn request(view: &SessionView, key: BlockKey) -> Option<Request> {
    let (does, run) = enter(view, key)?;
    match does {
        Enter::Starts => Some(Request::run_again(key, view.block(key)?.revision, None)),
        Enter::Ends => Some(Request::stop(key, run?.id, true)),
        Enter::Nothing => None,
    }
}
