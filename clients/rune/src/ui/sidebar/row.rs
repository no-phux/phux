//! A sidebar row: one tab with inline members, or a resource no tab holds.

use std::collections::HashMap;

use phux_client_runtime::outline::Density;
use phux_protocol::ids::{ResourceId, SessionKey};
use rune::{Color, El, Key, el, memo, row, text};

use super::super::item::Item;
use super::super::state_marks::face;
use super::super::{ListRow, Paint, Rhythm, Tokens, element_keys, tile};
use super::outline::Satellite;
use super::{Header, drag, return_from_sidebar};
use crate::activity::Mark;
use crate::addressable::Identity;
use crate::desk::Desk;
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
    desk.views.spec.detail && desk.density() == Density::Comfortable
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
            place(
                desk,
                cwd(desk, id).unwrap_or(presentation.detail),
                owner.name,
            )
        };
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
            color: None,
        }
    }

    /// The row's app tile, with its spoken state kept beside the row.
    fn identity(&self, ground: Color, t: &Tokens) -> El {
        let lead = tile::app(&self.identity, self.mark, self.panes, ground, t);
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

    /// Attention earns a word in the row, in its state's tone. The tile's
    /// badge already shows routine states, and every state is named in the
    /// row's description.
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

    /// Attention's word, ending in `…` if it must, or the place, eliding in
    /// its middle.
    fn context(&self, quiet: Color, t: &Tokens) -> Option<El> {
        (self.attention(t).map(El::truncate)).or_else(|| self.place(quiet, t))
    }

    /// What follows the name on a single's one line. What needs you keeps
    /// its word whole and the name gives way; else where it is, in the
    /// title's size and dim ink, takes only the room the name leaves. A
    /// path elides in its middle, keeping its root and its leaf, with the
    /// same `…` the name takes ([`Row::place`]).
    fn inline(&self, t: &Tokens) -> Option<El> {
        if let Some(word) = self.attention(t) {
            return Some(word);
        }
        let place = self.place.clone()?;
        Some(
            text(place)
                .font(Rhythm::List.metrics(t).title)
                .color(t.roles.text.dim.paint())
                .truncate_middle()
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .a11y_hidden(),
        )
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
        d.show(&id.clone(), &session);
        return_from_sidebar(d, tx);
    })
}

/// What stands under a row's name: its session's line where the header
/// shares it, else its split's members and count. A single has none: its
/// context shares the name's line (`Row::inline`).
fn lines(pane: &Row<'_>, session: Option<&Header<'_>>, t: &Tokens) -> Vec<El> {
    let quiet = t.roles.text.dim.paint();
    if let Some(session) = session {
        return vec![session_line(pane, session, quiet, t)];
    }
    if pane.members.is_empty() {
        return Vec::new();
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
    vec![members, pane.split_context(quiet, t)]
}

/// A merged row's session line: the session's heading, the row's context,
/// and the session's close.
fn session_line(pane: &Row<'_>, session: &Header<'_>, quiet: Color, t: &Tokens) -> El {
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
                .children(
                    pane.context(quiet, t)
                        .map(|words| words.max_w(t.space.s16 + t.space.s2)),
                ),
        )
        // Closing belongs to the session line, not a blank column
        // beside the resource title. Its target and hover group stay.
        .children(session.key.map(|key| {
            super::super::under_pointer(super::actions::session_controls(
                Some(key),
                session.name,
                t,
            ))
        }))
}

/// A row as the sidebar draws it, memoized on everything it shows. With
/// `merged`, its session's header shares its line.
pub(super) fn draw(pane: &Row<'_>, merged: Option<&Header<'_>>, t: &Tokens) -> El {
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
fn single_row(pane: &Row<'_>, session: &Header<'_>, t: &Tokens) -> El {
    let body = el()
        .key(session.element_key())
        .w_full()
        .child(render_row(pane, Some(session), t));
    drag::reorderable(body, session.key, session.target, t)
}

fn render_row(pane: &Row<'_>, session: Option<&Header<'_>>, t: &Tokens) -> El {
    let sidebar = t.roles.layer.sidebar.paint();
    let said = pane.detail(t).map(|(words, _)| words).unwrap_or_default();
    let tip = if said.is_empty() {
        pane.name.clone()
    } else {
        format!("{}: {said}", pane.name)
    };
    let row = lines(pane, session, t).into_iter().fold(
        ListRow::new(
            element_keys::sidebar_row(pane.id),
            pane.name.clone(),
            Rhythm::List,
        ),
        ListRow::line,
    );
    let one_line = session.is_none() && pane.members.is_empty();
    let row = row
        .inline(one_line.then(|| pane.inline(t)).flatten())
        .title_key("sidebar-resource-title")
        .leading(pane.identity(sidebar, t))
        .selected(pane.selected)
        .role("treeitem")
        .label(super::super::state_marks::spoken(&pane.name, pane.mark, t))
        .description(spoken_detail(pane, &said))
        .help(tip);
    let row = pressed(row, pane).build(t);
    dragged(member_keys(row, pane), pane)
}

/// What a screen reader hears after a row's name: its session, then what
/// the tooltip says (the agent, where it is, the split's panes).
fn spoken_detail(pane: &Row<'_>, said: &str) -> String {
    let session = (!pane.session.is_empty()).then(|| format!("in session {}", pane.session));
    let said = (!said.is_empty()).then(|| said.to_owned());
    [session, said]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Pointer selection shows the pane the tab last had the keyboard in.
fn pressed(row: ListRow, pane: &Row<'_>) -> ListRow {
    let (target, session) = (pane.target.clone(), pane.session.to_owned());
    row.on_press_tx(move |d: &mut Desk, tx| {
        d.show(&target.clone(), &session);
        return_from_sidebar(d, tx);
    })
}

/// Left and Right step through a split's members; either is consumed
/// rather than sent to a terminal behind the list.
fn member_keys(row: El, pane: &Row<'_>) -> El {
    let members: Vec<_> = (pane.members.iter())
        .map(|m| (m.id.clone(), m.selected))
        .collect();
    let session = pane.session.to_owned();
    row.on_key(move |d: &mut Desk, event, _| {
        let next = match event.key {
            Key::Left => false,
            Key::Right => true,
            _ => return false,
        };
        if let Some(id) = step(&members, next) {
            d.show(&id.clone(), &session);
        }
        true
    })
}

/// A split moves as its tab, from the tab strip; a lone pane drags here.
fn dragged(row: El, pane: &Row<'_>) -> El {
    match pane.key {
        Some(key) if pane.panes == 1 => drag::resource(row, pane.id, key),
        Some(key) => drag::resource_target(row, pane.id, key),
        None => row,
    }
}

/// The member after (`next`) or before the shown one, round the split.
fn step(members: &[(ResourceId, bool)], next: bool) -> Option<&ResourceId> {
    if members.is_empty() {
        return None;
    }
    let at = members.iter().position(|(_, shown)| *shown).unwrap_or(0);
    let index = if next {
        (at + 1) % members.len()
    } else {
        (at + members.len() - 1) % members.len()
    };
    Some(&members[index].0)
}

/// Where a terminal is, as its prompt would say it (`~/workspace/phux`).
fn cwd(desk: &Desk, id: &ResourceId) -> Option<String> {
    let topology = desk.connection.topology.as_ref()?;
    let cwd = topology.pane(id)?.cwd.as_deref()?;
    Some(phux_client_core::pane_label::home_path(cwd))
}

/// What tells a row apart beside its name, where the view shows detail:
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
    fn inline(desk: &Desk, item: &Item<'_>) -> Vec<Self> {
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
