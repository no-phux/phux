//! Restarting a stopped pane: what runs in plain lines, the complete
//! proposal under Details, never an abbreviated toast.
use super::{
    Sheet, Size, button,
    tokens::{Paint, SheetWidth, Tokens},
};
use crate::desk::Desk;
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

pub(super) fn view(desk: &Desk, t: &Tokens) -> Option<El> {
    let review = &desk.raw_relaunch;
    if !review.open() {
        return None;
    }
    let ready = review.can_approve();
    let document = review.document.as_deref().unwrap_or_default();
    let ink = t.roles.text.text.paint();
    let lead = if review.document.is_some() {
        "phux will run this again on this computer. Only approve it if you recognize it."
    } else {
        "Reading the saved command. Nothing runs until you approve it."
    };
    let open = review.details_shown;
    let toggle = review.document.is_some().then(|| {
        button(
            "raw-relaunch-details",
            if open { "Hide details" } else { "Details" },
            ButtonVariant::GhostMuted,
            Size::SMALL,
            t,
        )
        .grow(0.0)
        .expanded(open)
        .on_press(|d: &mut Desk| d.raw_relaunch.details_shown = !d.raw_relaunch.details_shown)
    });
    // The complete proposal, as the server will check it, for support.
    let details = (open && !document.is_empty()).then(|| {
        text(document.to_owned())
            .font(t.ty.mono_caption)
            .color(t.roles.text.dim.paint())
            .wrap()
            .selectable(true)
    });
    let body = col()
        .w_full()
        .gap(t.space.s2)
        .child(text(lead).font(t.ty.label).color(ink).wrap())
        .children(review.summary.iter().map(|line| {
            text(line.clone())
                .font(t.ty.mono)
                .color(ink)
                .wrap()
                .selectable(true)
        }))
        .children(toggle)
        .children(details);
    let cancel = button(
        "raw-relaunch-cancel",
        "Cancel",
        ButtonVariant::Outline,
        Size::LARGE,
        t,
    )
    .on_press(Desk::cancel_raw_relaunch);
    let approve = ready.then(|| {
        let reviewed_document = document.to_owned();
        button(
            "raw-relaunch-approve",
            "Run it again",
            ButtonVariant::Danger,
            Size::LARGE,
            t,
        )
        .on_press(move |desk: &mut Desk| desk.approve_raw_relaunch(&reviewed_document))
    });
    let actions = row()
        .gap(t.space.s2)
        .items_center()
        .child(cancel)
        .children(approve);
    let sheet = Sheet::new(
        "raw-relaunch-review",
        "Restart a stopped pane",
        SheetWidth::Wide,
        Desk::cancel_raw_relaunch,
    )
    .foot(actions);
    Some(sheet.build(desk, body, t))
}
