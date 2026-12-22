//! Marks laid over a pane's card: its place among a split's tabs, its host
//! in a mixed-host split, its number while `display-panes` shows them, how
//! its program ended while its server keeps it, `sync` while typing is
//! shared, and a lock while secure keyboard entry guards a password prompt.

use phux_protocol::ids::ResourceId;
use rune::{El, el, text};

use super::tokens::Tokens;
use super::tokens::Voice;
use super::{Paint, Room, pane_chip, pane_tag};
use crate::desk::Desk;
use crate::ui::Cover;

pub(super) fn marks(desk: &Desk, id: &ResourceId, t: &Tokens) -> Vec<El> {
    let number = desk.pane_numbers.iter().position(|pane| pane == id);
    let number = number.map(|at| {
        let digit = text((at + 1).to_string())
            .font(t.ty.display)
            .color(t.roles.text.text.paint());
        let chip = pane_chip(digit, Room::Roomy, Some(t.roles.border.focus.paint()), t);
        el().key(format!("pane-number-{id}"))
            .cover()
            .center()
            .label(format!("Pane {}", at + 1))
            .child(chip)
            .inert()
    });
    let sync = desk.synced(id).then(|| {
        pane_tag(
            None,
            "sync",
            t.ty.caption.semibold(),
            t.roles.accent.accent_text.paint(),
            t,
        )
        .key(format!("pane-sync-{id}"))
        .pin(Some(t.space.s2), Some(t.space.s1), None, None)
        .label("Typing goes to every pane in this tab")
        .inert()
    });
    let host = desk.mixed_pane_host(id).map(|name| {
        pane_tag(None, name, t.ty.caption, t.roles.text.text.paint(), t)
            .key(format!("pane-host-{id}"))
            .pin(None, None, Some(t.space.s2), Some(t.space.s1))
            .max_w(t.space.s16 + t.space.s16)
            .inert()
    });
    let secured = desk.secured(id).then(|| {
        pane_tag(
            Some(&super::icons::LOCK),
            "Secure input",
            t.ty.caption,
            t.roles.text.text.paint(),
            t,
        )
        .key(format!("pane-secure-{id}"))
        .pin(None, Some(t.space.s1), Some(t.space.s2), None)
        .label("Secure keyboard entry: other apps can't read what you type")
        .inert()
    });
    let exited = desk.exited(id).map(|exited| {
        let line = exited.line();
        pane_tag(None, &line, t.ty.caption, t.roles.text.text.paint(), t)
            .key(format!("pane-exited-{id}"))
            .pin(Some(t.space.s2), None, None, Some(t.space.s1))
            .label(format!("{line}. Press Return or click to close."))
            .inert()
    });
    tab_badge(desk, id, t)
        .into_iter()
        .chain(number)
        .chain(exited)
        .chain(sync)
        .chain(host)
        .chain(secured)
        .collect()
}

/// `2/3` in the corner of a pane among a split's tabs.
fn tab_badge(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    let slot = (desk.connection.slots.iter()).find(|slot| slot.strip.contains(id))?;
    let at = slot.strip.iter().position(|tab| tab == id)? + 1;
    let label = format!("{at}/{}", slot.strip.len());
    Some(
        rune::text(label)
            .key(format!("slot-tab-{id}"))
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .pin(None, Some(t.space.s1), Some(t.space.s2), None)
            .inert(),
    )
}
