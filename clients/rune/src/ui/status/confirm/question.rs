//! What a held action asks: a short question, then what it would end, as a
//! Mac alert puts its message over its informative text.

use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::text::quoted;

use crate::desk::{Desk, Pending};

/// How many running programs a close names before "+N more".
const NAMED: usize = 3;

/// A held action's words: the question, what doing it ends, and the word
/// for doing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ui) struct Question {
    pub title: String,
    pub body: Option<String>,
    pub verb: &'static str,
}

impl Question {
    const fn new(title: String, body: Option<String>, verb: &'static str) -> Self {
        Self { title, body, verb }
    }
}

/// What a question can say about the panes and tabs it names. A bare
/// function names each pane by its address and knows nothing else.
pub(in crate::ui) trait Names {
    /// A pane as the person knows it ([`super::called`]).
    fn pane(&self, id: &ResourceId) -> String;
    /// The name of the tab holding `panes`.
    fn tab(&self, _panes: &[ResourceId]) -> Option<String> {
        None
    }
    /// What `pane` runs, unless shell integration vouches it sits idle at
    /// its prompt.
    fn running(&self, _pane: &ResourceId) -> Option<String> {
        None
    }
    /// How long the server keeps `panes` running after a close so Undo can
    /// bring them back, in seconds; `None` when closing ends them.
    fn undo_secs(&self, _panes: &[ResourceId]) -> Option<u32> {
        None
    }
    /// The terminals of `session` that closing it would hold or end.
    fn session_panes(&self, _session: SessionKey) -> Vec<ResourceId> {
        Vec::new()
    }
}

impl<F: Fn(&ResourceId) -> String> Names for F {
    fn pane(&self, id: &ResourceId) -> String {
        self(id)
    }
}

/// The window's own names: the sidebar's, the strip's, and each pane's
/// foreground command.
pub(super) struct On<'a>(pub &'a Desk);

impl Names for On<'_> {
    fn pane(&self, id: &ResourceId) -> String {
        super::called(self.0, id)
    }

    fn tab(&self, panes: &[ResourceId]) -> Option<String> {
        let tabs = &self.0.connection.tabs.list;
        let tab = tabs
            .iter()
            .find(|tab| panes.iter().all(|id| tab.holds(id)))?;
        Some(self.0.tab_label(tab))
    }

    fn running(&self, pane: &ResourceId) -> Option<String> {
        if self.0.vouched_idle(pane) {
            return None;
        }
        let topology = self.0.connection.topology.as_ref()?;
        topology.pane(pane)?.foreground.clone()
    }

    fn undo_secs(&self, panes: &[ResourceId]) -> Option<u32> {
        self.0.undo_secs(panes)
    }

    fn session_panes(&self, session: SessionKey) -> Vec<ResourceId> {
        self.0.session_panes(session)
    }
}

/// What a close that Undo can take back says instead of "ends": its
/// programs keep running for the time limit.
fn kept(who: &str, secs: u32) -> String {
    let span = match secs {
        60 => "a minute".to_owned(),
        s if s % 60 == 0 => format!("{} minutes", s / 60),
        s => format!("{s} seconds"),
    };
    format!("{who} for {span}, so you can undo this.")
}

/// A close's body: what ends, unless Undo can bring `panes` back. `many`
/// says it of them all.
fn ends(panes: &[ResourceId], names: &dyn Names, many: bool) -> String {
    let (ends, keeps) = if many {
        (
            "Anything running in them ends.",
            "Their programs keep running",
        )
    } else {
        ("Anything running in it ends.", "Its program keeps running")
    };
    names
        .undo_secs(panes)
        .map_or_else(|| ends.to_owned(), |secs| kept(keeps, secs))
}

/// What a held action would do, and the word for doing it. The key that
/// does it is drawn beside the word as its keycap ([`super::keys`]), never
/// spelt into it. `touch` has no keys, so its clipboard question names
/// none.
pub(in crate::ui) fn question(pending: &Pending, touch: bool, names: &dyn Names) -> Question {
    let ask = |title: String, verb| Question::new(title, None, verb);
    match pending {
        Pending::Mirror(source, target) => Question::new(
            format!(
                "Start a read-only {} mirror of {} in a new pane?",
                source.verb(),
                quoted(target)
            ),
            Some(format!(
                "{} The mirror can't type into the browser or app, or move it.",
                source.prerequisites()
            )),
            "Start",
        ),
        Pending::Paste(_, held) => paste(held),
        #[cfg(feature = "line2")]
        Pending::PasteInto(_, held) => paste(held),
        Pending::SendDraft(owner) => Question::new(
            owner.terminal().map_or_else(
                || "Send this draft?".to_owned(),
                |terminal| format!("Send this draft to {}?", names.pane(terminal)),
            ),
            Some("Line breaks may run as separate commands.".to_owned()),
            "Send draft",
        ),
        Pending::Close(terminal) => Question::new(
            format!("Close {}?", names.pane(terminal)),
            Some(ends(std::slice::from_ref(terminal), names, false)),
            "Close",
        ),
        Pending::CloseTab(panes) => close_tab(panes, names),
        Pending::CloseTabs(tabs) => Question::new(
            format!("Close {} tabs?", tabs.len()),
            Some(ends(&tabs.concat(), names, true)),
            "Close",
        ),
        Pending::ClosePanes(panes) if panes.len() == 1 => Question::new(
            "Close the other pane?".to_owned(),
            Some(ends(panes, names, false)),
            "Close",
        ),
        Pending::ClosePanes(panes) => Question::new(
            format!("Close the other {} panes?", panes.len()),
            Some(ends(panes, names, true)),
            "Close",
        ),
        Pending::ClipboardRead(terminal, _) => ask(
            format!(
                "{} wants to read your clipboard.{}",
                names.pane(terminal),
                if touch {
                    ""
                } else {
                    " A allows this pane until reconnect."
                }
            ),
            "Allow once",
        ),
        Pending::ClipboardWrite(terminal, text) => ask(
            format!(
                "{} wants to set your clipboard ({} characters).",
                names.pane(terminal),
                text.chars().count()
            ),
            "Allow",
        ),
        // Its pane by address: a title is the program's to write.
        Pending::OpenUrl(asked) => ask(
            format!(
                "{} on {} asks to open this link here:",
                asked.terminal, asked.machine
            ),
            "Open",
        ),
        #[cfg(feature = "line2")]
        Pending::Visit(_) => ask("Open this link?".to_owned(), "Open"),
        // A prompt that looks at the folder may run what is set up in it.
        Pending::Folder(folder) => Question::new(
            format!("Open a pane in {}?", quoted(folder.display())),
            Some("A link asks for it.".to_owned()),
            "Open",
        ),
        Pending::SshSign(text) => ask(text.clone(), "Sign"),
        Pending::CloseSession(key, name) => Question::new(
            format!("Close session {}?", quoted(name)),
            Some(close_session_body(*key, names)),
            "Close session",
        ),
    }
}

/// Closing a session's body: everything ends, unless Undo keeps its
/// terminals running for the time limit (`Desk::hold_session`).
fn close_session_body(session: SessionKey, names: &dyn Names) -> String {
    let panes = names.session_panes(session);
    let Some(secs) = (!panes.is_empty())
        .then(|| names.undo_secs(&panes))
        .flatten()
    else {
        return "Everything running in it ends.".to_owned();
    };
    let who = if panes.len() == 1 {
        "Its program keeps running"
    } else {
        "Its programs keep running"
    };
    kept(who, secs)
}

/// Closing a tab names it, then what is running in it that would end: at
/// most [`NAMED`] programs, then how many more.
fn close_tab(panes: &[ResourceId], names: &dyn Names) -> Question {
    let title = match (names.tab(panes), panes.len()) {
        (Some(tab), _) => format!("Close {}?", quoted(tab)),
        (None, 1) => "Close this tab?".to_owned(),
        (None, n) => format!("Close this tab and its {n} panes?"),
    };
    let mut running: Vec<String> = Vec::new();
    for program in panes.iter().filter_map(|pane| names.running(pane)) {
        if !running.contains(&program) {
            running.push(program);
        }
    }
    // What becomes of the programs named: they end, or wait for Undo.
    let then = |one: bool| match (names.undo_secs(panes), one) {
        (None, true) => "It ends when the tab closes.".to_owned(),
        (None, false) => "They end when the tab closes.".to_owned(),
        (Some(secs), true) => kept("It keeps running", secs),
        (Some(secs), false) => kept("They keep running", secs),
    };
    let body = match running.len() {
        0 => ends(panes, names, panes.len() != 1),
        1 => format!("Running: {}. {}", running[0], then(true)),
        n => {
            let shown = running[..n.min(NAMED)].join(", ");
            let more = n.saturating_sub(NAMED);
            let more = if more > 0 {
                format!(" +{more} more")
            } else {
                String::new()
            };
            format!("Running: {shown}{more}. {}", then(false))
        }
    };
    Question::new(title, Some(body), "Close")
}

fn paste(held: &str) -> Question {
    let lines = held.lines().count().max(1);
    let plural = if lines == 1 { "" } else { "s" };
    Question::new(
        format!("Paste {lines} line{plural}?"),
        Some("Each line would run as a typed command.".to_owned()),
        "Paste",
    )
}
