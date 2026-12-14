//! `answer-pick`: the TUI picker's answer to a `phux pick`, typed into its
//! pane as a client's question card types one.

use phux_client_core::ask::{answer_text_refusal, parse_ask_title};
use phux_client_core::keys::named;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};

use super::ActionCall;
use crate::attach::input_dispatch::args::{resource_id_arg, str_arg};

/// The action a picker row (or its Escape) commits.
pub(in crate::attach) const ANSWER_PICK: &str = "answer-pick";

/// Type `text` and Enter, or with no `text` Escape, into the `resource`
/// pane, only while its `phux pick` still asks `id`.
pub(in crate::attach) fn answer_pick(
    ActionCall {
        resolved,
        panes,
        effects,
        ..
    }: ActionCall<'_, '_>,
) {
    let pane = resource_id_arg(resolved);
    let asking = pane
        .as_ref()
        .and_then(|pane| panes.get(pane))
        .and_then(|slot| parse_ask_title(&slot.last_title))
        .filter(|marker| marker.is_pick() && str_arg(resolved, "id") == Some(marker.id.clone()));
    let (Some(pane), Some(_)) = (pane, asking) else {
        effects.bell = true;
        return;
    };
    let events = match str_arg(resolved, "text") {
        Some(text) if answer_text_refusal(&text).is_none() => vec![
            InputEvent::Paste(PasteEvent {
                trust: PasteTrust::Trusted,
                data: text.into_bytes(),
            }),
            InputEvent::Key(named(PhysicalKey::Enter)),
        ],
        Some(_) => {
            effects.bell = true;
            return;
        }
        None => vec![InputEvent::Key(named(PhysicalKey::Escape))],
    };
    effects.type_input = Some((pane, events));
}
