//! Marks laid over a pane's card: its host in a mixed-host split, its
//! number while `display-panes` shows them, `sync` while typing is shared,
//! and a lock while secure keyboard entry guards a password prompt.

use phux_protocol::ids::ResourceId;
use rune::{El, el, text};

use super::Paint;
use super::tokens::Tokens;
use super::tokens::Voice;
use crate::desk::Desk;
use crate::ui::Cover;

pub(super) fn marks(desk: &Desk, id: &ResourceId, t: &Tokens) -> Vec<El> {
    let number = desk.pane_numbers.iter().position(|pane| pane == id);
    let number = number.map(|at| {
        let digit = text((at + 1).to_string())
            .font(t.ty.display)
            .color(t.roles.text.text.paint());
        let chip = el()
            .padding(t.space.s4)
            .radius(t.radius.lg)
            .fill(t.roles.layer.raised.paint())
            .border(t.space.hairline, t.roles.border.focus.paint())
            .child(digit);
        el().key(format!("pane-number-{id}"))
            .cover()
            .center()
            .label(format!("Pane {}", at + 1))
            .child(chip)
            .inert()
    });
    let sync = desk.synced(id).then(|| {
        text("sync")
            .key(format!("pane-sync-{id}"))
            .font(t.ty.caption.semibold())
            .color(t.roles.accent.accent_text.paint())
            .pin(Some(t.space.s2), Some(t.space.s1), None, None)
            .label("Typing goes to every pane in this tab")
            .inert()
    });
    let host = desk.mixed_pane_host(id).map(|name| {
        el().key(format!("pane-host-{id}"))
            .pin(None, None, Some(t.space.s2), Some(t.space.s1))
            .max_w(t.space.s16 + t.space.s16)
            .px(t.space.s2)
            .radius(t.radius.sm)
            .fill(t.roles.layer.raised.paint())
            .child(
                text(name.to_owned())
                    .font(t.ty.caption)
                    .color(t.roles.text.text.paint())
                    .truncate(),
            )
            .inert()
    });
    let secured = desk.secured(id).then(|| {
        el().key(format!("pane-secure-{id}"))
            .pin(None, Some(t.space.s1), Some(t.space.s2), None)
            .px(t.space.s2)
            .py(t.space.s1)
            .radius(t.radius.sm)
            .fill(t.roles.layer.raised.paint())
            .child(
                rune::row()
                    .gap(t.space.icon_gap)
                    .items_center()
                    .child(
                        rune::icon(&super::icons::LOCK, t.icon.size.xs)
                            .color(t.roles.text.text.paint())
                            .a11y_hidden(),
                    )
                    .child(
                        text("Secure input")
                            .font(t.ty.caption)
                            .color(t.roles.text.text.paint()),
                    ),
            )
            .label("Secure keyboard entry: other apps can't read what you type")
            .inert()
    });
    number
        .into_iter()
        .chain(sync)
        .chain(host)
        .chain(secured)
        .collect()
}
