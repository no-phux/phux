//! The sidebar: the work on every machine, organized by a view. What the
//! list nests by (machine, project, session, state, kind), which machines
//! and rows it shows, their order, what starts folded and how dense it
//! draws are `[sidebar.views]` configuration, read by the shared outline
//! engine (`phux_client_runtime::outline`); `outline` here turns the window's
//! knowledge into its facts and draws what it returns. Any group folds;
//! sessions drag to reorder and rows drag onto another session. With the
//! sidebar docked these rows are the tabs, and the title bar has none
//! (`tab-bar = "auto"`).
//!
//! Rows are phux's own (OWN), drawn only from the window's tokens:
//! the kit's `SidebarRow` has no inline members on a draggable row, no status
//! words and no variable pitch. They sit in one source list, as the kit's
//! `Sidebar` keeps them: a single Tab stop whose arrows move the selection.

use std::collections::HashMap;

use phux_client_runtime::control::SessionDescriptor;
use phux_client_runtime::outline::Group;
use phux_protocol::ids::SessionKey;
use rune::{El, Key, col, el, row, text};

use super::element_keys;
use super::state_marks::{Counts, dot_size};
use super::tokens::Voice;
use super::{Paint, Pressable, Tokens, under_pointer};
use crate::desk::{Desk, Grab};
use crate::host_color;

/// What an open host's note says when its sessions can't be listed: phux
/// lists it again on its own, so the words never wait on a press.
pub(in crate::ui) const UNREACHABLE: &str = "Can't reach this host. phux keeps checking.";
use crate::keys::Shortcut;

mod actions;
mod items;
pub(crate) use items::focus_target;
pub(crate) use outline::{Drawn, drawn, session_fold};
pub(in crate::ui) use outline::{Listing, Model, Source, Unit};
mod row;
use row::Owner;
pub(in crate::ui) use row::doing;
mod chrome;
use chrome::{awake_button, foot, inbox_button, rule, search};
mod drag;
pub(super) mod edge;
mod heading;
pub(crate) use heading::Level as Heading;
mod hosts;
mod outline;

/// Which session a header heads: a local one, by its id, or another
/// machine's, by its place in the outline's model. The two never share an
/// element key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Heads {
    Local(u32),
    Satellite(usize),
}

/// What a session header draws. Everything its handlers capture is here, so
/// a memoized header is never stale.
#[derive(Hash)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent memoized presentation facts, not states of one machine"
)]
struct Header<'a> {
    heads: Heads,
    name: &'a str,
    key: Option<SessionKey>,
    current: bool,
    /// Folded, it takes the selection: where you are, or where you are
    /// going from the click on.
    selected: bool,
    /// The selection pill's group ([`row::selection_group`]).
    group: &'static str,
    /// Held by the pointer to reorder: only then does it show the grab.
    dragging: bool,
    counts: Counts,
    count: usize,
    actions: bool,
    indicators: bool,
    pane_count: usize,
    /// A satellite session's machine, and its colour so a recolour redraws.
    host: Option<(&'a str, u32)>,
    /// The session's `[[sessions]]` colour.
    color: Option<u32>,
    /// A linked worktree, marked under its project's primary checkout.
    branch: bool,
    /// A dragged session would land here.
    target: bool,
    /// Its group's fold path and whether it is folded, where the view
    /// nests by session.
    fold: Option<(String, bool)>,
    /// Its depth in the outline, 1 at the top, as a screen reader hears it.
    level: u32,
}

impl<'a> Header<'a> {
    /// A session of this window's server, with what its terminals ask of
    /// you. `group` is its group where the view nests by session.
    fn local(
        desk: &Desk,
        descriptor: &'a SessionDescriptor,
        counts: Counts,
        pane_count: usize,
        linked: bool,
        group: Option<&Group>,
    ) -> Self {
        let dropping = desk.connection.reorder.target();
        let held = desk.connection.reorder.held.map(|(grab, _)| grab);
        let current = desk.selected_session_name().as_deref() == Some(descriptor.name.as_str());
        let selected = desk
            .pending_switch()
            .map_or(current, |(session, _)| session == descriptor.id);
        Self {
            heads: Heads::Local(descriptor.id),
            name: &descriptor.name,
            key: descriptor.key,
            current,
            selected,
            group: row::selection_group(desk),
            dragging: held.is_some() && held == descriptor.key.map(Grab::Session),
            counts,
            count: group.map_or(0, |g| g.leaves.max(usize::from(g.merged.is_some()))),
            actions: desk.settings.session_actions,
            indicators: desk.settings.session_indicators,
            pane_count,
            host: None,
            color: crate::session_color::of(&descriptor.name),
            branch: linked,
            target: dropping.is_some() && dropping == descriptor.key.map(Grab::Session),
            fold: group.map(|g| (g.path.clone(), g.folded)),
            level: 1,
        }
    }

    /// Session `session` on another machine a hub relays, the `index`th
    /// session of the outline's model, headed `name` (`host · session`).
    fn satellite(
        index: usize,
        name: &'a str,
        session: &str,
        host: &'a str,
        current: bool,
        group: Option<&Group>,
    ) -> Self {
        Self {
            heads: Heads::Satellite(index),
            name,
            key: None,
            current,
            selected: current,
            group: element_keys::SIDEBAR_SELECTION,
            dragging: false,
            counts: Counts::default(),
            count: group.map_or(0, |g| g.leaves),
            actions: false,
            indicators: false,
            pane_count: 0,
            host: Some((host, host_color::entry(host).0)),
            color: crate::session_color::of(session),
            branch: false,
            target: false,
            fold: group.map(|g| (g.path.clone(), g.folded)),
            level: 1,
        }
    }

    /// The header's element key, which its memo shares.
    fn element_key(&self) -> String {
        match self.heads {
            Heads::Local(id) => element_keys::session_header(id),
            Heads::Satellite(index) => element_keys::satellite_header(index),
        }
    }

    /// The key of the heading that opens the session.
    fn heading_key(&self) -> String {
        match self.heads {
            Heads::Local(id) => element_keys::select_session(id),
            Heads::Satellite(index) => element_keys::select_satellite(index),
        }
    }

    /// The session its rows belong to.
    const fn owner(&self) -> Owner<'a> {
        Owner {
            name: self.name,
            key: self.key,
            color: self.color,
        }
    }
}

fn session_heading(session: &Header<'_>, inline: bool, t: &Tokens) -> El {
    let key = session.key;
    let label = session.name.to_owned();
    let name = label.clone();
    let fold_state = session.fold.clone();
    let sidebar = t.roles.layer.sidebar.paint();
    // Where you are reads from the row's fill, so the label only
    // brightens, at its own weight; a folded session takes the fill itself.
    let here = session.current && !inline;
    let ink = if here {
        t.roles.text.text
    } else {
        Heading::Session.ink(t)
    };
    // Selection slides under the row as a pill; the name keeps its weight
    // so nothing beside it moves.
    let font = Heading::Session.font(t);
    let host = session.host.map(|(host, _)| host);
    let leading = session_marks(host, session.color, session.branch, sidebar, t);
    let heading = row()
        .key(session.heading_key())
        .min_w(0.0)
        .h(t.space.row_h)
        .pl(if inline { 0.0 } else { t.space.s1 })
        .gap(t.space.s1)
        .radius(t.radius.sm)
        .items_center();
    // Marks lead the name inline, so the label starts where the rows'
    // program icons do instead of behind an empty column.
    let heading = heading.children(leading);
    // The heading's label names it; its text would be read twice.
    // Its whole name shows on hover only where the row cuts it short.
    let name_line = text(session.name.to_owned())
        .font(font)
        .color(ink.paint())
        .min_w(0.0)
        .shrink()
        .help_when_truncated(session.name.to_owned())
        .a11y_hidden();
    let heading = heading.child(if session.branch {
        name_line.truncate_middle()
    } else {
        name_line.truncate()
    });
    // An empty session says so beside its name, where a row's detail sits.
    let heading = heading.children((session.count == 0 && !inline).then(|| {
        text("no panes")
            .font(t.ty.caption)
            .color(t.roles.text.faint.paint())
            .ml(t.space.s1)
            .a11y_hidden()
    }));
    // Its job is opening the session: the grab shows only while it is
    // held to reorder.
    let heading = if session.dragging {
        heading.cursor(rune::Cursor::Grab)
    } else {
        heading
    };
    let hovered = name.clone();
    let heading = match key {
        Some(key) => {
            heading
                .pressable(t)
                .focusable(true)
                .focus_selected(session.current)
                .role("treeitem")
                .level(session.level)
                .label(session_name(session))
                .on_hover_change(move |d: &mut Desk, over, tx| {
                    d.hover_session(&hovered, over, tx);
                })
                .a11y_action("move-up", "Move session up", move |d: &mut Desk, tx| {
                    d.move_session_by(key, -1, tx);
                })
                .a11y_action("move-down", "Move session down", move |d: &mut Desk, tx| {
                    d.move_session_by(key, 1, tx);
                })
                .on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
                    let tab = d.shown_tab();
                    d.show_session(&name);
                    d.land_tab_change(tab, tx);
                    return_from_sidebar(d, tx);
                })
                // Left folds the session and Right opens it; either is
                // consumed rather than sent to a terminal behind the list.
                .on_key(move |d: &mut Desk, event, _| {
                    let fold = match event.key {
                        Key::Left => true,
                        Key::Right => false,
                        _ => return false,
                    };
                    if let Some((path, folded)) = &fold_state
                        && *folded != fold
                    {
                        d.toggle_fold(path, *folded);
                    }
                    true
                })
                .on_drag(move |d: &mut Desk, drag, tx| {
                    drag::dragging(d, Grab::Session(key), drag, tx);
                })
                .on_double_press(move |d: &mut Desk| d.rename_session(key, &label))
        }
        None => heading.label(session.name.to_owned()),
    };
    match &session.fold {
        Some((_, folded)) => heading.expanded(!folded),
        None => heading,
    }
}

/// What a screen reader names a session's heading: the session, and how
/// many of its terminals need you.
fn session_name(session: &Header<'_>) -> String {
    match session.counts.needs_you {
        0 => format!("Session {}", session.name),
        1 => format!("Session {}, 1 needs you", session.name),
        n => format!("Session {}, {n} need you", session.name),
    }
}

/// What leads a session's name, on every surface that heads one: its
/// machine's dot (another machine's), its own `[[sessions]]` colour, and the
/// branch of a linked worktree. `ground` is what the dots sit on.
pub(in crate::ui) fn session_marks(
    host: Option<&str>,
    color: Option<u32>,
    branch: bool,
    ground: rune::Color,
    t: &Tokens,
) -> impl Iterator<Item = El> {
    [
        host.map(|host| host_color::dot(host, dot_size(t), ground)),
        color.map(|rgb| host_color::mark(rgb, dot_size(t), ground)),
        branch.then(|| branch_mark(t)),
    ]
    .into_iter()
    .flatten()
}

/// Pointer selection finishes a peek; arrow navigation keeps the rail open.
pub(crate) fn return_from_sidebar(desk: &mut Desk, tx: &mut rune::Tx) {
    if !tx.by_keys() {
        desk.sidebar_peek = false;
        tx.blur();
    }
}

fn session_header(session: &Header<'_>, t: &Tokens) -> El {
    let key = session.key;
    // At rest a session is its label: an open session's rows show their
    // own state, so only a folded one keeps a dot for what waits inside.
    let folded = session.fold.as_ref().is_none_or(|(_, folded)| *folded);
    let header = Heading::Session.shell(session.element_key(), t);
    // Folded over what you are looking at, the session is where you are:
    // the sidebar's one selection slides here.
    let header = header
        .child(super::rows::selection_slot(
            session.selected && folded,
            session.group,
            t.radius.sm,
            t,
        ))
        .child(session_heading(session, false, t).grow(1.0))
        .children(
            folded
                .then(|| heading::session_attention(session.counts, t))
                .flatten(),
        )
        .child(session_tools(session, t))
        .children(
            session
                .fold
                .as_ref()
                .map(|(path, folded)| fold_button(path, *folded, t)),
        );
    // A local session's right-click menu; a satellite has nothing to offer.
    let header = match key {
        Some(key) => header.on_secondary_press_local(move |d: &mut Desk, event, _| {
            d.open_session_menu(key, event.window());
        }),
        None => header,
    };
    drag::reorderable(header, key, session.target, t)
}

/// Stable, discoverable controls; the quiet preference restores hover-only
/// tools without changing their hit targets or session identity.
fn session_tools(session: &Header<'_>, t: &Tokens) -> El {
    let controls = row()
        .items_center()
        .child(actions::new_terminal(session.key, session.name, t))
        .child(actions::session_controls(session.key, session.name, t));
    let controls = if session.actions {
        controls
    } else {
        under_pointer(controls)
    };
    // Keyed: a folded session's attention dot comes and goes before it,
    // and it must stay put rather than remount through the dot.
    row()
        .key("session-tools")
        .items_center()
        // An empty session's heading already says `no panes`.
        .children((session.indicators && session.pane_count > 0).then(|| {
            text(session.pane_count.to_string())
                .font(t.ty.caption.figures())
                .color(t.roles.text.faint.paint())
                .mr(t.space.s1)
                .label(
                    phux_design::plural("count.panes", session.pane_count as u64)
                        .unwrap_or_default(),
                )
        }))
        .child(controls)
}

/// A session's fold: its own press, since the heading's opens the session.
fn fold_button(path: &str, folded: bool, t: &Tokens) -> El {
    let path = path.to_owned();
    let help = Heading::Session.fold_help(folded);
    let button = super::pressable(element_keys::fold(&path), t)
        .size(t.space.pointer_min, t.space.pointer_min)
        .radius(t.radius.sm)
        .center()
        .focusable(false)
        .label(help.clone())
        .help(help)
        .on_press(move |d: &mut Desk| d.toggle_fold(&path, folded))
        .child(outline::chevron(folded, t));
    // The button, not only its chevron: in sight and in reach while
    // folded, under the pointer while open.
    heading::folded_or_hovered(button, folded)
}

/// Native controls keep their own band; the machine menu gets a readable row.
/// Without native leading controls, the original single-row pitch is enough.
fn header(desk: &Desk, t: &Tokens, inset: f32, leading: f32, waiting: usize) -> El {
    let native = leading > 0.0;
    col()
        .w_full()
        .children(native.then(|| {
            el().key("sidebar-native-titlebar")
                .w_full()
                .h(inset)
                .window_drag()
        }))
        .child(
            row()
                .key("sidebar-titlebar")
                .w_full()
                .h(if native { t.space.s8 } else { inset })
                .mb(if desk.sidebar_compact() {
                    0.0
                } else {
                    t.space.s1
                })
                .px(t.space.s2)
                .gap(t.space.s1)
                .items_center()
                .window_drag()
                .child(super::machines::switch(desk, t).grow(1.0))
                .child(search(desk, t))
                .children(awake_button(desk, t))
                .child(inbox_button(desk, waiting, t)),
        )
}

pub(super) fn view(desk: &Desk, ink: &Tokens, inset: f32, leading: f32) -> El {
    let t = ink;
    let s = &t.space;
    let all = desk.addressable();
    let model = outline::Model::new(desk, &all);
    let mut rows = Vec::new();
    outline::Painter {
        desk,
        model: &model,
        t,
        lift: desk.lift(t.list.gap),
    }
    .nodes(&model.outline(desk), 1, &mut rows);
    // Rows grow open and close as folds and arrivals change them.
    let list = outline::list(t)
        .growth(super::motion::rows(t))
        .children(rows);
    let counts: &HashMap<u32, Counts> = &model.counts;
    let waiting = desk.inbox.approvals.len() + counts.values().map(|c| c.waiting()).sum::<usize>();
    let rail = col().key("sidebar-body").w(desk.sidebar_width()).h_full();
    t.sidebar_material(rail, desk.glass())
        .child(header(desk, t, inset, leading, waiting))
        .child(drag::region(folder_drop(
            col()
                .key("sidebar-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pb(if desk.sidebar_compact() { s.s1 } else { s.s2 })
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
            desk,
            t,
        )))
        .children(crate::features::session_actions(desk, t))
        .children(crate::features::sidebar(desk, t))
        .child(
            row()
                .key("sidebar-footer")
                .w_full()
                .px(s.s2)
                .py(if desk.sidebar_compact() {
                    s.icon_gap
                } else {
                    s.s2
                })
                .gap(s.s1)
                .child(rule(t))
                .child(foot(
                    desk,
                    "Pane",
                    "new-terminal",
                    Shortcut::NewTerminal,
                    t,
                    Desk::new_terminal,
                ))
                .child(foot(
                    desk,
                    "Session",
                    "new-session",
                    Shortcut::NewSession,
                    t,
                    Desk::new_session,
                )),
        )
}

#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod member_tests;
#[cfg(test)]
mod motion_tests;
#[cfg(test)]
pub(in crate::ui) mod tests;
#[cfg(test)]
mod views_tests;

/// A folder dropped on the sessions opens a new session at it.
fn folder_drop(list: El, desk: &Desk, t: &Tokens) -> El {
    crate::features::sessions_drop(list.radius(t.radius.sm), desk, t)
}

/// A linked worktree's branch, drawn in the same icon language as its controls.
fn branch_mark(t: &Tokens) -> El {
    rune::icon(&super::icons::BRANCH, t.icon.size.sm)
        .color(t.roles.text.dim.paint())
        .a11y_hidden()
}
