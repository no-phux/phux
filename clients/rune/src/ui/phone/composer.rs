//! Staged input, on its own surface below the last terminal row.
use rune::{El, el, row, text_input};

use super::{Look, glyph, icons, surface, touchable};
use crate::desk::Desk;
use crate::desk::phone::composer::{Draft, FIELD, Owner};
use crate::ui::tokens::Paint;

pub(super) fn view(desk: &Desk, p: &Look) -> Option<El> {
    let owner = desk.active_composer()?.clone();
    let draft = desk.composer_draft(&owner)?;
    let target = super::bars::pane_title(desk);
    let hint = match target.trim() {
        "" => "Message terminal…".to_owned(),
        name => format!("Message {name}…"),
    };
    let card = editor(desk, owner, draft, hint, p);
    Some(el().w_full().px(p.space.s2).py(p.space.s1).child(card))
}

pub(super) fn toggle(desk: &Desk, active: bool, p: &Look) -> El {
    let r = &p.roles;
    let key = "phone-compose";
    let label = if active {
        "Hide composer"
    } else {
        "Show composer"
    };
    let button = el()
        .key(key)
        .size(p.round(), p.round())
        .center()
        .radius(p.radius.full)
        .label(label)
        .expanded(active)
        .preserve_focus_on_press(true)
        .fill(if active {
            crate::ui::rows::toggled(p)
        } else {
            rune::Color::TRANSPARENT
        })
        .on_press_tx(Desk::toggle_composer)
        .child(glyph(&icons::PENCIL, p.icon.size.md, r.text.text.paint()));
    super::hosted(
        desk,
        touchable(button, p),
        crate::mobile::Control::painted(key, label, true),
    )
}

#[expect(
    clippy::unwrap_used,
    reason = "the phone and its draft exist while this editor is on screen"
)]
fn editor(desk: &Desk, owner: Owner, draft: &Draft, hint: String, p: &Look) -> El {
    let r = &p.roles;
    let s = &p.space;
    let line = p.phone.body.line_px();
    // Center one line on the Send target. As the draft wraps, this same
    // inset keeps the last line aligned with the action at the bottom.
    let inset = ((p.round() - line) / 2.0).max(s.s1);
    let enter_owner = owner.clone();
    let field = text_input(&draft.edit, p.phone.body)
        .key(FIELD)
        .label("Terminal message")
        .w_full()
        .min_h(p.round())
        .py(inset)
        .color(r.text.text.paint())
        .placeholder(hint, r.text.dim.paint())
        .caret(r.accent.accent.paint(), crate::ui::rows::text_selection(p))
        .wrap_anywhere()
        .on_edit(move |d: &mut Desk| {
            &mut d
                .phone
                .as_mut()
                .unwrap()
                .composer
                .draft_mut(&owner)
                .unwrap()
                .edit
        })
        .on_submit(move |d: &mut Desk, _| {
            if let Some(draft) = d
                .phone
                .as_mut()
                .and_then(|p| p.composer.draft_mut(&enter_owner))
            {
                draft.edit.insert("\n");
            }
        });
    // Include the inset in the scroll cap so five full lines still fit.
    let max_lines = 5;
    let scrolling_field =
        rune::auto_grow(field, 1, max_lines).max_h(max_lines as f32 * line + 2.0 * inset);
    // Send shares the accessory bar's trailing touch column.
    let card = row()
        .key("phone-composer")
        .w_full()
        .pl(s.s3)
        .py(s.s0_5)
        .gap(s.s1)
        .items_end()
        .radius(p.radius.lg)
        .transition(rune::Transition::none())
        .preserve_focus_on_press(true)
        .child(el().grow(1.0).min_w(0.0).child(scrolling_field))
        .child(send(desk, draft, p));
    surface(card, p)
}

fn send(desk: &Desk, draft: &Draft, p: &Look) -> El {
    let busy = draft.sending.is_some();
    let enabled = draft.can_send();
    let r = &p.roles;
    let (fill, ink) = match (busy, enabled) {
        (true, _) => (rune::Color::TRANSPARENT, r.text.text.paint()),
        (false, true) => (r.accent.accent.paint(), r.accent.on_accent.paint()),
        (false, false) => (rune::Color::TRANSPARENT, r.text.dim.paint()),
    };
    let key = "phone-compose-send";
    let label = if busy {
        "Sending draft"
    } else {
        "Send terminal message"
    };
    let content = if busy {
        rune_kit::Loader::new()
            .size(p.icon.size.lg)
            .color(ink)
            .build(&p.kit)
            .key("phone-compose-progress")
            .a11y_hidden()
    } else {
        glyph(&icons::ARROW_UP, p.icon.size.lg, ink)
    };
    let button = el()
        .key(key)
        .size(p.round(), p.round())
        .radius(p.radius.full)
        .center()
        .label(label)
        .disabled(!enabled)
        .on_press_tx(Desk::send_composer)
        .child(
            el().size(p.icon.button.lg, p.icon.button.lg)
                .radius(p.radius.full)
                .fill(fill)
                .center()
                .child(content),
        );
    let button = if enabled {
        touchable(button, p)
    } else {
        button
    };
    super::hosted(
        desk,
        button,
        crate::mobile::Control::painted(key, label, enabled),
    )
}
