//! A sidebar row: one tab with inline members, or a resource no tab holds.

use std::collections::HashMap;

use phux_client_runtime::outline::Density;
use phux_protocol::ids::{ResourceId, SessionKey};
use rune::{Color, El, Key, col, el, memo, row, text};

use super::super::item::Item;
use super::super::state_marks::face;
use super::super::{Paint, Tokens, element_keys, lifted, tile};
use super::outline::Satellite;
use super::{Header, drag, return_from_sidebar};
use crate::activity::Mark;
use crate::addressable::Identity;
use crate::desk::Desk;
use crate::host_color;
use crate::ui::tokens::Voice;

/// The session a row belongs to, for its press, its drag and its colour,
/// whether or not its header is drawn beside it.
#[derive(Debug, Clone, Copy, Hash)]
pub(super) struct Owner<'a> {
    pub(super) name: &'a str,
    pub(super) key: Option<SessionKey>,
    /// The session's `[[sessions]]` colour.
    pub(super) color: Option<u32>,
}

impl<'a> Owner<'a> {
    /// Session `name`, with its colour.
    pub(super) fn new(name: &'a str, key: Option<SessionKey>) -> Self {
        Self {
            name,
            key,
            color: crate::session_color::of(name),
        }
    }
}

/// Whether the view shows where each row is under its name.
fn shows_detail(desk: &Desk) -> bool {
    let spec = &desk.views.spec;
    spec.detail && spec.density == Density::Comfortable
}

/// A row: one tab of its session, or a resource no tab holds, with its session
/// kept separately actionable. It reads as the work it
/// holds: who does it (the tile), how it goes (the tile's badge) and what
/// it is (the task, else the program and its folder).
#[derive(Hash)]
pub(super) struct Row<'a> {
    /// The row's lead resource, which names it and keys it.
    pub(super) id: &'a ResourceId,
    /// What a press shows: the pane the tab last had the keyboard in.
    pub(super) target: &'a ResourceId,
    pub(super) session: &'a str,
    pub(super) name: String,
    pub(super) place: Option<String>,
    pub(super) key: Option<SessionKey>,
    pub(super) agent: Option<&'a str>,
    pub(super) identity: Identity,
    /// The loudest of its panes' marks.
    pub(super) mark: Mark,
    /// How many panes the tab splits into.
    pub(super) panes: usize,
    pub(super) selected: bool,
    /// Actual tab members, for the inline controls. Empty for singles.
    pub(super) members: Vec<Member>,
    /// The terminal's machine and its colour, so a recolour redraws.
    pub(super) host: (&'a str, u32),
    /// The session's colour, for its quiet mark.
    pub(super) color: Option<u32>,
}

#[derive(Hash)]
pub(super) struct Member {
    pub(super) id: ResourceId,
    pub(super) name: String,
    pub(super) caption: String,
    pub(super) selected: bool,
    pub(super) mark: Mark,
}

impl<'a> Row<'a> {
    /// The row for `item`, a tab or a resource no tab holds, in `owner`'s
    /// session. Its lead names and keys it; its press shows the pane the
    /// tab last had the keyboard in. A `twin` shares its name with a
    /// sibling, so it adds its id.
    pub(super) fn for_item(desk: &'a Desk, item: &Item<'a>, owner: Owner<'_>, twin: bool) -> Self {
        let activities = &desk.activities;
        let lead = item.lead(activities);
        let id = &lead.id;
        let presentation = lead.presentation(desk);
        let place = if twin {
            Some(id.to_string())
        } else {
            place(desk, presentation.detail, owner.name)
        };
        let here = desk.machines.label();
        Self {
            id,
            target: press_target(desk, item, id),
            session: &lead.session,
            name: item.name(desk),
            place,
            key: owner.key,
            agent: activities.agent_name(id),
            identity: presentation.identity,
            mark: item.mark(activities),
            panes: item.members().len(),
            selected: item.shown(desk),
            members: Member::inline(desk, item),
            host: (here, host_color::entry(here).0),
            color: owner.color,
        }
    }

    /// The row for a pane of a session on machine `host`, which a hub
    /// relays: one pane, no tab, and no session here to press or drag to.
    pub(super) fn for_satellite(desk: &'a Desk, satellite: &Satellite<'a>, host: &'a str) -> Self {
        let id = satellite.id;
        let presentation = satellite.resource(desk, host).presentation(desk);
        Self {
            id,
            target: id,
            session: "",
            name: presentation.name,
            place: place(desk, presentation.detail, ""),
            key: None,
            agent: desk.activities.agent_name(id),
            identity: presentation.identity,
            mark: desk.activities.mark(id),
            panes: 1,
            selected: desk.shown_resource() == Some(id),
            members: Vec::new(),
            host: (host, host_color::entry(host).0),
            color: None,
        }
    }

    /// The existing identity tile, with its spoken state kept beside the row.
    fn identity(&self, ground: Color, t: &Tokens) -> El {
        let lead = tile::tile(&self.identity, self.mark, self.panes, ground, t);
        match (self.mark != Mark::None)
            .then(|| face(self.mark, t).word)
            .flatten()
        {
            Some(word) => el().child(lead).label(word),
            None => lead,
        }
    }

    /// What a screen reader and the tooltip add to the name: the agent and
    /// its status word, where it is, and how many panes it holds, so two
    /// rows with one name always read differently. Whether the word leads.
    pub(super) fn detail(&self, t: &Tokens) -> Option<(String, bool)> {
        let doing = doing(self.agent, self.mark, t);
        let split = (self.panes > 1).then(|| {
            format!(
                "{} panes: {}",
                self.panes,
                self.members
                    .iter()
                    .map(|m| m.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        });
        let (mut words, tinted) = doing.unwrap_or_default();
        for part in [self.place.clone(), split].into_iter().flatten() {
            if !words.is_empty() {
                words.push_str(" · ");
            }
            words.push_str(&part);
        }
        (!words.is_empty()).then_some((words, tinted))
    }

    /// Attention earns a word on the context line. The leading glyph
    /// already shows routine states, and every state is named in the row.
    fn attention(&self, t: &Tokens) -> Option<El> {
        if !self.mark.needs_you() || self.mark == Mark::Done {
            return None;
        }
        let f = face(self.mark, t);
        f.word.map(|word| {
            text(word)
                .font(t.ty.caption.medium())
                .color(f.ink)
                .a11y_hidden()
        })
    }

    fn place(&self, quiet: Color, t: &Tokens) -> Option<El> {
        self.place.as_ref().map(|place| {
            text(place.clone())
                .font(t.ty.caption)
                .color(quiet)
                .truncate_middle()
                .min_w(0.0)
                .a11y_hidden()
        })
    }

    fn context(&self, quiet: Color, t: &Tokens) -> Option<El> {
        self.attention(t).or_else(|| self.place(quiet, t))
    }

    /// Keep the title's full width and let location elide before the status or count.
    fn split_context(&self, quiet: Color, t: &Tokens) -> El {
        let count = text(self.panes.to_string())
            .font(t.ty.caption.figures())
            .color(quiet)
            .min_w(t.space.s4)
            .align(rune::Align::End)
            .a11y_hidden();
        row()
            .w_full()
            .min_w(0.0)
            .mt(t.space.s0_5)
            .gap(t.space.s2)
            .items_center()
            .children(self.attention(t))
            .child(self.place(quiet, t).unwrap_or_else(el).grow(1.0))
            .child(count)
    }
}

/// Real split members are directly selectable, not a hidden disclosure. The
/// row owns keyboard focus; Left/Right reach members without another Tab stop.
fn member(member: &Member, session: &str, t: &Tokens) -> El {
    let (id, session) = (member.id.clone(), session.to_owned());
    let word = member.mark.word();
    let label = if word.is_empty() {
        member.name.clone()
    } else {
        format!("{} · {word}", member.name)
    };
    let ink = if member.selected {
        t.roles.text.text
    } else {
        t.roles.text.dim
    };
    let base = super::super::pressable(element_keys::sidebar_member(&member.id), t)
        .min_w(t.space.pointer_min)
        .min_h(t.space.pointer_min)
        .max_w(t.space.s16 + t.space.s2)
        .px(t.space.s0_5)
        .items_center()
        .radius(t.radius.sm)
        .focusable(false)
        .label(label)
        .help(format!("Open {}", member.name))
        .child(
            text(member.caption.clone())
                // Selection changes ink and puts down an underline, so it
                // cannot move a neighbour onto another line.
                .font(t.ty.caption)
                .color(ink.paint())
                // A duplicate caption ends with the pane id.
                .truncate_middle(),
        );
    // Forced colours can give current and neighbouring captions identical ink.
    // Mark the actual shown member without changing its pitch or hit bounds.
    let base = if member.selected {
        base.description_static("Current pane").child(
            el().key("sidebar-current-member")
                .pin(
                    Some(t.space.s0_5),
                    None,
                    Some(t.space.s0_5),
                    Some(t.space.s0_5),
                )
                .h(t.space.hairline)
                .fill(ink.paint())
                .inert()
                .a11y_hidden(),
        )
    } else {
        base
    };
    base.on_press_tx(move |d: &mut Desk, tx| {
        d.show(id.clone(), &session);
        return_from_sidebar(d, tx);
    })
}

fn name(pane: &Row, session: Option<&Header>, t: &Tokens) -> El {
    let (ink, quiet) = (t.roles.text.text.paint(), t.roles.text.dim.paint());
    let title_font = t.ty.body.lh(t.ty.label.line_px());
    let title = text(pane.name.clone())
        .key("sidebar-resource-title")
        .font(if pane.selected {
            title_font.medium()
        } else {
            title_font
        })
        .color(ink)
        .truncate()
        .w_full()
        .min_w(0.0)
        .a11y_hidden();
    let base = col().grow(1.0).min_w(0.0).child(title);
    if let Some(session) = session {
        return base.child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(t.space.s1)
                .items_center()
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(t.space.s1)
                        .items_center()
                        .child(
                            super::session_heading(session, true, t)
                                .shrink()
                                .min_w(t.space.pointer_min)
                                .h(t.space.pointer_min),
                        )
                        .children(pane.context(quiet, t).map(|words| {
                            words.max_w(t.space.s16 + t.space.s2).truncate()
                        })),
                )
                // Closing belongs to the session line, not a blank column
                // beside the resource title. Its target and hover group stay.
                .children(session.key.map(|key| {
                    super::super::reveal(
                        super::actions::session_controls(Some(key), session.name, t),
                        true,
                    )
                })),
        );
    }
    if pane.members.is_empty() {
        return base.children(pane.context(quiet, t));
    }
    // Keep the declared order (also the Left/Right order). Wrap whole
    // targets before long captions can squeeze a neighbour out of the row.
    let members = row()
        .w_full()
        .min_w(0.0)
        .gaps(t.space.s0_5, t.space.s1)
        .items_center()
        .flex_wrap()
        .children(
            pane.members
                .iter()
                .map(|item| member(item, pane.session, t)),
        );
    base.child(members).child(pane.split_context(quiet, t))
}

/// A row as the sidebar draws it, memoized on everything it shows. With
/// `merged`, its session's header shares its line.
pub(super) fn draw(pane: &Row, merged: Option<&Header>, t: &Tokens) -> El {
    memo(
        element_keys::sidebar_row(pane.id),
        (pane, merged, t.version),
        || match merged {
            Some(session) if pane.panes == 1 => single_row(pane, session, t),
            _ => render_row(pane, None, t),
        },
    )
}

/// One flat resource row, with a separately owned session handle in its quiet
/// context line. The whole row still accepts drops on the session.
fn single_row(pane: &Row, session: &Header, t: &Tokens) -> El {
    let body = el()
        .key(session.element_key())
        .w_full()
        .child(render_row(pane, Some(session), t));
    drag::reorderable(body, session.key, session.target, t)
}

fn render_row(pane: &Row, session: Option<&Header>, t: &Tokens) -> El {
    let selected = pane.selected;
    let sidebar = t.roles.layer.sidebar.paint();
    let host = host_color::on(pane.host.0, sidebar);
    let said = pane.detail(t).map(|(words, _)| words).unwrap_or_default();
    let tip = if said.is_empty() {
        pane.name.clone()
    } else {
        format!("{}: {said}", pane.name)
    };
    let base = row().key(element_keys::sidebar_row(pane.id));
    let base = if selected { lifted(base, t) } else { base };
    let row = t
        .kit
        .interactive(base)
        .w_full()
        .min_h(t.list.row_h)
        .py(t.list.row_py)
        .pl(t.space.s1)
        .pr(t.space.s2)
        .gap(t.space.s2)
        .radius(t.radius.sm)
        .items_center()
        .hover_group()
        .focusable(true)
        .focus_selected(selected)
        .cursor(rune::Cursor::Pointer)
        .label(format!("{} in session {}", pane.name, pane.session))
        .description(said)
        .help(tip)
        .child(pane.identity(sidebar, t).self_start().mt(t.space.s0_5))
        .child(name(pane, session, t))
        .children(selected.then(|| host_color::stripe(host, t)));
    // An outward ring can be clipped by the scroll viewport or visually
    // merge with a selection rail. In forced colours keep it inside.
    let row = if t.forced {
        let width = t.space.focus_ring.width;
        row.focus_ring(width, -width, t.roles.border.focus.paint())
    } else {
        row
    };
    row_actions(row, pane)
}

/// Keep pointer selection, remembered split targets and drag ownership.
fn row_actions(row: El, pane: &Row) -> El {
    let (target, session) = (pane.target.clone(), pane.session.to_owned());
    let row = row.on_press_tx(move |d: &mut Desk, tx| {
        d.show(target.clone(), &session);
        return_from_sidebar(d, tx);
    });
    let members: Vec<_> = pane
        .members
        .iter()
        .map(|m| (m.id.clone(), m.selected))
        .collect();
    let session = pane.session.to_owned();
    let row = row.on_key(move |d: &mut Desk, event, _| {
        let next = match event.key {
            Key::Left => false,
            Key::Right => true,
            _ => return false,
        };
        if members.is_empty() {
            return true;
        }
        let at = members
            .iter()
            .position(|(_, selected)| *selected)
            .unwrap_or(0);
        let index = if next {
            (at + 1) % members.len()
        } else {
            (at + members.len() - 1) % members.len()
        };
        d.show(members[index].0.clone(), &session);
        true
    });
    // A split moves as its tab, from the tab strip; a lone pane drags here.
    match pane.key {
        Some(key) if pane.panes == 1 => drag::resource(row, pane.id, key),
        Some(key) => drag::resource_target(row, pane.id, key),
        None => row,
    }
}

/// What tells a row apart under its name, where the view shows detail:
/// where it is, unless that only repeats its session's name.
fn place(desk: &Desk, detail: String, session: &str) -> Option<String> {
    let says_more = !detail.is_empty() && detail != session;
    (says_more && shows_detail(desk)).then_some(detail)
}

/// What a press on `item`'s row shows: the pane its tab last had the
/// keyboard in, while the tab still holds it, else its lead `id`.
fn press_target<'a>(desk: &'a Desk, item: &Item<'a>, id: &'a ResourceId) -> &'a ResourceId {
    (item.as_tab())
        .and_then(|tab| desk.tab_focus(tab))
        .filter(|focus| item.holds(focus))
        .unwrap_or(id)
}

impl Member {
    /// A split tab's panes as its row's inline members, in its order. Two
    /// with one caption add their ids. A single pane has none.
    fn inline(desk: &Desk, item: &Item) -> Vec<Self> {
        if item.members().len() < 2 {
            return Vec::new();
        }
        let shown = desk.shown_resource();
        let mut members: Vec<_> = (item.members().iter())
            .map(|m| {
                let p = m.presentation(desk);
                Self {
                    id: m.id.clone(),
                    name: p.name,
                    caption: p.caption,
                    selected: shown == Some(&m.id),
                    mark: desk.activities.mark(&m.id),
                }
            })
            .collect();
        let mut captions = HashMap::<String, usize>::new();
        for member in &members {
            *captions.entry(member.caption.clone()).or_default() += 1;
        }
        for member in &mut members {
            if captions[&member.caption] > 1 {
                member.caption = format!("{} {}", member.caption, member.id);
            }
        }
        members
    }
}

/// What a pane is doing, as every list of panes says it: its agent and its
/// mark's word, and whether a state word is in it (it takes the state's
/// tint). `None` when there is neither.
pub(in crate::ui) fn doing(agent: Option<&str>, mark: Mark, t: &Tokens) -> Option<(String, bool)> {
    let word = (mark != Mark::None).then(|| face(mark, t).word).flatten();
    match (agent, word) {
        (Some(agent), Some(word)) => Some((format!("{agent} · {word}"), true)),
        (None, Some(word)) => Some((word.to_owned(), true)),
        (Some(agent), None) => Some((agent.to_owned(), false)),
        (None, None) => None,
    }
}
