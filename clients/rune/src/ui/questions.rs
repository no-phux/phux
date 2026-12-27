//! An ACP agent's question, answerable in place: its options as kit radios,
//! checkboxes and buttons, its fields as text, each sent only through the
//! agent's protocol. On a phone every control is a full-width touch target
//! whose words wrap.

use crate::ui::tokens::Voice;
use phux_protocol::ids::ResourceId;
use phux_protocol::native_agent::{NativeOption, NativeQuestion, NativeView};
use rune::{El, TextEdit, TextStyle, col, row, text, text_input};
use rune_kit::{ButtonVariant, Checkbox, RadioGroup, RadioItem};
use serde_json::{Value, json};

use super::delay::Waits;
use super::tokens::{Paint, Tokens};
use super::{Button, Field, Pressable, Size, error_line};
use crate::activity::Ask;
use crate::desk::Desk;
use crate::desk::questions::{CLOSED, Draft, Owner, Questions, SUBMITTING, Widget, response};

mod sending;

/// The agent session's view isn't here: only a streamed pane brings it.
const UNLOADED: &str = "Show its pane to load this question.";
const UNSUPPORTED: &str = "This agent asked for something phux can't show yet. Nothing was approved, and nothing was typed into a pane instead.";

/// Where a control's press goes.
struct At<'a> {
    owner: &'a Owner,
    retire_to: String,
    held: bool,
    phone: bool,
    /// The control an answer on its way was sent from.
    sending: Option<&'a str>,
    /// The window's waits, which time what says it is sending.
    waits: &'a Waits,
}

pub(super) const INBOX_FOCUS: &str = "inbox-question-focus";

/// What every pane's host is keyed with, before its terminal.
pub(crate) const PANE_HOST: &str = "pane-host-";

pub(super) fn pane_focus(terminal: &ResourceId) -> String {
    format!("{PANE_HOST}{terminal}")
}

/// A surviving region can receive retired editor focus, never text or an
/// answer. Negative Tab order preserves normal initial focus/navigation.
pub(super) fn retirement_target(element: El, key: impl Into<String>) -> El {
    let key = key.into();
    element
        .key(key.clone())
        .focusable(true)
        .tab_index(-1)
        // focus_return prefers a selected descendant; select the target itself
        // so it cannot resolve through this region to an answer control.
        .focus_selected(true)
        .on_key(move |_: &mut Desk, event, tx| {
            tx.focused() == Some(key.as_str()) && event.key == rune::Key::Enter
        })
}

impl At<'_> {
    /// `desktop`, or on a phone the body role, read at arm's length.
    const fn font(&self, desktop: TextStyle, t: &Tokens) -> TextStyle {
        if self.phone { t.ty.body } else { desktop }
    }

    /// A row of controls on the desktop; a column of them on a phone.
    fn actions(&self, t: &Tokens) -> El {
        let line = if self.phone { col() } else { row().flex_wrap() };
        line.w_full().gap(t.space.icon_gap)
    }
}

/// An ACP ask on `terminal`: its question's controls, or why there are none.
pub(crate) fn panel(desk: &Desk, terminal: &ResourceId, ask: &Ask, p: &Tokens) -> El {
    let t = p;
    let questions = &desk.inbox.questions;
    let Some((owner, view, draft)) = questions.open(terminal, &ask.id) else {
        let known = questions.views.contains_key(terminal);
        return note(if known { CLOSED } else { UNLOADED }, t);
    };
    let question = &draft.question;
    let at = At {
        owner,
        retire_to: if desk.inbox.open {
            INBOX_FOCUS.into()
        } else {
            pane_focus(terminal)
        },
        held: questions.held(owner),
        phone: desk.phone.is_some(),
        sending: questions.sending_from(owner),
        waits: &desk.waits,
    };
    let mut panel = col()
        .w_full()
        .gap(t.space.s2)
        .role("group")
        .label(question.title.clone())
        .description(question.message.clone());
    if !question.title.is_empty() && question.title != ask.text {
        let font = at.font(t.ty.label, t).semibold();
        panel = panel.child(say(&question.title, font, t));
    }
    if !question.message.is_empty() && question.message != ask.text {
        panel = panel.child(say(&question.message, at.font(t.ty.label, t), t));
    }
    if let Some(details) = details(question) {
        let mono = if at.phone {
            t.ty.mono
        } else {
            t.ty.mono_caption
        };
        panel = panel.child(
            text(details)
                .font(mono)
                .color(t.roles.text.dim.paint())
                .wrap(),
        );
    }
    panel = controls(panel, draft, &at, t);
    let mut actions = at.actions(t);
    if matches!(question.kind.as_str(), "input" | "editor" | "ask" | "form") {
        actions = actions.child(action(
            &at,
            Widget::Action("submit"),
            "Submit response",
            None,
            ButtonVariant::Submit,
            t,
        ));
    }
    let cancel = Some(json!({"cancelled": true}));
    panel = panel.child(actions.child(action(
        &at,
        Widget::Action("cancel"),
        "Cancel request",
        cancel,
        ButtonVariant::Outline,
        t,
    )));
    let held = super::inbox::held::line(
        desk,
        |send| matches!(send, crate::desk::HeldSend::Question { owner: o, .. } if o == owner),
        t,
    );
    status(panel.children(held), questions, view, &at, t)
}

/// Why nothing can be sent, and the question's latest status or error.
fn status(mut panel: El, questions: &Questions, view: &NativeView, at: &At<'_>, t: &Tokens) -> El {
    if !view.connected {
        panel = panel.child(note("The agent is disconnected. Nothing can be sent.", t));
    } else if !view.capabilities.questions.is_supported() {
        panel = panel.child(note("This agent can't take answers from here.", t));
    }
    // On its way, the button that sent it says so; only a slow agent earns
    // a line here too.
    match questions.status.get(at.owner) {
        Some(status) if status == SUBMITTING => {
            panel = panel.child(sending::slow(status, at.font(t.ty.caption, t), at.waits, t));
        }
        Some(status) => {
            panel = panel.child(say(status, at.font(t.ty.caption, t), t).role("status"));
        }
        None => {}
    }
    if let Some(error) = questions.error.get(at.owner) {
        panel = panel.child(error_line(error.clone(), at.font(t.ty.caption, t), t));
    }
    panel
}

fn say(words: &str, font: TextStyle, t: &Tokens) -> El {
    text(words.to_owned())
        .font(font)
        .color(t.roles.text.text.paint())
        .wrap()
}

fn note(words: &str, t: &Tokens) -> El {
    super::note(super::Note::Caption, words, t)
}

/// A permission request's raw fields, for knowing what is being allowed.
fn details(question: &NativeQuestion) -> Option<String> {
    let fields = question.fields.as_object()?;
    (question.kind == "permission" && !fields.is_empty())
        .then(|| serde_json::to_string_pretty(&question.fields).unwrap_or_default())
}

fn controls(mut panel: El, draft: &Draft, at: &At<'_>, t: &Tokens) -> El {
    let question = &draft.question;
    match question.kind.as_str() {
        "confirm" => panel.child(
            at.actions(t)
                .child(action(
                    at,
                    Widget::Action("yes"),
                    "Confirm",
                    Some(json!({"confirmed": true})),
                    ButtonVariant::Submit,
                    t,
                ))
                .child(action(
                    at,
                    Widget::Action("no"),
                    "Decline",
                    Some(json!({"confirmed": false})),
                    ButtonVariant::Outline,
                    t,
                )),
        ),
        // Each option answers at once: a column of buttons.
        "select" | "permission" => panel.child(col().w_full().gap(t.space.icon_gap).children(
            question.options.iter().map(|option| {
                action(
                    at,
                    Widget::Option(&option.id),
                    &labelled(option),
                    Some(json!({"option_id": option.id})),
                    ButtonVariant::Outline,
                    t,
                )
            }),
        )),
        "input" | "editor" => {
            let multiline = question.kind == "editor";
            panel.children(field(at, draft, "text", &question.title, multiline, t))
        }
        "ask" => {
            for item in &question.questions {
                let multi = if item.multi { " (choose multiple)" } else { "" };
                let heading = format!("{} {}{multi}", item.header, item.question);
                panel = panel
                    .child(say(heading.trim(), at.font(t.ty.caption, t), t))
                    .child(choices(at, draft, &item.id, &item.options, item.multi, t));
                let label = format!("Custom response to {}", item.question);
                panel = panel.children(field(at, draft, &item.id, &label, false, t));
            }
            panel
        }
        "form" => form(panel, draft, at, t),
        _ => panel.child(note(UNSUPPORTED, t)),
    }
}

fn form(mut panel: El, draft: &Draft, at: &At<'_>, t: &Tokens) -> El {
    let question = &draft.question;
    let Some(properties) = question.fields.get("properties").and_then(Value::as_object) else {
        return panel.child(note(UNSUPPORTED, t));
    };
    // The panel already leaves s2 before its actions; this margin makes that
    // action separation s4, without changing the question's heading or message.
    let mut fields = col().w_full().gap(t.space.s3).mb(t.space.s2);
    for (id, schema) in crate::desk::questions::response::by_name(properties) {
        if at.phone {
            let group = col().key(at.owner.form_key(id)).w_full().gap(t.space.s1);
            fields = fields.child(form_field(group, draft, id, schema, at, t));
        } else {
            // Keep the desktop's original flat children and spacing.
            panel = form_field(panel, draft, id, schema, at, t);
        }
    }
    if at.phone && !properties.is_empty() {
        panel.child(fields)
    } else {
        panel
    }
}

/// One field's heading, help and control, grouped only by the phone caller.
fn form_field(
    mut group: El,
    draft: &Draft,
    id: &str,
    schema: &Value,
    at: &At<'_>,
    t: &Tokens,
) -> El {
    let title = schema.get("title").and_then(Value::as_str).unwrap_or(id);
    let star = if response::required(&draft.question.fields, id) {
        " *"
    } else {
        ""
    };
    group = group.child(say(&format!("{title}{star}"), at.font(t.ty.caption, t), t));
    if let Some(about) = schema.get("description").and_then(Value::as_str) {
        group = group.child(
            text(about.to_owned())
                .font(at.font(t.ty.caption, t))
                .color(t.roles.text.dim.paint())
                .wrap(),
        );
    }
    match draft.options.get(id) {
        Some(offered) => {
            let multi = schema.get("type").and_then(Value::as_str) == Some("array");
            group.child(choices(at, draft, id, offered, multi, t))
        }
        None => group.children(field(at, draft, id, title, false, t)),
    }
}

fn labelled(option: &NativeOption) -> String {
    option.description.as_ref().map_or_else(
        || option.label.clone(),
        |detail| format!("{} — {detail}", option.label),
    )
}

/// A button that answers (`response`) or submits the draft (`None`). While
/// the question is held, disabled (the kit's look), never hidden.
fn action(
    at: &At<'_>,
    widget: Widget<'_>,
    label: &str,
    answer: Option<Value>,
    variant: ButtonVariant,
    t: &Tokens,
) -> El {
    let owner = at.owner.clone();
    let key = at.owner.widget(widget);
    let from = key.clone();
    let press = move |d: &mut Desk| d.answer_from(&owner, answer.clone(), Some(from.clone()));
    let sent_here = at.sending == Some(key.as_str());
    if at.phone {
        let on = matches!(variant, ButtonVariant::Submit);
        let label = if sent_here { sending::SENDING } else { label };
        return touch_row(at, key, label, on, press, t).role("button");
    }
    if sent_here {
        return sending::button(key, label, variant, at.waits, t);
    }
    let button = Button::new(key, label, variant, Size::LARGE)
        .disabled(at.held)
        .build(t);
    if at.held {
        button
    } else {
        button.on_press(press)
    }
}

/// A phone's control: a full-width touch target in the control outline,
/// its words wrapping, washed when `on` (the primary action, a chosen
/// option). Disabled while the question is held, never hidden.
fn touch_row(
    at: &At<'_>,
    key: String,
    label: &str,
    on: bool,
    press: impl Fn(&mut Desk) + 'static,
    t: &Tokens,
) -> El {
    let s = &t.space;
    let r = &t.roles;
    let (ink, edge) = if at.held {
        (r.text.faint, r.border.muted)
    } else {
        (r.text.text, r.border.control)
    };
    let base = row()
        .key(key)
        .label(label.to_owned())
        .w_full()
        .min_h(s.touch_min)
        .px(s.s3)
        .py(s.s1)
        .radius(t.radius.sm)
        .items_center()
        .border(s.hairline, edge.paint())
        .child(
            text(label.to_owned())
                .w_full()
                .min_w(0.0)
                .font(t.ty.body)
                .color(ink.paint())
                .wrap()
                .a11y_hidden(),
        );
    let base = if on { crate::ui::lifted(base, t) } else { base };
    if at.held {
        return base.disabled(true);
    }
    base.pressable(t).focusable(true).on_press(press)
}

/// The options offered for one item or field: radios for one choice,
/// checkboxes for several. None starts chosen, not even the provider's
/// recommendation.
fn choices(
    at: &At<'_>,
    draft: &Draft,
    item: &str,
    offered: &[NativeOption],
    multi: bool,
    t: &Tokens,
) -> El {
    let chosen = draft.choices.get(item).map_or(&[][..], Vec::as_slice);
    let pick = |option: &NativeOption| {
        let (owner, item, id) = (at.owner.clone(), item.to_owned(), option.id.clone());
        move |d: &mut Desk| d.inbox.questions.choose(&owner, &item, &id, multi)
    };
    let key = |option: &NativeOption| at.owner.widget(Widget::Choice(item, &option.id));
    if at.phone {
        let (role, group) = if multi {
            ("checkbox", "group")
        } else {
            ("radio", "radiogroup")
        };
        return col()
            .w_full()
            .gap(t.space.icon_gap)
            .role(group)
            .children(offered.iter().map(|option| {
                let on = chosen.contains(&option.id);
                touch_row(at, key(option), &labelled(option), on, pick(option), t)
                    .role(role)
                    .checked(on)
            }));
    }
    if multi {
        let mut list = col().w_full().gap(t.space.s2).role("group");
        for option in offered {
            let on = chosen.contains(&option.id);
            let mut check = Checkbox::new(on).label(option.label.clone());
            if let Some(detail) = &option.description {
                check = check.description(detail.clone());
            }
            list = list.child(
                check
                    .disabled(at.held)
                    .on_toggle(pick(option))
                    .build(t.controls(at.held))
                    .key(key(option)),
            );
        }
        return list;
    }
    let mut group = RadioGroup::new().disabled(at.held);
    for option in offered {
        let on = chosen.contains(&option.id);
        let mut radio = RadioItem::new(option.label.clone(), on).on_select(pick(option));
        if let Some(detail) = &option.description {
            radio = radio.description(detail.clone());
        }
        group = group.item(radio);
    }
    group
        .build(&t.kit)
        .key(at.owner.widget(Widget::Choices(item)))
}

/// A text field, when the draft has one by `id`. Return submits, except in
/// an editor, where it breaks the line.
fn field(
    at: &At<'_>,
    draft: &Draft,
    id: &str,
    label: &str,
    multiline: bool,
    t: &Tokens,
) -> Option<El> {
    let r = &t.roles;
    let edit: &TextEdit = draft.texts.get(id)?;
    let ink = if at.held { r.text.faint } else { r.text.text };
    let font = t.ty.body;
    let mut input = text_input(edit, font)
        .key(at.owner.field_key(id))
        .focus_return(at.retire_to.clone())
        .grow(1.0)
        .color(ink.paint())
        .label(label.to_owned())
        .disabled(at.held);
    let frame = Field {
        fill: None,
        touch: at.phone,
        enabled: !at.held,
    };
    input = frame.fit(input, font, t);
    if !multiline {
        input = input.single_line();
    }
    if !at.held {
        let (owner, id) = (at.owner.clone(), id.to_owned());
        let edits = (owner.clone(), id.clone());
        input = input.on_edit(move |d: &mut Desk| d.inbox.questions.text_mut(&edits.0, &edits.1));
        input = input.on_submit(move |d: &mut Desk, _| {
            if multiline {
                d.inbox.questions.text_mut(&owner, &id).insert("\n");
            } else {
                d.answer_question(&owner, None);
            }
        });
    }
    Some(frame.shell(t).child(input))
}

#[cfg(test)]
mod phone_tests;
