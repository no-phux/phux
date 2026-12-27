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

use phux_protocol::ids::ResourceKind;
use phux_protocol::wire::frame::typed_document::is_textual;
use serde_json::{Value, json};

use crate::tree::{Document, Kind, image_size};

/// `schema_version` of the documents this module builds.
pub(crate) const SCHEMA_VERSION: u8 = 1;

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
