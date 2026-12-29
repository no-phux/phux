//! What waits for the person on a computer over protocol 2, with the answers
//! in place. It stands in the sheet that the Inbox of 1.x stands in.
//!
//! A question is answered as data, to whoever asked. Nothing here types into
//! a program.

use phux_client_core::blocks::{Ask, AskForm, AskOption};
use rune::{El, col, el, row, text, text_input};
use rune_kit::ButtonVariant;

use super::icons;
use crate::activity::Mark;
use crate::desk::Desk;
use crate::desk::phone::dismiss::Away;
use crate::server::inbox::{
    AskKey, Draft, NO, Spot, Waiting, YES, can_answer, form, is_one_tap, is_sent, waiting,
};
use crate::ui::controls::Field;
use crate::ui::state_marks::face;
use crate::ui::tokens::{Paint, Tokens, Voice};
use crate::ui::{Button, Size};

/// The sheet's own title row, and everything that waits under it.
pub(in crate::ui) fn drawer(desk: &Desk, t: &Tokens) -> Option<El> {
    let server = desk.server()?;
    let s = &t.space;
    let items = waiting(&server.computer);
    let close = crate::ui::phone::close_button(desk, "inbox-close", "Close Inbox", t)
        .role("button")
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| {
            d.close_inbox();
            tx.blur();
        });
    let title = crate::ui::phone::sheet::title("Inbox", t);
    let title = crate::ui::phone::sheet::below_grabber(title, t);
    let header = crate::ui::phone::navigation::page_header(None, title, close, t);
    let body = col().key("inbox-scroll").w_full().grow(1.0).min_h(0.0);
    let approvals = server.approvals.list();
    let body = if items.is_empty() && approvals.is_empty() {
        body.center()
            .pb(s.s12)
            .child(nothing(server.needs_you(), t))
    } else {
        let list = col()
            .key("inbox-list")
            .role("list")
            .w_full()
            .px(crate::ui::tokens::phone::page_margin())
            .py(s.s2)
            .gap(s.s3)
            .children(approvals.iter().map(|one| {
                let card = crate::ui::inbox::approval_card(desk, one, t);
                raised(format!("inbox-two-approval-{}", one.id), t).child(card)
            }))
            .children(items.iter().map(|item| self::item(desk, item, t)));
        let body = body.scroll(rune::ScrollSpec {
            stick_bottom: false,
        });
        let body = kept_in_view(server.answers.written(), body, t);
        crate::ui::phone::swipe_list(desk, body.child(list), Away::Inbox)
    };
    Some(
        col()
            .key("inbox")
            .w_full()
            .h_full()
            .child(header)
            .child(body),
    )
}

/// The list, with the field that is written in above the keyboard, and its
/// Send under it.
fn kept_in_view(field: Option<String>, body: El, t: &Tokens) -> El {
    let Some(field) = field else {
        return body;
    };
    body.scroll_margin(t.space.s3 + t.space.touch_min + t.space.s3)
        .on_layout_tx(move |_: &mut Desk, _, tx| {
            tx.scroll_into_view_in("inbox-scroll", field.clone());
        })
}

/// Nothing waits, or what waits was not read yet.
fn nothing(needs_you: u64, t: &Tokens) -> El {
    let (title, detail) = if needs_you > 0 {
        ("Getting what waits for you…", None)
    } else {
        let detail = "Questions and approvals come here.";
        ("Nothing needs you", Some(detail.to_owned()))
    };
    crate::ui::empty_state(Some(&icons::INBOX), title, detail, t).key("inbox-empty")
}

fn say(words: &str, font: rune::TextStyle, ink: phux_design::Rgba8) -> El {
    text(words.to_owned())
        .w_full()
        .font(font)
        .color(ink.paint())
        .wrap()
}

/// The card of one thing that waits.
fn raised(key: String, t: &Tokens) -> El {
    col()
        .key(key)
        .role("listitem")
        .w_full()
        .padding(t.space.s4)
        .radius(t.radius.lg)
        .continuous_corners()
        .fill(t.roles.layer.raised.paint())
}

/// Who asks, what, and how to answer.
fn item(desk: &Desk, item: &Waiting, t: &Tokens) -> El {
    let s = &t.space;
    let ink = &t.roles.text;
    let ty = t.phone;
    let key = format!("inbox-two-{}-{}", item.block, ask_id(item));
    let card = raised(key, t).gap(s.s3).child(who(item, t));
    let Some((ask, key)) = item.ask.as_ref().zip(item.key()) else {
        return card.child(say("It waits for you.", ty.body, ink.text));
    };
    let draft = desk.server().and_then(|server| server.answers.draft(&key));
    let card = card
        .child(say(&ask.title, ty.body.semibold(), ink.text))
        .children(ask.body.as_ref().map(|body| say(body, ty.body, ink.text)))
        .children(ask.open_in.as_ref().map(|at| say(at, ty.caption, ink.dim)));
    if !can_answer(ask) {
        let words = "This can't be answered from here. Open it and answer there.";
        return card.child(say(words, ty.caption, ink.dim));
    }
    card.children(controls(item, ask, &key, draft, t))
}

fn ask_id(item: &Waiting) -> &str {
    item.ask.as_ref().map_or("", |ask| &ask.id)
}

/// Who asks, and where; a tap goes there.
fn who(item: &Waiting, t: &Tokens) -> El {
    let (session, block) = (item.session, item.block);
    let mark = face(Mark::Blocked, t);
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(item.who.clone())
                .font(t.phone.label.semibold())
                .color(t.roles.text.text.paint())
                .wrap(),
        )
        .child(
            text(item.place.clone())
                .font(t.phone.caption)
                .color(t.roles.text.dim.paint())
                .wrap(),
        );
    let row = row()
        .key(format!("inbox-two-open-{block}-{}", ask_id(item)))
        .w_full()
        .min_h(t.space.touch_min)
        .gap(t.space.s2)
        .items_center()
        .radius(t.radius.sm)
        .label(format!("Open {} in {}", item.who, item.place))
        .on_press(move |d: &mut Desk| {
            d.close_inbox();
            d.close_phone_navigation();
            d.open_block_of_server(session, block);
        })
        .child(rune::icon(mark.icon, t.icon.size.md).color(mark.ink))
        .child(words)
        .child(crate::ui::rows::disclosure(true, t.icon.size.sm, t));
    crate::ui::phone::touchable(row, t)
}

/// The question a control belongs to.
struct At<'a> {
    item: &'a Waiting,
    ask: &'a Ask,
    key: &'a AskKey,
    draft: Option<&'a Draft>,
}

fn controls(item: &Waiting, ask: &Ask, key: &AskKey, draft: Option<&Draft>, t: &Tokens) -> Vec<El> {
    let at = At {
        item,
        ask,
        key,
        draft,
    };
    let Some(form) = ask.form.known() else {
        return Vec::new();
    };
    let mut out = match form {
        AskForm::Several { items } => items
            .iter()
            .flat_map(|one| {
                let title = say(&one.title, t.phone.label.semibold(), t.roles.text.text);
                let part = one.form.known();
                let part =
                    part.map(|form| part_controls(&at, &Spot::item(&one.id), form, false, t));
                std::iter::once(title).chain(part.unwrap_or_default())
            })
            .collect(),
        form => part_controls(&at, &Spot::default(), form, is_one_tap(form), t),
    };
    if is_sent(form) {
        out.push(send(&at, t));
    }
    out
}

/// The controls of one question. With `at_once` a tap on a choice is the
/// answer.
fn part_controls(at: &At<'_>, spot: &Spot, form: &AskForm, at_once: bool, t: &Tokens) -> Vec<El> {
    let yes_no = [(YES, "Yes"), (NO, "No")].map(|(id, label)| AskOption {
        id: id.to_owned(),
        label: label.to_owned(),
        note: None,
    });
    let (options, many, field) = match form {
        AskForm::Confirm | AskForm::OpenLink => (&yes_no[..], false, None),
        AskForm::Choice {
            options,
            many,
            custom,
        } => (&options[..], *many, custom.then_some(false)),
        AskForm::Text { multiline } => (&[][..], false, Some(*multiline)),
        AskForm::Fields { schema } => return fields(at, spot, schema, t),
        AskForm::Several { .. } => return Vec::new(),
    };
    options
        .iter()
        .map(|one| option(at, spot, one, many, at_once, t))
        .chain(field.map(|multiline| write(at, spot, "Your answer", multiline, t)))
        .collect()
}

/// The fields of a form, each under what it is called.
fn fields(at: &At<'_>, spot: &Spot, schema: &str, t: &Tokens) -> Vec<El> {
    let entries = form::entries(schema).unwrap_or_default().into_iter();
    entries.map(|entry| field(at, spot, &entry, t)).collect()
}

fn field(at: &At<'_>, spot: &Spot, entry: &form::Entry, t: &Tokens) -> El {
    let ink = &t.roles.text;
    let caption = t.phone.caption;
    let spot = spot.field(&entry.id);
    let star = if entry.needed { " *" } else { "" };
    let title = format!("{}{star}", entry.title);
    let part = at.draft.and_then(|draft| draft.part(&spot));
    let wrong = entry.wrong(part);
    let group = col()
        .key(format!("{}-{spot}-field", element(at.key)))
        .w_full()
        .gap(t.space.s2)
        .child(say(&title, t.phone.label.semibold(), ink.text))
        .children((entry.about.as_ref()).map(|about| say(about, caption, ink.dim)));
    let Some(options) = &entry.options else {
        let input = write(at, &spot, &entry.title, false, t);
        return group.child(input).children(wrong.map(|words| {
            let key = format!("{}-{spot}-wrong", element(at.key));
            say(words, caption, ink.dim).key(key)
        }));
    };
    let options = options.iter();
    group.children(options.map(|one| option(at, &spot, one, entry.many, false, t)))
}

/// One choice: a whole line to tap, its words never cut.
fn option(
    at: &At<'_>,
    spot: &Spot,
    option: &AskOption,
    many: bool,
    at_once: bool,
    t: &Tokens,
) -> El {
    let s = &t.space;
    let part_of = at.draft.and_then(|draft| draft.part(spot));
    let on = part_of.is_some_and(|part| part.chosen.contains(&option.id));
    let sending = at.draft.is_some_and(Draft::is_sending);
    let ink = if sending {
        t.roles.text.faint
    } else {
        t.roles.text.text
    };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(say(&option.label, t.phone.body, ink))
        .children((option.note.as_ref()).map(|note| say(note, t.phone.caption, t.roles.text.dim)));
    let face = row()
        .key(format!("{}-{spot}-{}", element(at.key), option.id))
        .role(match (at_once, many) {
            (true, _) => "button",
            (false, true) => "checkbox",
            (false, false) => "radio",
        })
        .label(option.label.clone())
        .w_full()
        .min_h(s.touch_min)
        .px(s.s3)
        .py(s.s2)
        .radius(t.radius.sm)
        .items_center()
        .border(s.hairline, t.roles.border.control.paint())
        .child(words);
    let face = if at_once { face } else { face.checked(on) };
    let face = if on { crate::ui::lifted(face, t) } else { face };
    if sending {
        return face.disabled(true);
    }
    let (key, ask, block) = (at.key.clone(), at.ask.clone(), at.item.block);
    let (spot, id) = (spot.clone(), option.id.clone());
    crate::ui::phone::touchable(face, t)
        .focusable(true)
        .on_press(move |d: &mut Desk| {
            let Some(on) = d.phone.server_mut() else {
                return;
            };
            let server = &mut on.server;
            server
                .answers
                .choose(&key, ask.revision, &spot, (&id, many));
            if at_once {
                server.answer(block, &ask);
            }
        })
}

fn element(key: &AskKey) -> String {
    format!("inbox-two-{}-{}", key.block, key.ask)
}

/// A place to write an answer.
fn write(at: &At<'_>, spot: &Spot, label: &str, multiline: bool, t: &Tokens) -> El {
    let nothing = rune::TextEdit::new("");
    let part_of = at.draft.and_then(|draft| draft.part(spot));
    let edit = part_of.map_or(&nothing, |part| &part.text);
    let frame = Field {
        fill: None,
        touch: true,
        enabled: true,
    };
    let font = t.phone.lead;
    let (key, of) = (at.key.clone(), spot.clone());
    let input = text_input(edit, font)
        .key(at.key.field(spot))
        .grow(1.0)
        .label(label.to_owned())
        .color(t.roles.text.text.paint())
        .placeholder("Your answer", t.roles.text.dim.paint())
        .on_edit(move |d: &mut Desk| d.text_for_server(&key, &of));
    let input = frame.fit(input, font, t);
    let input = if multiline {
        input
    } else {
        input.single_line()
    };
    frame.shell(t).child(input)
}

fn send(at: &At<'_>, t: &Tokens) -> El {
    let sending = at.draft.is_some_and(Draft::is_sending);
    let label = if sending { "Sending…" } else { "Send" };
    let key = format!("{}-send", element(at.key));
    let (ask, block) = (at.ask.clone(), at.item.block);
    let is_whole = at.draft.is_some_and(|draft| draft.answers(at.ask));
    let send = Button::new(key, label, ButtonVariant::Submit, Size::LARGE.touch(true))
        .disabled(sending || !is_whole)
        .build(t)
        .on_press(move |d: &mut Desk| {
            if let Some(on) = d.phone.server_mut() {
                on.server.answer(block, &ask);
            }
        });
    el().w_full().items_end().child(send)
}

impl Desk {
    /// The text of an answer. It is only asked for while its field is drawn,
    /// which is while there is such a computer.
    #[expect(clippy::expect_used, reason = "the field is drawn only for a computer")]
    fn text_for_server(&mut self, key: &AskKey, spot: &Spot) -> &mut rune::TextEdit {
        let on = self.phone.server_mut().expect("a computer over protocol 2");
        on.server.answers.text_mut(key, spot)
    }
}
