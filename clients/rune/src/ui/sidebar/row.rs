//! A sidebar row: one tab with inline members, or a resource no tab holds.

use phux_client_runtime::outline::Density;
use phux_protocol::ids::{ResourceId, SessionKey};
use rune::{Color, El, Key, el, memo, row, text};

use super::super::item::Item;
use super::super::state_marks::face;
use super::super::{ListRow, Paint, Rhythm, Tokens, element_keys, motion, tile};
use super::outline::Satellite;
use super::{Header, drag, return_from_sidebar};

mod member;
mod place;
mod status;
use crate::activity::Mark;
use crate::addressable::Identity;
use crate::desk::Desk;
use crate::ui::tokens::Voice;
pub(super) use member::Member;
use member::member;
pub(super) use status::Arrival;
pub(super) use status::selection_group;
use status::{chrome, room};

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

/// The keys of the words that take turns after a row's name: what needs
/// you, and where it is.
const STATE_WORD: &str = "row-state-word";
const PLACE: &str = "row-place";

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
    /// The place is only the word `Pane`: there is nothing better to say.
    pub(super) plain: bool,
    /// The sidebar's width, in whole points: what a place is cut to fit.
    pub(super) room: u16,
    pub(super) key: Option<SessionKey>,
    pub(super) agent: Option<&'a str>,
    pub(super) identity: Identity,
    /// The loudest of its panes' marks.
    pub(super) mark: Mark,
    /// How many panes the tab splits into.
    pub(super) panes: usize,
    pub(super) selected: bool,
    /// The selection pill's group: it fades rather than slides into
    /// another session ([`Desk::selection_parity`]).
    pub(super) group: &'static str,
    /// What its tile's place says of a switch to it.
    pub(super) arrival: Arrival,
    /// Actual tab members, for the inline controls. Empty for singles.
    pub(super) members: Vec<Member>,
    /// The session's colour, for its quiet mark.
    pub(super) color: Option<u32>,
    /// Its depth in the outline, 1 at the top, as a screen reader hears it.
    pub(super) level: u32,
}

impl<'a> Row<'a> {
    /// The row for `item`, a tab or a resource no tab holds, in `owner`'s
    /// session. Its lead names and keys it; its press shows the pane the
    /// tab last had the keyboard in. A `twin` shares its name with a
    /// sibling, so it says which tab of the session it is.
    pub(super) fn for_item(
        desk: &'a Desk,
        item: &Item<'a>,
        owner: Owner<'_>,
        twin: Option<usize>,
    ) -> Self {
        let activities = &desk.activities;
        let lead = item.lead(activities);
        let id = &lead.id;
        let presentation = lead.presentation(desk);
        // A twin shares its name with a sibling: it says which tab of the
        // session it is, quietly, never a raw id.
        let plain = twin.is_some();
        let place = if let Some(tab) = twin {
            Some(format!("tab {tab}"))
        } else {
            place(
                desk,
                cwd(desk, id).unwrap_or(presentation.detail),
                owner.name,
            )
        };
        let selected = desk.selection_target().is_some_and(|id| item.holds(id));
        let failed = item.members().iter().any(|m| desk.switch_failed_for(&m.id));
        Self {
            id,
            target: press_target(desk, item, id),
            session: &lead.session,
            name: item.name(desk),
            place,
            plain,
            room: room(desk),
            key: owner.key,
            agent: activities.agent_name(id),
            identity: presentation.identity,
            mark: item.mark(activities),
            panes: item.members().len(),
            selected,
            group: selection_group(desk),
            arrival: Arrival::of(
                failed,
                selected
                    && desk
                        .selection_target()
                        .is_some_and(|id| desk.switch_spinning(id)),
            ),
            members: Member::inline(desk, item),
            color: owner.color,
            level: 1,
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
            plain: false,
            room: room(desk),
            key: None,
            agent: desk.activities.agent_name(id),
            identity: presentation.identity,
            mark: desk.activities.mark(id),
            panes: 1,
            selected: desk.selection_target() == Some(id),
            group: selection_group(desk),
            arrival: Arrival::Here,
            members: Vec::new(),
            color: None,
            level: 1,
        }
    }

    /// The row's app tile, with its spoken state kept beside the row.
    pub(super) fn identity(&self, ground: Color, t: &Tokens) -> El {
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
        self.attention_el(false, t)
    }

    fn attention_el(&self, truncate: bool, t: &Tokens) -> Option<El> {
        if !self.mark.needs_you() || self.mark == Mark::Done {
            return None;
        }
        let f = face(self.mark, t);
        f.word.map(|word| {
            let word = text(word)
                .key(STATE_WORD)
                .font(t.ty.caption.medium())
                .color(f.ink)
                .a11y_hidden();
            let word = if truncate {
                word.min_w(0.0).truncate()
            } else {
                word
            };
            motion::turn(word, t)
        })
    }

    fn place(&self, quiet: Color, room: f32, t: &Tokens) -> Option<El> {
        let font = t.ty.caption;
        let place = self.fitted(room, font)?;
        let place = text(place)
            .key(PLACE)
            .font(font)
            .color(self.place_ink(quiet, t))
            .truncate_head()
            .min_w(0.0)
            .a11y_hidden();
        Some(motion::turn(place, t))
    }

    /// What follows the name on a single's one line: what needs you stays
    /// whole and the name gives way; else where it is, in quiet caption
    /// type, takes only the room the name leaves. Keeps the row's shape
    /// when empty so attention crossfades in place without remounting the
    /// title, while pulling back the empty slot's gap so long names keep
    /// the row's full width.
    fn inline(&self, t: &Tokens) -> El {
        let title = Rhythm::List.metrics(t).title;
        let place = |e: El| motion::turns(e.h(title.line_px()).items_center());
        if let Some(word) = self.attention(t) {
            return place(el().min_w(0.0).child(word));
        }
        if self.identity.kind == phux_protocol::ResourceKind::AgentSession {
            return place(el().w(0.0)).ml(-t.space.s2);
        }
        let font = t.ty.caption;
        let name = place::name_width(&self.name, title);
        let room = f32::from(self.room) - chrome() - name - t.space.s2;
        let Some(at) = self.fitted(room, font) else {
            return place(el().w(0.0).min_w(0.0)).ml(-t.space.s2);
        };
        let at = text(at)
            .key(PLACE)
            .font(font)
            .color(self.place_ink(t.roles.text.dim.paint(), t))
            .truncate_head()
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .a11y_hidden();
        place(el().w(0.0).grow(1.0).min_w(0.0).child(motion::turn(at, t)))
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
            .child(
                self.place(quiet, self.beside(t), t)
                    .unwrap_or_else(el)
                    .grow(1.0),
            )
            .child(count)
    }
}

/// What stands under a row's name: its session's line where the header
/// shares it, else its split's members and count. A conversation keeps its
/// type below the title; a single terminal fits its place inline.
fn lines(pane: &Row<'_>, session: Option<&Header<'_>>, t: &Tokens) -> Vec<El> {
    let quiet = t.roles.text.dim.paint();
    if let Some(session) = session {
        return vec![session_line(pane, session, quiet, t)];
    }
    if pane.members.is_empty() {
        if pane.identity.kind == phux_protocol::ResourceKind::AgentSession
            && let Some(detail) = &pane.place
        {
            return vec![
                text(detail.clone())
                    .key(PLACE)
                    .font(t.ty.caption)
                    .color(quiet)
                    .min_w(0.0)
                    .truncate()
                    .a11y_hidden(),
            ];
        }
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
    let fits = pane.session_attention_fits(session, t);
    let context = pane.attention_el(!fits, t).map_or_else(
        || {
            let room = pane.session_line_room(session, t);
            pane.place(quiet, room, t)
                .map(|words| motion::turns(el().min_w(0.0).shrink().child(words)))
        },
        |word| {
            let holder = if fits {
                el().min_w(0.0).child(word)
            } else {
                el().min_w(0.0).shrink().child(word)
            };
            Some(motion::turns(holder))
        },
    );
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
                .children(context),
        )
        // Merged and expanded sessions expose the same creation and close tools.
        .child(super::session_tools(session, t))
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
    let said = pane.detail(t).map_or_default(|(words, _)| words);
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
        .inline(one_line.then(|| pane.inline(t)))
        .title_key("sidebar-resource-title")
        .leading(pane.lead(sidebar, t))
        .selected(pane.selected)
        .slides(pane.group)
        .role("treeitem")
        .label(super::super::state_marks::spoken(&pane.name, pane.mark, t))
        .description(spoken_detail(pane, &said))
        .help(tip);
    let row = pressed(row, pane).build(t).level(pane.level);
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
        let tab = d.shown_tab();
        d.show(&target.clone(), &session);
        d.land_tab_change(tab, tx);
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
