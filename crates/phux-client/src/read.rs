//! Kind dispatch for the verbs that address one resource.
//!
//! `phux snapshot` and `phux wait` read a document by its kind; `phux
//! send-keys` and every other verb that reaches a Terminal only (`run`,
//! `paste`, `resize`, `upload`, `take`, `give`, `signal`, `ask`, `rec`, and
//! the agent input verbs) refuse any other kind.
//!
//! Their MCP tools route through it too, but read a Terminal only, so they keep their
//! read-only annotation and name the per-kind tool for a document.
//!
//! The kind catalog ([`phux_protocol::kinds`]) decides. Each verb names the
//! Terminal facet method it sends ([`Verb::terminal_method`]); a kind whose
//! facet carries it takes the verb: today the Terminal. The document kinds
//! are read through an attach ([`crate::tree`]); their input goes to their
//! producer as typed intents, which keys do not map onto, so the input
//! verbs refuse them. Any other kind, or one this build does not know, is
//! refused with [`WrongKind`] before anything is sent.

use std::borrow::Cow;
use std::path::Path;

use phux_protocol::ids::{ResourceId, ResourceKind};
use phux_protocol::kinds;
use phux_protocol::wire::frame::typed_document::is_textual;
use serde_json::{Value, json};

use crate::attach::connection::Connection;
use crate::selector::format_terminal_id;
use crate::tree::{self, Document, Kind, TreeError, image_size};

pub use crate::selector::Resolved;

/// `schema_version` of the documents this module builds.
pub const SCHEMA_VERSION: u8 = 1;

/// A verb that dispatches on its target's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// Read the resource once.
    Snapshot,
    /// Block until its content matches.
    Wait,
    /// Type keys into it.
    SendKeys,
    /// Paste text into it.
    Paste,
    /// Run a shell command in it.
    Run,
    /// Set its grid.
    Resize,
    /// Put a file beside its process.
    Upload,
    /// Seize its input lease.
    Take,
    /// Release its input lease.
    Give,
    /// Signal its process group.
    Signal,
    /// Report that its agent is asking.
    Ask,
    /// Record its screen.
    Rec,
    /// `phux agent send-keys`.
    AgentSendKeys,
    /// `phux agent prompt`.
    AgentPrompt,
    /// `phux agent answer`.
    AgentAnswer,
    /// `phux agent start`.
    AgentStart,
    /// `phux agent report-state`.
    AgentReportState,
}

impl Verb {
    /// Every verb, for the tests that walk the catalog.
    pub const ALL: [Self; 17] = [
        Self::Snapshot,
        Self::Wait,
        Self::SendKeys,
        Self::Paste,
        Self::Run,
        Self::Resize,
        Self::Upload,
        Self::Take,
        Self::Give,
        Self::Signal,
        Self::Ask,
        Self::Rec,
        Self::AgentSendKeys,
        Self::AgentPrompt,
        Self::AgentAnswer,
        Self::AgentStart,
        Self::AgentReportState,
    ];

    /// The CLI verb's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Snapshot => "snapshot",
            Self::Wait => "wait",
            Self::SendKeys => "send-keys",
            Self::Paste => "paste",
            Self::Run => "run",
            Self::Resize => "resize",
            Self::Upload => "upload",
            Self::Take => "take",
            Self::Give => "give",
            Self::Signal => "signal",
            Self::Ask => "ask",
            Self::Rec => "rec",
            Self::AgentSendKeys => "agent send-keys",
            Self::AgentPrompt => "agent prompt",
            Self::AgentAnswer => "agent answer",
            Self::AgentStart => "agent start",
            Self::AgentReportState => "agent report-state",
        }
    }

    /// The Terminal facet method the verb sends, as the kind catalog names
    /// it. `rec` attaches the output stream, which every kind has; it
    /// records a screen, so it needs the kind that has one.
    #[must_use]
    pub(crate) const fn terminal_method(self) -> &'static str {
        match self {
            Self::Snapshot | Self::Wait | Self::Rec => "GET_SCREEN",
            Self::SendKeys | Self::Paste | Self::Run => "ROUTE_INPUT",
            Self::AgentSendKeys | Self::AgentPrompt | Self::AgentAnswer | Self::AgentStart => {
                "APPLY_INPUT"
            }
            Self::Resize => "RESIZE_TERMINAL",
            Self::Upload => "PUT_FILE",
            Self::Take => "ACQUIRE_INPUT",
            Self::Give => "RELEASE_INPUT",
            Self::Signal => "SIGNAL_TERMINAL",
            Self::Ask => "REPORT_ASKED",
            Self::AgentReportState => "REPORT_AGENT_STATE",
        }
    }

    /// Whether the verb types text a document's producer takes as typed
    /// intents. `run` and `agent start` type a shell command line, which a
    /// document has no shell for.
    const fn types(self) -> bool {
        matches!(
            self,
            Self::SendKeys
                | Self::Paste
                | Self::AgentSendKeys
                | Self::AgentPrompt
                | Self::AgentAnswer
        )
    }
}

/// How a verb reaches its resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The Terminal facet: `GET_SCREEN` to read, `ROUTE_INPUT` to type.
    Terminal,
    /// A document kind, read through an attach.
    Document(Kind),
}

/// A verb that does not apply to its resource's kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{}` does not apply to {}, {}", verb.name(), format_terminal_id(resource), kind_label(*kind))]
pub struct WrongKind {
    /// The resource named.
    pub resource: ResourceId,
    /// Its kind.
    pub kind: ResourceKind,
    /// The verb refused.
    pub verb: Verb,
    /// The resource it is bound to, when the inventory names one.
    pub parent: Option<ResourceId>,
}

impl WrongKind {
    /// What to do instead, naming the resource.
    #[must_use]
    pub fn remedy(&self) -> String {
        let id = format_terminal_id(&self.resource);
        if kinds::kind_spec(self.kind).is_none() {
            return "this phux does not know the resource's kind; update phux".to_owned();
        }
        match (self.verb, document_kind(self.kind)) {
            // A page's or a window's tree and surface take page input.
            (verb, Some(Kind::Tree | Kind::Surface)) if verb.types() => format!(
                "its producer takes typed intents: `phux agent page type {id} TEXT` or \
                 `phux agent page key {id} KEY`"
            ),
            (Verb::SendKeys, Some(Kind::Document)) => {
                "a typed document takes no keys: its producer publishes it".to_owned()
            }
            (verb, Some(Kind::Document)) if verb.types() => {
                "a typed document takes no input: its producer publishes it".to_owned()
            }
            (Verb::Wait, Some(Kind::Surface)) => format!(
                "a surface is pixels, not text: read it with `phux snapshot {id} --out FILE`, \
                 or wait on the accessibility tree beside it"
            ),
            _ if self.kind == ResourceKind::AgentSession => self.agent_session_remedy(&id),
            _ => "address a Terminal; `phux ls --json` lists each resource's kind".to_owned(),
        }
    }

    /// An agent session runs in a Terminal, its parent pane: the verb
    /// reaches that pane, and `phux agent log` reads the session itself.
    fn agent_session_remedy(&self, id: &str) -> String {
        let pane = self.parent.as_ref().map_or_else(
            || "its parent pane".to_owned(),
            |parent| format!("its parent pane {}", format_terminal_id(parent)),
        );
        match self.verb {
            Verb::Snapshot | Verb::Wait | Verb::Rec => {
                format!("read an agent session with `phux agent log {id}`; {pane} has the screen")
            }
            verb if verb.types() || matches!(verb, Verb::Run | Verb::AgentStart) => format!(
                "type into {pane}, where the agent runs; `phux agent log {id}` reads the session"
            ),
            _ => format!("address {pane}, the terminal the agent runs in"),
        }
    }
}

/// How `verb` reaches `resolved`, read from the kind catalog.
///
/// # Errors
///
/// [`WrongKind`] when the verb does not apply to the kind: an
/// `AgentSession`, a kind this build does not know, a document for any verb
/// but `snapshot` and `wait`, or a pixel surface for `wait`, which has no
/// text.
pub fn route(verb: Verb, resolved: &Resolved) -> Result<Route, WrongKind> {
    let refuse = || wrong_kind(verb, resolved);
    let spec = kinds::kind_spec(resolved.kind).ok_or_else(refuse)?;
    if spec
        .methods
        .iter()
        .any(|method| method.name == verb.terminal_method())
    {
        return Ok(Route::Terminal);
    }
    match (verb, document_kind(resolved.kind)) {
        (Verb::Snapshot, Some(kind)) | (Verb::Wait, Some(kind @ (Kind::Tree | Kind::Document))) => {
            Ok(Route::Document(kind))
        }
        _ => Err(refuse()),
    }
}

/// [`route`] for a verb that reaches a Terminal only: `Ok` when `resolved`
/// takes it on the Terminal facet. Read from the snapshot the target was
/// resolved against, so a Terminal costs no round trip.
///
/// # Errors
///
/// [`WrongKind`] for any other kind, a document included.
pub(crate) fn require_terminal(verb: Verb, resolved: &Resolved) -> Result<(), WrongKind> {
    match route(verb, resolved)? {
        Route::Terminal => Ok(()),
        Route::Document(_) => Err(wrong_kind(verb, resolved)),
    }
}

fn wrong_kind(verb: Verb, resolved: &Resolved) -> WrongKind {
    WrongKind {
        resource: resolved.id.clone(),
        kind: resolved.kind,
        verb,
        parent: resolved.parent.clone(),
    }
}

/// The document kind `kind` names, if it is one.
const fn document_kind(kind: ResourceKind) -> Option<Kind> {
    match kind {
        ResourceKind::AccessibilityTree => Some(Kind::Tree),
        ResourceKind::PixelSurface => Some(Kind::Surface),
        ResourceKind::Document => Some(Kind::Document),
        _ => None,
    }
}

/// How a message names `kind`, with its article: `an accessibility tree`.
#[must_use]
pub(crate) fn kind_label(kind: ResourceKind) -> String {
    match kind {
        ResourceKind::Terminal => "a terminal".to_owned(),
        ResourceKind::Process => "a process".to_owned(),
        ResourceKind::AgentSession => "an agent session".to_owned(),
        ResourceKind::AccessibilityTree => "an accessibility tree".to_owned(),
        ResourceKind::PixelSurface => "a pixel surface".to_owned(),
        ResourceKind::Document => "a document".to_owned(),
        other => format!("a resource of kind {other}"),
    }
}

/// The text of a document of `kind`: a tree's JSON, or a typed document
/// whose content type is text. `None` for a surface or a binary document.
#[must_use]
pub fn text_of(kind: Kind, document: &Document) -> Option<Cow<'_, str>> {
    let textual = match kind {
        Kind::Tree => true,
        Kind::Surface => false,
        Kind::Document => document.content_type.as_deref().is_some_and(is_textual),
    };
    textual.then(|| String::from_utf8_lossy(&document.bytes))
}

/// `text` made safe to print to a terminal: a control character cannot act.
///
/// A document's text is the producer's, and a raw ESC, CSI or OSC in it
/// would drive the reader's terminal: write its clipboard (OSC 52), retitle
/// it, or forge a status report (OSC 7501). Newline and tab pass; a CRLF
/// line end becomes a newline. Every other C0 control and DEL becomes its
/// visible Control Pictures sign (ESC is `␛`, a lone CR `␍`, DEL `␡`), and a
/// C1 control (U+0080 to U+009F) becomes U+FFFD.
#[must_use]
pub(crate) fn terminal_safe(text: &str) -> Cow<'_, str> {
    let unsafe_char = |c: char| c.is_control() && c != '\n' && c != '\t';
    if !text.contains(unsafe_char) {
        return Cow::Borrowed(text);
    }
    let mut safe = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\t' => safe.push(c),
            '\u{7f}' => safe.push('\u{2421}'),
            c if u32::from(c) < 0x20 => {
                safe.push(char::from_u32(0x2400 + u32::from(c)).unwrap_or('\u{fffd}'));
            }
            c if c.is_control() => safe.push('\u{fffd}'),
            c => safe.push(c),
        }
    }
    Cow::Owned(safe)
}

/// A document's text as a terminal shows it: [`text_of`], made
/// [`terminal_safe`], ending in a newline. `None` when it has no text.
#[must_use]
pub fn terminal_text(kind: Kind, document: &Document) -> Option<String> {
    let text = text_of(kind, document)?;
    let mut safe = terminal_safe(&text).into_owned();
    if !safe.is_empty() && !safe.ends_with('\n') {
        safe.push('\n');
    }
    Some(safe)
}

/// The newest document of `resource`, over a fresh connection.
pub async fn document(socket: &Path, resource: &ResourceId) -> Result<Document, TreeError> {
    let mut conn = Connection::connect(socket).await?;
    tree::snapshot(&mut conn, resource).await
}

/// A typed document as `phux snapshot --json` prints it: the facts
/// `phux agent doc snapshot --json` prints, and its `text` when the content
/// type is text.
#[must_use]
pub fn document_json(document: &Document) -> Value {
    let size = image_size(&document.bytes).ok();
    json!({
        "schema_version": SCHEMA_VERSION,
        "seq": document.seq,
        "bytes": document.bytes.len(),
        "content_type": document.content_type,
        "format": size.map(|s| s.0.name()),
        "width": size.map(|s| s.1),
        "height": size.map(|s| s.2),
        "text": text_of(Kind::Document, document),
    })
}

#[cfg(test)]
mod tests;
