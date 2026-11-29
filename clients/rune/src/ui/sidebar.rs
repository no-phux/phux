//! The sidebar: one list of the work on the server. Each session's rows are
//! its tabs, then any resource no tab holds: compact rows, led by an identity
//! for who works there and how it goes, named after the task. What needs
//! you is counted per session. Local rows are always visible, with no disclosure
//! gutter; only real tab membership layers an identity. With the sidebar docked these rows are the
//! tabs, and the title bar has none (`tab-bar = "auto"`). Sessions
//! of one project sit together, without repeating its matching session name, a linked worktree marked
//! by a branch glyph. They sit under this window's machine; other machines
//! follow, folded, each opening to a glance at its sessions.
//!
//! Rows are phux's own (OWN), drawn only from the window's tokens:
//! the kit's `SidebarRow` has no inline members on a draggable row, no status
//! words and no variable pitch. They sit in one source list, as the kit's
//! `Sidebar` keeps them: a single Tab stop whose arrows move the selection.

use crate::ui::tokens::Voice;
use std::collections::HashMap;

use phux_client_runtime::control::{SessionDescriptor, Topology};
use phux_protocol::ids::SessionKey;
use rune::{El, Key, col, el, memo, row, text};

use super::controls::return_to_terminal_on_click;
use super::rows::State as Forced;
use super::{Paint, Tokens, reveal, tile};
use crate::addressable::Addressable;
use crate::desk::{Desk, Grab};
use crate::host_color;
use crate::keys::Shortcut;

mod actions;
mod items;
pub(crate) use items::focus_target;
use items::{Item, given_name, items};
mod row;
use row::{Member, Row, pane_row};
mod chrome;
use chrome::{awake_button, foot, inbox_button, rule, search};
mod drag;
mod hosts;
use hosts::other_machines;
mod projects;
use projects::branch_mark;
mod marks;
mod satellites;

pub(super) use marks::{Counts, dot_size, face, histogram, mark_color, state_of};
use satellites::satellite_list;

/// What a session header draws. Everything its handlers capture is here, so
/// a memoized header is never stale.
#[derive(Hash)]
struct Header<'a> {
    id: u32,
    name: &'a str,
    key: Option<SessionKey>,
    current: bool,
    counts: Counts,
    count: usize,
    /// A satellite session's machine, and its colour so a recolour redraws.
    host: Option<(&'a str, u32)>,
    /// The session's `[[sessions]]` colour.
    color: Option<u32>,
    /// A linked worktree, marked under its project's primary checkout.
    branch: bool,
    /// A dragged session would land here.
    target: bool,
}

fn session_heading(session: &Header, inline: bool, t: &Tokens) -> El {
    let key = session.key;
    let label = session.name.to_owned();
    let name = label.clone();
    let sidebar = t.roles.layer.sidebar.paint();
    let ink = if session.current && !inline {
        t.roles.text.text
    } else {
        t.roles.text.dim
    };
    let font = if inline {
        t.ty.caption
    } else {
        t.ty.caption.semibold()
    };
    let leading = [
        session
            .host
            .map(|(host, _)| host_color::dot(host, dot_size(t), sidebar)),
        session
            .color
            .map(|rgb| host_color::mark(rgb, dot_size(t), sidebar)),
        session.branch.then(|| branch_mark(t)),
    ];
    let heading = row()
        .key(format!("select-session-{}", session.id))
        .min_w(0.0)
        .h(t.space.row_h)
        .gap(if inline { t.space.s1 } else { t.space.s2 })
        .radius(t.radius.sm)
        .items_center();
    let heading = if inline {
        heading.children(leading.into_iter().flatten())
    } else {
        heading.child(
            row()
                .w(t.space.s6)
                .gap(t.space.s0_5)
                .center()
                .children(leading.into_iter().flatten()),
        )
    };
    let name_line = text(session.name.to_owned()).font(font).color(ink.paint());
    let heading = heading.child(if session.branch {
        name_line.truncate_middle()
    } else {
        name_line.truncate()
    });
    match key {
        Some(key) => {
            t.kit
                .interactive(heading)
                .focusable(true)
                .focus_selected(session.current)
                .cursor(rune::Cursor::Grab)
                .label(format!("Open session {label}"))
                .help("Drag to reorder session")
                .on_press_tx(move |d: &mut Desk, tx| {
                    d.show_session(&name);
                    return_to_terminal_on_click(tx);
                })
                // Local resources are always visible. Consume horizontal keys
                // here rather than sending them to a terminal behind the list.
                .on_key(|_: &mut Desk, event, _| matches!(event.key, Key::Left | Key::Right))
                .on_drag(move |d: &mut Desk, drag, _| d.drag_reorder(Grab::Session(key), drag))
                .on_double_press(move |d: &mut Desk| d.rename_session(key, &label))
        }
        None => heading.label(session.name.to_owned()),
    }
}

fn session_header(session: &Header, t: &Tokens) -> El {
    let key = session.key;
    let header = row()
        .key(format!("session-{}", session.id))
        .w_full()
        .min_h(t.space.pointer_min)
        .mt(t.space.s1)
        .pl(t.space.s1)
        .pr(t.space.s2)
        .gap(t.space.icon_gap)
        .radius(t.radius.sm)
        .items_center()
        .hover_group()
        .child(session_heading(session, false, t).grow(1.0))
        .children((session.count == 0).then(|| {
            text(session.count.to_string())
                .font(t.ty.caption.figures())
                .color(t.roles.text.faint.paint())
                .a11y_hidden()
        }))
        .child(histogram(session.counts, t))
        // Close waits under the pointer: one on every header is a lot of
        // ink beside the names.
        .child(reveal(actions::session_controls(key, session.name, t), true));
    drag::reorderable(header, key, session.target, t)
}

/// Marks that need you, by session: one pass, for every header and the button.
fn counts_by_session(desk: &Desk, topology: &Topology) -> HashMap<u32, Counts> {
    let mut counts: HashMap<u32, Counts> = HashMap::new();
    for pane in &topology.panes {
        let mark = desk.activities.mark(&pane.terminal_id);
        if mark.needs_you() {
            counts.entry(pane.session_id).or_default().add(mark);
        }
    }
    counts
}

/// The rows' source list (the kit `Sidebar`'s): one Tab stop that lands on
/// the selected row; Up and Down move the selection, which follows focus,
/// typing a row's first letters jumps to it, and Esc leaves.
fn source_list(t: &Tokens) -> El {
    col()
        .key("sidebar-list")
        .role("list")
        .label("Sessions")
        .focus_group()
        .focus_follows()
        // Esc leaves a docked rail in place and dismisses a temporary peek.
        .on_key(|d: &mut Desk, event, tx| {
            let back = event.key == Key::Escape;
            if back {
                d.sidebar_peek = false;
                tx.blur();
            }
            back
        })
        .w_full()
        .gap(t.space.s0_5)
        .px(t.space.s2)
}

/// A tab's stable lead supplies identity; its remembered target supplies the
/// press. Keeping that distinction here also keeps both out of the renderer.
fn item_row(desk: &Desk, item: &Item, name: &str, twin: bool, header: &Header, t: &Tokens) -> El {
    let shown = desk.connection.shown.as_ref().map(|s| &s.resource);
    let lead = item.lead(|id| desk.activities.agent_name(id).is_some());
    let id = &lead.id;
    let presentation = lead.presentation(desk);
    let detail = (!presentation.detail.is_empty() && presentation.detail != header.name)
        .then_some(presentation.detail);
    let target = item
        .tab
        .and_then(|tab| desk.tab_focus(tab))
        .filter(|id| item.members.iter().any(|m| &m.id == *id))
        .unwrap_or(id);
    let here = desk.machines.label();
    let row = Row {
        id,
        target,
        session: &lead.session,
        name: name.to_owned(),
        place: twin.then(|| id.to_string()).or(detail),
        key: header.key,
        agent: desk.activities.agent_name(id),
        identity: presentation.identity,
        mark: tile::loudest(item.members.iter().map(|m| desk.activities.mark(&m.id)))
            .unwrap_or_else(|| desk.activities.mark(id)),
        panes: item.members.len(),
        selected: item.members.iter().any(|m| shown == Some(&m.id)),
        members: inline_members(desk, item),
        host: (here, host_color::entry(here).0),
        color: header.color,
        state: Forced::Rest,
    };
    memo(format!("pane-{id}"), (&row, header, t.version), || {
        if header.count == 1 && row.panes == 1 {
            row::single_row(&row, header, t)
        } else {
            pane_row(&row, t)
        }
    })
}

fn inline_members(desk: &Desk, item: &Item) -> Vec<Member> {
    if item.members.len() < 2 {
        return Vec::new();
    }
    let shown = desk.connection.shown.as_ref().map(|s| &s.resource);
    let mut members: Vec<_> = item
        .members
        .iter()
        .map(|m| {
            let p = m.presentation(desk);
            Member {
                id: m.id.clone(),
                name: p.name,
                caption: p.caption,
                selected: shown == Some(&m.id),
                mark: desk.activities.mark(&m.id),
            }
        })
        .collect();
    let mut names = HashMap::<String, usize>::new();
    for member in &members {
        *names.entry(member.caption.clone()).or_default() += 1;
    }
    for member in &mut members {
        if names[&member.caption] > 1 {
            member.caption = format!("{} {}", member.caption, member.id);
        }
    }
    members
}

/// Every session's header and rows (its terminals, then its documents),
/// rebuilt only where their inputs moved: the view runs for each frame of
/// terminal output. A project's sessions stay together without a second gutter.
fn session_list(desk: &Desk, counts: &HashMap<u32, Counts>, t: &Tokens) -> El {
    let current = desk.selected_session_name();
    // Everything a row reads from the tokens: a theme swapped under the
    // same id (Omarchy) or a contrast change still repaints.
    let version = t.version;
    let all = desk.addressable();
    // One pass, not one scan of every resource per session.
    let mut by_session: HashMap<u32, Vec<&Addressable>> = HashMap::new();
    for resource in &all {
        by_session
            .entry(resource.session_id)
            .or_default()
            .push(resource);
    }
    let counts_in = |id: u32| counts.get(&id).copied().unwrap_or_default();
    let dropping = desk.connection.reorder.target();
    let session_rows = |session: &SessionDescriptor, branch: bool| {
        let target = dropping.is_some() && dropping == session.key.map(Grab::Session);
        let mut out = Vec::new();
        let rows = by_session.get(&session.id).map_or(&[][..], Vec::as_slice);
        let tabs = desk.connection.tabs.by_session.get(&session.id);
        let items = items(tabs.map_or(&[][..], Vec::as_slice), rows);
        let color = crate::session_color::of(&session.name);
        let header = Header {
            id: session.id,
            name: &session.name,
            key: session.key,
            current: current.as_deref() == Some(session.name.as_str()),
            counts: counts_in(session.id),
            count: items.len(),
            host: None,
            color,
            branch,
            target,
        };
        let titled: Vec<(&Item, String)> = items
            .iter()
            .map(|item| {
                let lead = item.lead(|id| desk.activities.agent_name(id).is_some());
                let named = item.tab.and_then(|tab| given_name(&tab.name));
                (item, named.unwrap_or_else(|| lead.presentation(desk).name))
            })
            .collect();
        let row_for = |index: usize| {
            let (item, name) = &titled[index];
            let twin = titled.iter().filter(|(.., other)| other == name).count() > 1;
            item_row(desk, item, name, twin, &header, t)
        };
        if items.len() == 1 && items[0].members.len() == 1 {
            out.push(row_for(0));
            return out;
        }
        out.push(memo(
            format!("session-{}", session.id),
            (&header, version),
            || session_header(&header, t),
        ));
        // Terminal ancestry is not tab membership. No local row waits behind a
        // disclosure, even if it was formerly hidden by window-only fold state.
        out.extend((0..items.len()).map(row_for));
        out
    };
    projects::grouped(
        source_list(t),
        &desk.ordered_sessions(),
        |id| counts_in(id).waiting(),
        version,
        t,
        session_rows,
    )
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
                .child(search(t))
                .children(awake_button(desk, t))
                .child(inbox_button(waiting, t)),
        )
}

pub fn view(desk: &Desk, ink: &Tokens, inset: f32, leading: f32) -> El {
    let t = ink;
    let s = &t.space;
    let topology = desk.connection.topology.as_ref();
    let counts = topology.map_or_else(HashMap::new, |top| counts_by_session(desk, top));
    let list = topology.map_or_else(col, |top| {
        col()
            .w_full()
            .child(session_list(desk, &counts, t))
            .children((!top.satellite_sessions.is_empty()).then(|| satellite_list(desk, top, t)))
    });
    let waiting = desk.inbox.approvals.len() + counts.values().map(|c| c.waiting()).sum::<usize>();
    let rail = col().key("sidebar-body").w(desk.sidebar_width()).h_full();
    t.sidebar_material(rail, desk.glass())
        .child(header(desk, t, inset, leading, waiting))
        .child(drag::region(
            col()
                .key("sidebar-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pb(if desk.sidebar_compact() { s.s1 } else { s.s2 })
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(list)
                .child(other_machines(desk, t)),
        ))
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
                    "Terminal",
                    "new-terminal",
                    Shortcut::NewTerminal,
                    t,
                    Desk::new_terminal,
                ))
                .child(foot(
                    "Session",
                    "new-session",
                    Shortcut::NewSession,
                    t,
                    Desk::new_session,
                )),
        )
}

#[cfg(test)]
pub(in crate::ui) mod tests;
