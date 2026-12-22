//! Personal shortcuts above the shared session order. Keep them in the
//! scroll area, outside the outline's arrow selection and drag targets.

use phux_protocol::ids::{AuthorityId, SessionKey};
use rune::{El, col, icon, row};

use super::{Desk, Heading, Paint, Tokens, outline, return_from_sidebar};
use crate::ui::{Pressable, icons};

const GROUP: &str = "sidebar-pinned-sessions";

pub(super) fn section(desk: &Desk, t: &Tokens) -> Option<El> {
    let pins = desk.pinned_sessions();
    if pins.is_empty() || desk.holds_rows() {
        return None;
    }
    let folded = desk.views.fold(GROUP).unwrap_or(false);
    let title = Heading::Group
        .shell(GROUP, t)
        .pressable(t)
        .role("button")
        .focusable(true)
        .expanded(!folded)
        .label(format!("Pinned sessions, {}", pins.len()))
        .help(if folded {
            "Expand pinned sessions"
        } else {
            "Collapse pinned sessions"
        })
        .on_press(move |d: &mut Desk| d.toggle_fold(GROUP, folded))
        .child(
            icon(&icons::PIN, t.icon.size.sm)
                .color(t.roles.text.dim.paint())
                .a11y_hidden(),
        )
        .child(Heading::Group.title("Pinned", t))
        .child(outline::chevron(folded, t));
    let mut section = col().w_full().px(t.space.s2).child(title);
    if !folded {
        for (owner, key, name) in pins {
            section = section.child(shortcut(owner, key, name, t));
        }
    }
    Some(section)
}

fn shortcut(owner: AuthorityId, key: SessionKey, name: &str, t: &Tokens) -> El {
    row()
        .key(format!("sidebar-pin-{key}"))
        .w_full()
        .min_h(t.space.pointer_min)
        .items_center()
        .pl(t.space.s6)
        .pr(t.space.s2)
        .radius(t.radius.md)
        .pressable(t)
        .role("button")
        .focusable(true)
        .label(format!("Open pinned session {name}"))
        .help(format!("{name} · Right-click to unpin"))
        .on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
            if d.pin_authority() != Some(owner) {
                return;
            }
            let Some(session) = d
                .connection
                .topology
                .as_ref()
                .and_then(|topology| topology.session_keyed(&key))
            else {
                return;
            };
            let name = session.name.clone();
            let tab = d.shown_tab();
            d.show_session(&name);
            d.land_tab_change(tab, tx);
            return_from_sidebar(d, tx);
        })
        .on_secondary_press_local(move |d: &mut Desk, event, _| {
            if d.pin_authority() == Some(owner) {
                d.open_session_menu(key, event.window());
            }
        })
        .a11y_action("unpin", "Unpin session", move |d: &mut Desk, _| {
            d.set_session_pin(owner, key, false);
        })
        .child(Heading::Session.tree_title(name, t))
}
