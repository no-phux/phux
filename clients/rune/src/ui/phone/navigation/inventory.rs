//! The inventory as the Sessions page lays it out. It is the sidebar's: the
//! same facts (`sidebar::Model`), nested, ordered and folded by the shared
//! outline engine as the window's view says, in the same fold store. The
//! phone draws it for a thumb: what needs you leads, each session is a
//! header over a card of its panes, and sessions with nothing moving and
//! nothing asking fold under one Quiet band. A search lists every match in
//! place, unfolded.
use phux_client_runtime::outline::{Group, Level, Node, State};
use rune::{El, col, row};

use super::resource::{self, Place};
use super::section::{self, Heading, fold_heading, heading_title, inbox_heading, session_section};
use super::{Desk, Look, button, card, empty_state, grid, note, resource_row};
use crate::addressable::Addressable;
use crate::desk::phone::navigation::QUIET;
use crate::machines::Glance;
use crate::ui::element_keys;
use crate::ui::sidebar::{Listing, Model, Source, Unit};
use crate::ui::state_marks::{dot_size, state_of};
use crate::ui::tokens::Paint;

/// Every query word may match a different inventory field; never screen text.
pub(super) fn matches(words: &[String], fields: &[&str]) -> bool {
    if words.is_empty() {
        return true;
    }
    let haystack = fields.join(" ").to_lowercase();
    words.iter().all(|word| haystack.contains(word))
}

pub(super) fn resource_matches(desk: &Desk, resource: &Addressable, words: &[String]) -> bool {
    let kind = resource.work_kind();
    matches(
        words,
        &[
            &resource.session,
            &resource.label,
            if words.iter().any(|word| word == kind) {
                kind
            } else {
                ""
            },
            if resource.agent.is_some() {
                resource.mirror
            } else {
                ""
            },
            resource.cwd().unwrap_or_default(),
            desk.activities.agent_name(&resource.id).unwrap_or_default(),
            desk.machines.label(),
        ],
    )
}

pub(super) fn terms(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// The Sessions page's list: what needs you, then the outline.
pub(super) fn session_list(desk: &Desk, p: &Look) -> El {
    let Some(phone) = desk.phone.as_ref() else {
        return rune::el();
    };
    let query = terms(&phone.query.text);
    let searching = !query.is_empty();
    let all = told_apart(desk, desk.addressable());
    let model = Model::new(desk, &all);
    let nodes = model.outline_folded(desk, &|path: &str| fold(desk, path, searching));
    let mut layout = Layout {
        desk,
        model: &model,
        activity: activity(desk, &model),
        current: desk.phone_current_session(),
        all: &all,
        query,
        p,
        quiet_count: 0,
        preview: Vec::new(),
        sections: Vec::new(),
        quiet_shown: desk.views.fold(QUIET) == Some(false),
        listed: false,
        tail_at: None,
    };
    let mut pieces = Vec::new();
    layout.nodes(&nodes, Place::Elsewhere, true, &mut pieces);
    let at = layout.tail_at.unwrap_or(pieces.len());
    let tail = layout.tail();
    pieces.splice(at..at, tail);
    // The state groups of a view that nests by state already lead with
    // what needs you.
    let lead = !searching && !desk.views.spec.groups_by(Level::State);
    col()
        .w_full()
        .gap(grid::block_gap(p))
        .children(lead.then(|| needs_you(desk, &all, p)).flatten())
        .children(blocks(pieces, p))
}

/// A session's panes that share a name are told apart in the list: the
/// second "bash" reads "bash 2". Only the list's words; the header and the
/// server keep the pane's own name.
fn told_apart(desk: &Desk, all: std::rc::Rc<[Addressable]>) -> std::rc::Rc<[Addressable]> {
    let mut seen = std::collections::HashMap::<(u32, &str, String), usize>::new();
    let names: Vec<_> = (all.iter())
        .map(|resource| {
            let name = resource.presentation(desk).name;
            let count = seen.entry((resource.session_id, &resource.session, name.clone()));
            let count = count.or_default();
            *count += 1;
            (*count > 1).then(|| format!("{name} {count}"))
        })
        .collect();
    if names.iter().all(Option::is_none) {
        return all;
    }
    let mut all = all.to_vec();
    for (resource, name) in all.iter_mut().zip(names) {
        if let Some(name) = name {
            resource.shown_as(name);
        }
    }
    all.into()
}

/// A search opens every group but another machine's, whose listing a
/// search does not fetch; otherwise the person's folds hold.
fn fold(desk: &Desk, path: &str, searching: bool) -> Option<bool> {
    let step = path.rsplit('/').next().unwrap_or(path);
    if searching && !step.starts_with("host:") {
        return Some(false);
    }
    desk.views.fold(path)
}

/// One thing the list draws: a block of its own (a section, a band), or
/// a row that shares a card with the rows beside it.
enum Piece {
    Block(El),
    Row(El),
}

/// `pieces` as the list's blocks: each run of rows one grouped card.
fn blocks(pieces: Vec<Piece>, p: &Look) -> Vec<El> {
    let mut out = Vec::new();
    let mut run = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Row(row) => run.push(row),
            Piece::Block(block) => {
                if !run.is_empty() {
                    out.push(card(std::mem::take(&mut run), p));
                }
                out.push(block);
            }
        }
    }
    if !run.is_empty() {
        out.push(card(run, p));
    }
    out
}

/// Index by outline session once, including members of split tabs. A tab's
/// leading state decides visibility; the summary counts individual panes.
#[derive(Clone, Copy, Default)]
struct Activity {
    active: bool,
    working: usize,
}

fn activity(desk: &Desk, model: &Model<'_>) -> Vec<Activity> {
    let mut sessions = vec![Activity::default(); model.sessions.len()];
    for (leaf, unit) in model.leaves.iter().zip(&model.units) {
        let Unit::Local(item) = unit else { continue };
        let session = &mut sessions[leaf.session];
        // A conversation remains a destination between turns, even when its
        // parent terminal is idle. Don't count it as work in progress.
        session.active |= matches!(leaf.state, State::NeedsYou | State::Working)
            || item.companion.is_some()
            || item.members().iter().any(|r| r.agent.is_some());
        session.working += item
            .members()
            .iter()
            .filter(|r| state_of(desk.activities.mark(&r.id)) == phux_design::State::Working)
            .count();
    }
    sessions
}

struct Layout<'a, 'm> {
    desk: &'a Desk,
    model: &'m Model<'a>,
    activity: Vec<Activity>,
    current: Option<String>,
    all: &'m [Addressable],
    query: Vec<String>,
    p: &'m Look,
    /// A folded band needs only a count and the first three names.
    quiet_count: usize,
    preview: Vec<&'a str>,
    sections: Vec<El>,
    quiet_shown: bool,
    /// Any match, including ungrouped panes and other machines' listings.
    listed: bool,
    /// Where this machine's sessions end among the top pieces: the Quiet
    /// band and the empty state follow them.
    tail_at: Option<usize>,
}

impl<'a> Layout<'a, '_> {
    fn nodes(&mut self, nodes: &[Node], place: Place, top: bool, out: &mut Vec<Piece>) {
        for node in nodes {
            match node {
                Node::Leaf(leaf) => out.extend(self.rows(*leaf, place).into_iter().map(Piece::Row)),
                Node::Session(session) => self.session(*session, None, out),
                Node::Group(group) => self.group(group, place, top, out),
            }
        }
    }

    fn group(&mut self, group: &Group, place: Place, top: bool, out: &mut Vec<Piece>) {
        match group.level {
            Level::Session => {
                if let Some(session) = group.session {
                    self.session(session, Some(group), out);
                }
            }
            // This machine's sessions are the page; it heads nothing.
            Level::Host if self.here(group) => {
                self.nodes(&group.children, place, false, out);
                if top {
                    self.tail_at = Some(out.len());
                }
            }
            Level::Host => out.push(Piece::Block(self.host(group))),
            Level::Project | Level::State | Level::Kind => out.extend(self.heading(group, place)),
        }
    }

    fn here(&self, group: &Group) -> bool {
        group.host.is_some_and(|h| self.model.hosts[h].here)
    }

    /// A project, state or kind: its heading over what it holds. A search
    /// drops one that holds no match.
    fn heading(&mut self, group: &Group, place: Place) -> Option<Piece> {
        let mut inner = Vec::new();
        self.nodes(&group.children, place, false, &mut inner);
        if !self.query.is_empty() && inner.is_empty() {
            return None;
        }
        let p = self.p;
        let key = element_keys::phone_group(&group.path);
        let title = heading_title(group.label.clone(), p);
        let heading = fold_heading(
            &key,
            &group.label,
            title,
            None,
            group.needs_you,
            (group.path.clone(), group.folded),
            p,
        );
        Some(Piece::Block(
            col()
                .key(format!("{key}-block"))
                .w_full()
                .gap(p.space.s1)
                .child(heading)
                .children(blocks(inner, p)),
        ))
    }

    /// Another machine: its heading, and its sessions while open.
    fn host(&mut self, group: &Group) -> El {
        let p = self.p;
        let label = &group.label;
        let listing = group.host.map(|h| &self.model.listings[h]);
        let served = group.host.is_some_and(|h| self.model.hosts[h].served);
        let title = row()
            .w_full()
            .gap(p.space.s2)
            .items_center()
            .child(crate::host_color::dot(
                label,
                dot_size(p),
                p.roles.layer.ground.paint(),
            ))
            .child(heading_title(label.clone(), p).shrink());
        let key = element_keys::phone_host(label);
        let heading = if served {
            // A machine a hub relays live is always open: nothing to press.
            section::heading_row(row().key(key).label(label.clone()), p)
                .child(section::heading_body(title, None, p))
        } else {
            fold_heading(
                &key,
                label,
                title,
                listing.and_then(listing_summary),
                group.needs_you,
                (group.path.clone(), group.folded),
                p,
            )
        };
        let mut inner = Vec::new();
        self.nodes(&group.children, Place::Elsewhere, false, &mut inner);
        if !group.folded && inner.is_empty() {
            inner.extend(
                listing
                    .and_then(listing_note)
                    .map(|n| Piece::Block(note(n, p))),
            );
        }
        col()
            .w_full()
            .gap(p.space.s1)
            .child(heading)
            .children(blocks(inner, p))
    }

    /// A session as its source draws: a local one's section, a hub's
    /// satellite's rows (each names its session; the machine heads them),
    /// another machine's listed line.
    fn session(&mut self, index: usize, group: Option<&Group>, out: &mut Vec<Piece>) {
        match &self.model.sources[index] {
            Source::Local(descriptor) => out.extend(self.local(index, descriptor, group)),
            Source::Satellite => {
                if let Some(group) = group {
                    self.nodes(&group.children, Place::Elsewhere, false, out);
                }
            }
            Source::Glance {
                machine,
                glance,
                dial,
            } => out.extend(self.glance(index, machine.clone(), glance, *dial)),
        }
    }

    fn contents(&mut self, group: Option<&Group>) -> Vec<Piece> {
        let mut inner = Vec::new();
        if let Some(merged) = group.and_then(|g| g.merged) {
            inner.extend(
                self.rows(merged, Place::Session)
                    .into_iter()
                    .map(Piece::Row),
            );
        } else if let Some(group) = group {
            self.nodes(&group.children, Place::Session, false, &mut inner);
        }
        inner
    }

    /// Only the folded preview needs names. Expanded sections draw their own.
    fn folded_quiet(&mut self, name: &'a str) -> bool {
        self.quiet_count += 1;
        self.listed = true;
        if !self.quiet_shown && self.preview.len() < 3 {
            self.preview.push(name);
        }
        !self.quiet_shown
    }

    fn local(
        &mut self,
        index: usize,
        descriptor: &'a phux_client_runtime::control::SessionDescriptor,
        group: Option<&Group>,
    ) -> Option<Piece> {
        let current = self.current.as_deref() == Some(descriptor.name.as_str());
        let searching = !self.query.is_empty();
        let quiet = !searching && !current && !self.activity[index].active;
        // A collapsed band only needs names. Skip row presentation, controls
        // and menu closures for every pane behind it.
        if quiet && self.folded_quiet(&descriptor.name) {
            return None;
        }
        let inner = self.contents(group);
        if inner.is_empty()
            && !matches(&self.query, &[&descriptor.name, self.desk.machines.label()])
        {
            return None;
        }
        self.listed = true;
        let panes = self
            .model
            .pane_counts
            .get(&descriptor.id)
            .copied()
            .unwrap_or_default();
        let heading = Heading {
            id: descriptor.id,
            current,
            searching,
            name: &descriptor.name,
            color: crate::session_color::of(&descriptor.name),
            linked: self.model.sessions[index].linked,
            panes,
            working: self.activity[index].working,
            waiting: self
                .model
                .counts
                .get(&descriptor.id)
                .map_or(0, |c| c.waiting()),
            fold: group
                .filter(|_| !searching && panes > 0)
                .map(|g| (g.path.clone(), g.folded)),
        };
        let section = session_section(self.desk, &heading, blocks(inner, self.p), self.p);
        if quiet {
            self.sections.push(section);
            return None;
        }
        Some(Piece::Block(section))
    }

    /// Row `leaf`'s panes that the search keeps, each its own row: a
    /// phone opens one pane at a time, so a split tab lists each.
    fn rows(&mut self, leaf: usize, place: Place) -> Vec<El> {
        let (desk, p) = (self.desk, self.p);
        let remote;
        let panes = match &self.model.units[leaf] {
            Unit::Local(item) => {
                if let (Some(child), [terminal]) = (item.companion, item.members()) {
                    let rows = resource::pair(desk, terminal, child, place, p, &self.query);
                    self.listed |= !rows.is_empty();
                    return rows;
                }
                item.members()
            }
            Unit::Satellite(satellite) => {
                remote = self.all.iter().find(|r| &r.id == satellite.id);
                remote.as_slice()
            }
        };
        let rows: Vec<El> = (panes.iter())
            .filter(|r| self.query.is_empty() || resource_matches(desk, r, &self.query))
            .map(|r| resource_row(desk, r, place, p))
            .collect();
        self.listed |= !rows.is_empty();
        rows
    }

    /// Another machine's session, as its listing knows it: pressed, it
    /// moves the window there, unless that machine's only route is ssh.
    fn glance(
        &mut self,
        index: usize,
        machine: Option<String>,
        glance: &Glance,
        dial: bool,
    ) -> Option<Piece> {
        let host = &self.model.hosts[self.model.sessions[index].host].name;
        if !matches(&self.query, &[host, &glance.name]) {
            return None;
        }
        self.listed = true;
        let terminals = phux_design::plural("count.panes", glance.terminals);
        let label = format!("{} · {}", glance.name, terminals.unwrap_or_default());
        let key = element_keys::phone_remote(machine.as_deref(), &glance.name);
        if !dial {
            return Some(Piece::Row(note(label, self.p).key(key)));
        }
        let name = glance.name.clone();
        let row = button(&key, &label, self.p, move |d, _| {
            d.close_phone_sessions_picked();
            d.open_on(machine.clone(), name.clone());
        });
        Some(Piece::Row(row.w_full()))
    }

    /// What follows this machine's sessions: the Quiet band, and why the
    /// list is empty when it is.
    fn tail(&mut self) -> Vec<Piece> {
        let mut out = Vec::new();
        if self.quiet_count > 0 {
            out.push(Piece::Block(self.quiet_band()));
        }
        if !self.listed {
            out.push(Piece::Block(empty_state(
                self.desk,
                !self.query.is_empty(),
                self.p,
            )));
        }
        out
    }

    /// Sessions with nothing moving and nothing asking: one band that names
    /// them while folded and lists them, each under its header, when shown.
    fn quiet_band(&mut self) -> El {
        let p = self.p;
        let shown = self.quiet_shown;
        let sessions =
            phux_design::plural("count.sessions", self.quiet_count as u64).unwrap_or_default();
        let label = format!(
            "Quiet, {sessions}, {}",
            if shown { "shown" } else { "folded" }
        );
        let header = fold_heading(
            "phone-quiet",
            &label,
            heading_title(format!("Quiet · {sessions}"), p),
            (!shown).then(|| {
                let mut preview = self.preview.join(" · ");
                if self.quiet_count > self.preview.len() {
                    preview.push_str(" …");
                }
                preview
            }),
            0,
            (QUIET.to_owned(), !shown),
            p,
        );
        col()
            .key("phone-quiet-band")
            .w_full()
            .gap(p.space.s2)
            .child(header)
            .children(std::mem::take(&mut self.sections))
    }
}

/// What a machine's heading says under its name: how many sessions its
/// listing holds, or that it cannot be reached.
fn listing_summary(listing: &Listing) -> Option<String> {
    match listing {
        Listing::Listed(Ok(n)) => phux_design::plural("count.sessions", *n as u64),
        Listing::Listed(Err(_)) => Some("offline".to_owned()),
        Listing::Paused => Some("paused".to_owned()),
        Listing::Here | Listing::Live | Listing::Unlisted => None,
    }
}

/// Why an open machine shows no sessions.
fn listing_note(listing: &Listing) -> Option<String> {
    match listing {
        Listing::Listed(Ok(_)) => Some("No sessions".to_owned()),
        Listing::Listed(Err(_)) => Some(crate::ui::sidebar::UNREACHABLE.to_owned()),
        Listing::Unlisted => Some("Loading…".to_owned()),
        Listing::Paused => Some("Resume to list its sessions".to_owned()),
        Listing::Here | Listing::Live => None,
    }
}

/// Every pane asking for you, across sessions, ahead of the map: the
/// question a person opens the app with. Their sessions still list them.
fn needs_you(desk: &Desk, all: &[Addressable], p: &Look) -> Option<El> {
    let waiting: Vec<_> = all
        .iter()
        .filter(|r| r.id.host().is_none() && desk.activities.waits_on_you(&r.id))
        .collect();
    if waiting.is_empty() {
        return None;
    }
    let label = format!("Needs you, {}", waiting.len());
    Some(
        col()
            .key("phone-needs-you")
            .w_full()
            .gap(p.space.s1)
            .child(inbox_heading(
                "phone-needs-you-heading",
                "Needs you",
                waiting.len(),
                label,
                p,
            ))
            .child(section::rows(desk, &waiting, resource::Place::NeedsYou, p)),
    )
}
