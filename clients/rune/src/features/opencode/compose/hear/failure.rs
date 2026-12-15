//! Failure wording and safe draft restoration for OpenCode composer writes.

use std::collections::HashMap;

use opencode_kit::model::Attachment;
use opencode_kit::wire_error::{WireError, WireKind};
use rune::TextEdit;
use session_view::composer::ComposerState;

/// What went wrong with a call, in a few plain words.
pub(super) fn reason(error: &WireError) -> String {
    match &error.kind {
        WireKind::Unreachable(_) => "it isn't answering".to_owned(),
        WireKind::TimedOut | WireKind::Dropped(_) => "the connection dropped".to_owned(),
        WireKind::Status {
            status: 401 | 403, ..
        } => "it turned the password away".to_owned(),
        WireKind::Status { status: 404, .. } => "it no longer has that request".to_owned(),
        WireKind::Status {
            message: Some(m), ..
        } if !m.trim().is_empty() && m.len() <= 120 => m.trim().trim_end_matches('.').to_owned(),
        _ => "it couldn't take it".to_owned(),
    }
}

/// Why a prompt didn't go, and what became of it: `back` says whether its
/// words and files returned to the field.
pub(super) fn failed_prompt(error: &WireError, back: bool) -> String {
    if error.failed_for_sure() {
        return if back {
            format!(
                "Not sent: {}. Your prompt is back in the field.",
                reason(error)
            )
        } else {
            format!("Not sent: {}.", reason(error))
        };
    }
    // The request may have arrived: never send it again unasked, and never
    // add it to the words or files typed since.
    if back {
        "Delivery unconfirmed: it may have arrived. Your prompt is back in the field; check the \
         timeline before sending again."
            .to_owned()
    } else {
        "Delivery unconfirmed: it may have arrived. Your newer input was left as it is; check the \
         timeline."
            .to_owned()
    }
}

/// Whether `session`'s composer still has no new words, composition or files.
fn clear(draft: &TextEdit, attached: &ComposerState, session: &str) -> bool {
    draft.text.is_empty()
        && !draft.is_composing()
        && attached.files(session).is_empty()
        && attached.paths(session).is_empty()
        && attached.uploading(session).is_empty()
}

/// A prompt that may not have gone, back where it came from, unless the
/// person has typed or attached something since. Never beside newer input,
/// never replayed, and its focused state stays as the field has it.
pub(super) fn restore(
    drafts: &mut HashMap<String, TextEdit>,
    attached: &mut ComposerState,
    session: &str,
    text: &str,
    files: Vec<Attachment>,
) -> bool {
    let draft = drafts.entry(session.to_owned()).or_default();
    if !clear(draft, attached, session) {
        return false;
    }
    let focused = draft.focused;
    *draft = TextEdit::new(text);
    draft.focused = focused;
    attached.restore(session, files, Vec::new());
    true
}
