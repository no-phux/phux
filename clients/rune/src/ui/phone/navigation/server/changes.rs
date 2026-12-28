//! What can be made and closed on the Sessions page of a computer over
//! protocol 2.

use phux_client_core::blocks::SessionLine;
use phux_core::SessionKey;
use phux_core::block::CloseTarget;
use rune::{El, el, row};

use super::super::menu::Verbs;
use super::super::{activate, dock, grid, section};
use crate::desk::Desk;
use crate::desk::phone::navigation::{Held, Verb};
use crate::ui::icons;
use crate::ui::phone::Look;

/// New session, or the one that is searched for.
pub(in crate::ui::phone::navigation) fn footer(desk: &Desk, query: &str, p: &Look) -> El {
    desk.server()
        .map_or_else(el, |server| dock::of_server(desk, server, query, p))
}

/// The menu of a session, a tab or a block: its name, and what can be done.
pub(in crate::ui::phone::navigation) fn menu(
    desk: &Desk,
    session: SessionKey,
    thing: CloseTarget,
) -> Option<(String, String, Verbs)> {
    let server = desk.server()?;
    let name = server.name_of(session, thing)?;
    let mut verbs: Verbs = vec![(Verb::Open, "Open".into(), &icons::WINDOW, "macwindow")];
    let (close, inside) = match thing {
        CloseTarget::Session(_) => ("Close session", server.name.clone()),
        CloseTarget::Tab(_) => ("Close tab", in_session(desk, session)),
        CloseTarget::Block(_) => ("Close", in_session(desk, session)),
    };
    if server.is_here() {
        if matches!(thing, CloseTarget::Session(_)) {
            verbs.push((Verb::NewPane, "New tab".into(), &icons::PLUS, "plus"));
        }
        if matches!(thing, CloseTarget::Block(_)) {
            let (right, down) = (&icons::SPLIT_RIGHT, &icons::SPLIT_DOWN);
            let system = ("rectangle.split.2x1", "rectangle.split.1x2");
            verbs.push((Verb::SplitRight, "Split right".into(), right, system.0));
            verbs.push((Verb::SplitDown, "Split down".into(), down, system.1));
        }
        verbs.push((Verb::Rename, "Rename".into(), &icons::PENCIL, "pencil"));
        verbs.push((Verb::Close, close.into(), &icons::CLOSE, "xmark"));
    }
    Some((name, inside, verbs))
}

fn in_session(desk: &Desk, session: SessionKey) -> String {
    let server = desk.server();
    let name = server.and_then(|server| server.name_of(session, CloseTarget::Session(session)));
    name.unwrap_or_default()
}

/// `row`, which opens the menu of `thing` when a finger rests on it.
pub(super) fn holds(row: El, key: &str, session: SessionKey, thing: CloseTarget) -> El {
    let key = key.to_owned();
    row.on_secondary_press_local(move |d: &mut Desk, event, tx| {
        let at = [event.window_x, event.window_y];
        d.open_phone_menu(Held::Server(session, thing), key.clone(), at, tx);
    })
}

/// The line of a session with a way to its menu, and with one to a new tab
/// where its tabs are listed.
pub(super) fn with_actions(
    desk: &Desk,
    line_row: El,
    line: &SessionLine,
    current: bool,
    p: &Look,
) -> El {
    let (key, name) = (line.session.key, &line.session.name);
    let held = Held::Server(key, CloseTarget::Session(key));
    let more = section::more(&format!("phone-two-more-{key}"), name, held, p);
    let add = current.then(|| new_tab(desk, key, name, p));
    row()
        .w_full()
        .items_center()
        .pr(grid::clear_inset(p))
        .child(line_row.w(0.0).grow(1.0).min_w(0.0))
        .children(add)
        .child(more)
}

fn new_tab(desk: &Desk, session: SessionKey, name: &str, p: &Look) -> El {
    let can = desk
        .server()
        .is_some_and(|server| server.is_here() && !server.is_making());
    let button = crate::ui::phone::inline_button(
        desk,
        &format!("phone-two-add-{session}"),
        &format!("New tab in {name}"),
        &icons::PLUS,
        can,
        p,
    )
    .focusable(true);
    if !can {
        return button;
    }
    activate(button, move |d, _| d.open_tab_on_server(session))
}
