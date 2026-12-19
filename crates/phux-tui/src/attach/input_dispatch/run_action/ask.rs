//! A pane's question (`phux ask`, a `phux-ask` title, an agent's ask): the
//! list `next-attention` opens on it, and `answer-ask`, which its rows commit.

use std::collections::BTreeMap;

use phux_client_core::ask::AskMarker;

use super::{ActionCall, DispatchCtx, ResourceId};
use crate::attach::input_dispatch::args::str_arg;
use crate::attach::input_dispatch::effects::AskReply;
use crate::render::Theme;
use crate::render::overlay::{SelectItem, SelectList};

/// The question as a list: one row per suggested answer, then one that puts
/// it away. A question with no suggestions is answered in the pane.
pub(super) fn question_list(ask: &AskMarker, theme: &Theme) -> SelectList {
    let row = |text: Option<&str>| {
        let mut args = BTreeMap::from([("id".to_owned(), toml::Value::from(ask.id.as_str()))]);
        if let Some(text) = text {
            args.insert("text".to_owned(), toml::Value::from(text));
        }
        crate::attach::resolved("answer-ask", args)
    };
    let mut items: Vec<SelectItem> = ask
        .suggestions
        .iter()
        .map(|text| SelectItem::new(text.as_str(), row(Some(text))))
        .collect();
    items.push(SelectItem::new("Dismiss the question", row(None)));
    let list = SelectList::new(ask.question.as_str(), items, theme);
    if ask.suggestions.is_empty() {
        list.with_footer_status("Esc, then type your answer in the pane")
    } else {
        list
    }
}

/// `answer-ask { id, text? }`: type `text` and Enter into the focused pane,
/// then withdraw its question; without `text`, only withdraw it. A question
/// the pane no longer asks bells. Nothing is typed once the pane's own shell
/// has the foreground again, at its prompt: the answer would run as a command.
pub(in crate::attach) fn answer_ask(
    ActionCall {
        resolved,
        ctx,
        focused,
        panes,
        effects,
    }: ActionCall<'_, '_>,
) {
    let id = str_arg(resolved, "id").unwrap_or_default();
    let Some((pane, slot)) = focused
        .and_then(|pane| panes.get_key_value(pane))
        .filter(|(_, slot)| slot.ask.as_ref().is_some_and(|ask| ask.id == id))
    else {
        effects.bell = true;
        return;
    };
    let mut text = str_arg(resolved, "text");
    if text.is_some() && slot.asker_gone {
        *ctx.rename_notice =
            Some("The program that asked has finished, so your answer was not typed".to_owned());
        text = None;
    }
    if let Some(text) = text.as_deref()
        && let Some(reason) =
            phux_client_core::ask::answer_text_refusal(text).or_else(|| pending_input(ctx, pane))
    {
        *ctx.rename_notice = Some(format!("Answer not typed: {reason}"));
        return;
    }
    effects.answer_ask = Some(AskReply {
        pane: pane.clone(),
        id,
        text,
    });
}

// Replies use raw input. They cannot overtake a paste or wait behind it:
// the prompt can change before the paste settles.
fn pending_input(ctx: &DispatchCtx<'_>, pane: &ResourceId) -> Option<String> {
    let journal = ctx.input_replay?.borrow();
    if journal.delivery_fenced(pane) {
        return Some("check the pane before answering".into());
    }
    journal
        .must_order_after(pane)
        .then(|| "wait for earlier pane input before answering".into())
}
