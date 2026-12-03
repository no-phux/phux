//! Complete raw intent is a scrollable review, never an abbreviated toast.
use super::{
    Sheet, Size, button,
    tokens::{Paint, SheetWidth, Tokens},
};
use crate::desk::Desk;
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

pub(super) fn view(desk: &Desk, t: &Tokens) -> Option<El> {
    if !desk.raw_relaunch.open() {
        return None;
    }
    let ready = desk.raw_relaunch.can_approve();
    let detail = desk
        .raw_relaunch
        .document
        .as_deref()
        .unwrap_or("Reading the executing host's exact proposal. Nothing has been approved.");
    let body = col().w_full().gap(t.space.s2)
        .child(text("Untrusted archived executable content. Approval applies only to the exact host, target, revision and operation below; it grants no provider permissions.")
            .font(t.ty.label).color(t.roles.text.text.paint()).wrap())
        .child(text(detail).font(t.ty.mono).color(t.roles.text.text.paint()).wrap().selectable(true));
    let cancel = button(
        "raw-relaunch-cancel",
        "Cancel",
        ButtonVariant::Outline,
        Size::LARGE,
        t,
    )
    .on_press(Desk::cancel_raw_relaunch);
    let approve = ready.then(|| {
        let reviewed_document = detail.to_owned();
        button(
            "raw-relaunch-approve",
            "Approve this exact raw execution",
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
        "Review archived raw execution",
        SheetWidth::Wide,
        Desk::cancel_raw_relaunch,
    )
    .foot(actions);
    Some(sheet.build(desk, body, t))
}
