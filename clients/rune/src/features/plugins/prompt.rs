//! Native searchable picker/input. Every mounted callback names its invocation
//! and request; a retired editor can neither submit nor cancel a newer prompt.
use super::dialogue::Prompt;
use crate::desk::Desk;
use crate::ui::{Paint, Sheet, Tokens};
use rune::{El, Key, KeyEvent, col, text, text_input};

pub(super) fn shown(desk: &Desk) -> bool {
    desk.plugins
        .dialogue
        .as_ref()
        .is_some_and(|d| d.prompt.is_some())
}

fn owns(desk: &Desk, serial: u64, request: u64) -> bool {
    desk.plugins.dialogue.as_ref().is_some_and(|d| {
        d.serial == serial && d.prompt.as_ref().is_some_and(|p| p.request == request)
    })
}

fn cancel(desk: &mut Desk, serial: u64, request: u64) {
    if owns(desk, serial, request) {
        desk.cancel_plugin_prompt();
    }
}

pub(super) fn key(desk: &mut Desk, event: &KeyEvent) -> bool {
    let Some(prompt) = desk
        .plugins
        .dialogue
        .as_mut()
        .and_then(|d| d.prompt.as_mut())
    else {
        return false;
    };
    let serial = prompt.serial;
    let request = prompt.request;
    match event.key {
        Key::Escape => desk.cancel_plugin_prompt(),
        Key::Enter => desk.answer_plugin_prompt(serial, request, None),
        Key::Down => {
            prompt.selected = (prompt.selected + 1).min(prompt.hits().len().saturating_sub(1));
        }
        Key::Up => {
            prompt.selected = prompt.selected.saturating_sub(1);
        }
        _ => return false,
    }
    true
}

fn field(prompt: &Prompt, t: &Tokens) -> El {
    let (serial, request) = (prompt.serial, prompt.request);
    let field = text_input(&prompt.edit, t.ty.body)
        .key("extension-query")
        .label(if prompt.items.is_some() {
            "Search extension choices"
        } else {
            "Extension input"
        })
        .autofocus();
    let field = if prompt.items.is_some() {
        field.single_line()
    } else {
        field
    };
    field
        .w_full()
        .color(t.roles.text.text.paint())
        .on_edit(move |d: &mut Desk| {
            if let Some(prompt) = d
                .plugins
                .dialogue
                .as_mut()
                .filter(|d| d.serial == serial)
                .and_then(|d| d.prompt.as_mut())
                .filter(|p| p.request == request)
            {
                &mut prompt.edit
            } else {
                &mut d.plugins.retired_edit
            }
        })
        .on_input_key(move |d: &mut Desk, event, _| {
            if owns(d, serial, request) {
                key(d, event)
            } else {
                true
            }
        })
        .on_input_change(move |d: &mut Desk, _| {
            if !owns(d, serial, request) {
                return;
            }
            if let Some(prompt) = d.plugins.dialogue.as_mut().and_then(|d| d.prompt.as_mut()) {
                prompt.selected = 0;
            }
        })
        .on_submit(move |d: &mut Desk, _| d.answer_plugin_prompt(serial, request, None))
}

fn choice(prompt: &Prompt, item: &phux_plugin::wire::PickItem, index: usize, t: &Tokens) -> El {
    let (serial, request) = (prompt.serial, prompt.request);
    let id = item.id.clone();
    let face = col()
        .key(format!("extension-choice-{index}"))
        .w_full()
        .padding(t.space.s2)
        .role("option")
        .label(item.label.clone())
        .focusable(true)
        .focus_selected(index == prompt.selected)
        .child(
            text(item.label.clone())
                .font(t.ty.label)
                .color(t.roles.text.text.paint()),
        )
        .child(
            text(item.detail.clone())
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint()),
        );
    let face = if index == prompt.selected {
        crate::ui::lifted(face, t)
    } else {
        face
    };
    t.kit
        .interactive(face)
        .on_press(move |d: &mut Desk| d.answer_plugin_prompt(serial, request, Some(id.clone())))
}

pub(super) fn sheet(desk: &Desk, t: &Tokens) -> Option<El> {
    let prompt = desk.plugins.dialogue.as_ref()?.prompt.as_ref()?;
    let (serial, request) = (prompt.serial, prompt.request);
    let rows = prompt
        .hits()
        .into_iter()
        .enumerate()
        .map(|(index, item)| choice(prompt, item, index, t));
    let body = col()
        .w_full()
        .gap(t.space.s2)
        .child(field(prompt, t))
        .children(prompt.items.is_none().then(|| {
            rune_kit::Button::new("Submit")
                .on_press(move |d: &mut Desk| d.answer_plugin_prompt(serial, request, None))
                .build(&t.kit)
                .key("extension-submit")
        }))
        .child(
            col()
                .key("extension-choices")
                .role("listbox")
                .w_full()
                .max_h(crate::ui::tokens::layout::PLUGIN_UI.panel)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .children(rows),
        );
    Some(frame(desk, prompt, body, t))
}

/// The prompt as the window's dialogue, every callback naming its
/// invocation and request.
fn frame(desk: &Desk, prompt: &Prompt, body: El, t: &Tokens) -> El {
    let (serial, request) = (prompt.serial, prompt.request);
    Sheet::dialogue("extension-dialogue", prompt.title.clone(), move |d| {
        cancel(d, serial, request);
    })
    .close_as("extension-close", "Cancel extension prompt")
    .hints(vec![("↩", "choose"), ("esc", "cancel")])
    .build(desk, body, t)
}
