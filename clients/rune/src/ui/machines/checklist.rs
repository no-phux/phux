//! What works here, under a machine's row: each item's verdict and title,
//! the reason, and the fix to copy or run there.

use crate::ui::tokens::Voice;
use phux_design::State;
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

use super::{GEOMETRY, chip};
use crate::desk::Desk;
use crate::desk::machines::checklist::{Item, Verdict};
use crate::ui::badge::mark;
use crate::ui::{Size, button};

use crate::ui::tokens::{Paint, Tokens};

/// The verdict as a status mark, colour, mark and word together:
/// works is done, off failed, waiting working, unknown the dotted ring.
const fn state(verdict: Verdict) -> (State, &'static str) {
    match verdict {
        Verdict::Ok => (State::Done, "works"),
        Verdict::Off => (State::Failed, "off"),
        Verdict::Waiting => (State::Working, "waiting"),
        Verdict::Unknown => (State::Unknown, "unknown"),
    }
}

fn item(item: &Item, here: &str, copied: bool, phone: bool, t: &Tokens) -> El {
    let s = &t.space;
    let r = &t.roles;
    let (state, word) = state(item.verdict);
    let mut card = col()
        .key(format!("check-{}", item.id))
        .w_full()
        .gap(s.s1)
        .px(s.s3)
        .py(s.s2)
        .radius(t.radius.md)
        .fill(r.layer.ground.paint())
        .border(s.hairline, r.border.base.paint())
        .child(
            row()
                .w_full()
                .gap(s.icon_gap)
                .items_center()
                .child(mark(t, state, t.icon.size.md).label(word))
                .child(
                    text(item.title.clone())
                        .font(t.ty.label.semibold())
                        .color(r.text.text.paint())
                        .grow(1.0)
                        .min_w(0.0)
                        .shrink()
                        .wrap_anywhere(),
                ),
        )
        .child(
            text(item.reason.clone())
                .font(t.ty.caption)
                .color(r.text.dim.paint())
                .wrap(),
        );
    if let Some(fix) = &item.fix {
        card = card
            .child(
                col()
                    .w_full()
                    .mt(s.s0_5)
                    .px(s.s2)
                    .py(s.s1)
                    .radius(t.radius.xs)
                    .fill(r.layer.sidebar.paint())
                    .child(
                        text(fix.clone())
                            .font(t.ty.caption.machine())
                            .color(r.text.text.paint())
                            .w_full()
                            .min_w(0.0)
                            .wrap_anywhere()
                            .selectable(true),
                    ),
            )
            .child(fix_actions(&item.id, copied, phone, t))
            .child(
                text(format!("Runs on {here}."))
                    .font(t.ty.caption)
                    .color(r.text.dim.paint())
                    .wrap_anywhere(),
            );
    }
    card
}

/// Keep the compact desktop actions; phone labels can wrap without trading
/// away their whole touch target or moving the neighbour off screen.
fn fix_action(label: &'static str, key: String, phone: bool, t: &Tokens) -> El {
    if !phone {
        return button(key, label, ButtonVariant::Ghost, Size::SMALL, t);
    }
    rune_kit::Button::new(label)
        .variant(ButtonVariant::Ghost)
        .control_size(rune_kit::ControlSize::Small)
        .label_with(move |font, ink| {
            text(label)
                .font(font)
                .color(ink)
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .wrap()
        })
        .build(&t.kit)
        .key(key)
        .h_fit()
        .py(t.space.s1)
        .min_h(t.space.touch_min)
        .min_w(t.space.touch_min)
        .shrink()
        .continuous_corners()
        .focusable(true)
}

fn fix_actions(id: &str, copied: bool, phone: bool, t: &Tokens) -> El {
    let (copy, run) = (id.to_owned(), id.to_owned());
    let copy = fix_action(
        if copied { "Copied" } else { "Copy" },
        format!("check-copy-{id}"),
        phone,
        t,
    )
    .on_press(move |d: &mut Desk, tx: &mut rune::Tx| d.copy_fix(&copy, tx));
    let run = fix_action("Run in a new pane", format!("check-run-{id}"), phone, t)
        .on_press(move |d: &mut Desk| d.run_fix(&run));
    let actions = row().gap(t.space.s1).child(copy).child(run);
    if phone {
        actions.w_full().flex_wrap()
    } else {
        actions
    }
}

/// At accessibility sizes, give the feedback heading and its Refresh action
/// separate lines, rather than pushing either beyond the sheet.
fn header(machine: Option<String>, phone: bool, t: &Tokens) -> El {
    let title = text("What works here")
        .font(t.ty.label.semibold())
        .color(t.roles.text.text.paint())
        .min_w(0.0)
        .wrap_anywhere();
    let refresh = chip(
        "Refresh",
        "check-refresh".to_owned(),
        phone,
        t,
        move |d: &mut Desk| d.ask_checklist(machine.clone()),
    );
    if phone && t.large_text() {
        return col()
            .w_full()
            .gap(t.space.s1)
            .child(title.w_full())
            .child(refresh.self_start());
    }
    row()
        .w_full()
        .items_center()
        .child(title.grow(1.0).shrink())
        .child(refresh)
}

/// `machine`'s checklist, when it is the one out.
pub(super) fn checklist(machine: Option<&str>, desk: &Desk, t: &Tokens) -> Option<El> {
    let shown = desk.machines.checklist.as_ref()?;
    if shown.machine.as_deref() != machine {
        return None;
    }
    let s = &t.space;
    let here = machine.unwrap_or(crate::machines::LOCAL);
    let body = col()
        .key("checklist")
        .w_full()
        .pl(GEOMETRY.nested)
        .pb(s.s2)
        .gap(s.s1)
        .child(header(shown.machine.clone(), desk.phone.is_some(), t));
    let note = |words: String| {
        text(words)
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .wrap()
    };
    Some(match &shown.answer {
        None => body.child(note(format!("Asking {here}…"))),
        Some(Err(why)) => body.child(note(why.clone()).key("check-failure")),
        Some(Ok(items)) if items.is_empty() => {
            body.child(note(format!("Everything works on {here}.")))
        }
        Some(Ok(items)) => items.iter().fold(body, |body, it| {
            let copied = shown.copied.as_deref() == Some(it.id.as_str());
            body.child(item(it, here, copied, desk.phone.is_some(), t))
        }),
    })
}
