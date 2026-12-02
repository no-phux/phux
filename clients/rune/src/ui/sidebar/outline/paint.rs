//! Draws the outline: headings for machines, projects, states and kinds,
//! session headers, and rows, each acting as its kind.

use phux_client_runtime::outline::{Density, Group, Level, Node};
use rune::{El, el, memo, text};

use super::super::items::{Item, given_name};
use super::super::marks::{Counts, histogram};
use super::super::row::{Row, pane_row};
use super::super::{Forced, Header, hosts, item_row, session_header};
use super::chevron;
use super::model::{Listing, Model, Source, Unit};
use crate::addressable::Addressable;
use crate::desk::Desk;
use crate::host_color;
use crate::ui::tokens::{Paint, Tokens, Voice};

/// Draws the outline.
pub(in crate::ui::sidebar) struct Painter<'a, 'm> {
    pub(in crate::ui::sidebar) desk: &'a Desk,
    pub(in crate::ui::sidebar) model: &'m Model<'a>,
    pub(in crate::ui::sidebar) t: &'a Tokens,
}

impl Painter<'_, '_> {
    pub(in crate::ui::sidebar) fn nodes(&self, nodes: &[Node], out: &mut Vec<El>) {
        for node in nodes {
            match node {
                Node::Leaf(leaf) => out.push(self.leaf(*leaf, None)),
                Node::Session(session) => out.extend(self.session(*session, None)),
                Node::Group(group) => self.group(group, out),
            }
        }
    }

    fn group(&self, group: &Group, out: &mut Vec<El>) {
        match group.level {
            Level::Session => {
                if let Some(session) = group.session {
                    out.extend(self.session(session, Some(group)));
                }
            }
            Level::Host => {
                // This machine's name already heads the sidebar, in its
                // machine picker; only other machines get a heading.
                let here = group.host.is_some_and(|h| self.model.hosts[h].here);
                if !here {
                    out.push(self.host_heading(group));
                }
                self.nodes(&group.children, out);
                if !group.folded && group.children.is_empty() {
                    out.extend(self.host_note(group));
                }
            }
            Level::Project | Level::State | Level::Kind => {
                out.push(self.heading(group));
                self.nodes(&group.children, out);
            }
        }
    }

    fn host_heading(&self, group: &Group) -> El {
        let listing = group.host.map(|h| &self.model.listings[h]);
        let count = match listing {
            Some(Listing::Listed(Ok(n))) => Some(n.to_string()),
            Some(Listing::Listed(Err(_))) => Some("offline".to_owned()),
            _ if group.leaves > 0 => Some(group.leaves.to_string()),
            _ => None,
        };
        let (path, folded) = (group.path.clone(), group.folded);
        hosts::host_header(
            &group.label,
            !folded,
            count,
            group.needs_you,
            self.t,
            move |d: &mut Desk| d.toggle_fold(&path, folded),
        )
    }

    /// Why an open machine shows no sessions.
    fn host_note(&self, group: &Group) -> Option<El> {
        let words = match group.host.map(|h| &self.model.listings[h])? {
            Listing::Listed(Ok(_)) => "No sessions".to_owned(),
            Listing::Listed(Err(error)) => error.clone(),
            Listing::Unlisted => "Listing…".to_owned(),
            Listing::Here | Listing::Live => return None,
        };
        let (s, t) = (&self.t.space, self.t);
        Some(
            el().w_full()
                .pl(s.s6 + t.icon.grid + s.icon_gap)
                .pr(s.s2)
                .py(s.s0_5)
                .child(
                    text(words)
                        .font(t.ty.caption)
                        .color(t.roles.text.dim.paint())
                        .truncate(),
                ),
        )
    }

    /// A project, state or kind heading: its name, what needs you under it,
    /// and a press that folds it.
    fn heading(&self, group: &Group) -> El {
        let t = self.t;
        let s = &t.space;
        let (path, folded) = (group.path.clone(), group.folded);
        // A project is the loudest heading, led by what it is (a folder),
        // and sits above the quieter session labels it holds. Its fold
        // waits under the pointer unless it is folded.
        let project = group.level == Level::Project;
        let lead = if project && group.children.is_empty() && !folded {
            super::super::projects::branch_mark(t)
        } else if project {
            rune::icon(&crate::ui::icons::FOLDER, t.icon.size.sm)
                .color(t.roles.text.dim.paint())
                .a11y_hidden()
        } else {
            chevron(folded, t)
        };
        let mut line = crate::ui::pressable(format!("group-{}", group.path), t)
            .w_full()
            .min_h(s.pointer_min)
            .mt(s.s3)
            .pl(s.s1)
            .pr(s.s2)
            .gap(s.s2)
            .items_center()
            .radius(t.radius.sm)
            .hover_group()
            .role("button")
            // The list's arrows press what they reach: a heading they
            // passed would fold, so headings take the pointer only.
            .focusable(false)
            .expanded(!folded)
            .label(group.label.clone())
            .help(if folded { "Show" } else { "Hide" })
            .on_press(move |d: &mut Desk| d.toggle_fold(&path, folded))
            .child(lead)
            .child(
                text(group.label.clone())
                    .font(if project {
                        t.ty.label.semibold()
                    } else {
                        t.ty.caption.semibold()
                    })
                    .color(if project {
                        t.roles.text.text.paint()
                    } else {
                        t.roles.text.dim.paint()
                    })
                    .truncate()
                    .grow(1.0),
            );
        if folded && group.leaves > 0 {
            line = line.child(
                text(group.leaves.to_string())
                    .font(t.ty.caption.figures())
                    .color(t.roles.text.faint.paint())
                    .a11y_hidden(),
            );
        }
        let line = line.child(histogram(
            Counts {
                needs_you: group.needs_you,
                ..Counts::default()
            },
            t,
        ));
        if project {
            line.child(crate::ui::reveal(chevron(folded, t), !folded))
        } else {
            line
        }
    }

    /// A session: its header and rows, its one row when merged, or another
    /// machine's listing. `group` is `None` where the view does not nest by
    /// session.
    fn session(&self, index: usize, group: Option<&Group>) -> Vec<El> {
        let (desk, t) = (self.desk, self.t);
        let session = &self.model.sessions[index];
        let host = &self.model.hosts[session.host];
        match &self.model.sources[index] {
            Source::Glance {
                machine,
                glance,
                dial,
            } => vec![
                // Out of the arrows' reach: one passing it would move the
                // window to that machine.
                hosts::glance_row(machine.clone(), &host.name, glance, *dial, t).focusable(false),
            ],
            Source::Satellite => {
                let name = format!("{} · {}", host.name, session.name);
                let header = Header {
                    id: u32::MAX - u32::try_from(index).unwrap_or(0),
                    name: &name,
                    key: None,
                    current: self.shows_any_of(index),
                    counts: Counts::default(),
                    count: group.map_or(0, |g| g.leaves),
                    host: Some((host.name.as_str(), host_color::entry(&host.name).0)),
                    color: crate::session_color::of(&session.name),
                    branch: false,
                    target: false,
                    fold: group.map(|g| (g.path.clone(), g.folded)),
                };
                let mut out = vec![memo(
                    format!("satellite-{name}"),
                    (&header, t.version),
                    || session_header(&header, t),
                )];
                // A satellite session keeps its `host · session` header over
                // even one row: the row alone would not say whose it is.
                if let Some(merged) = group.and_then(|g| g.merged) {
                    out.push(self.leaf(merged, None));
                } else if let Some(group) = group {
                    self.nodes(&group.children, &mut out);
                }
                out
            }
            Source::Local(descriptor) => {
                let current = desk.selected_session_name();
                let dropping = desk.connection.reorder.target();
                let header = Header {
                    id: descriptor.id,
                    name: &descriptor.name,
                    key: descriptor.key,
                    current: current.as_deref() == Some(descriptor.name.as_str()),
                    counts: self
                        .model
                        .counts
                        .get(&descriptor.id)
                        .copied()
                        .unwrap_or_default(),
                    count: group.map_or(0, |g| g.leaves.max(usize::from(g.merged.is_some()))),
                    host: None,
                    color: crate::session_color::of(&descriptor.name),
                    branch: session.linked,
                    target: dropping.is_some()
                        && dropping == descriptor.key.map(crate::desk::Grab::Session),
                    fold: group.map(|g| (g.path.clone(), g.folded)),
                };
                let merged = group.and_then(|g| g.merged);
                if let Some(merged) = merged.filter(|l| !self.split(*l)) {
                    return vec![self.leaf(merged, Some(&header))];
                }
                let mut out = vec![memo(
                    format!("session-{}", descriptor.id),
                    (&header, t.version),
                    || session_header(&header, t),
                )];
                // A split tab keeps its session's header over its row: the
                // row has no room for the session's name, close and fold.
                match (group, merged) {
                    (Some(group), Some(split)) if !group.folded => out.push(self.leaf(split, None)),
                    (Some(group), _) => self.nodes(&group.children, &mut out),
                    (None, _) => {}
                }
                out
            }
        }
    }

    /// One row. `merged` is its session's header, drawn on the row's line.
    fn leaf(&self, index: usize, merged: Option<&Header>) -> El {
        let (desk, t) = (self.desk, self.t);
        let spec = &desk.views.spec;
        let detail = spec.detail && spec.density == Density::Comfortable;
        let session = &self.model.sessions[self.model.leaves[index].session];
        match &self.model.units[index] {
            Unit::Local(item) => {
                let siblings = self.siblings(self.model.leaves[index].session);
                let named = |item: &Item| {
                    let lead = item.lead(|id| desk.activities.agent_name(id).is_some());
                    (item.tab.and_then(|tab| given_name(&tab.name)))
                        .unwrap_or_else(|| lead.presentation(desk).name)
                };
                let name = named(item);
                let twin = siblings
                    .iter()
                    .filter(|&&other| match &self.model.units[other] {
                        Unit::Local(other) => named(other) == name,
                        Unit::Satellite { .. } => false,
                    })
                    .count()
                    > 1;
                let fallback;
                let header = if let Some(header) = merged {
                    header
                } else {
                    fallback = self.row_header(index);
                    &fallback
                };
                item_row(desk, item, &name, twin, header, merged.is_some(), detail, t)
            }
            Unit::Satellite { id, label, kind } => {
                let host = &self.model.hosts[session.host].name;
                let resource = Addressable {
                    id: (*id).clone(),
                    label: label.clone(),
                    session_id: 0,
                    session: host.clone(),
                    kind: *kind,
                    mirror: desk.mirror_label(id),
                    parent: None,
                    program: desk
                        .connection
                        .topology
                        .as_ref()
                        .and_then(|t| t.pane(id))
                        .map(crate::addressable::Program::of),
                };
                let presentation = resource.presentation(desk);
                let shown = desk.connection.shown.as_ref().map(|s| &s.resource);
                let row = Row {
                    id,
                    target: id,
                    session: "",
                    name: presentation.name,
                    place: (detail && !presentation.detail.is_empty())
                        .then_some(presentation.detail),
                    key: None,
                    agent: desk.activities.agent_name(id),
                    identity: presentation.identity,
                    mark: desk.activities.mark(id),
                    panes: 1,
                    selected: shown == Some(*id),
                    members: Vec::new(),
                    host: (host.as_str(), host_color::entry(host).0),
                    color: None,
                    state: Forced::Rest,
                };
                memo(format!("pane-{id}"), (&row, t.version), || {
                    pane_row(&row, t)
                })
            }
        }
    }

    /// Whether row `leaf` is a tab of more than one pane.
    fn split(&self, leaf: usize) -> bool {
        matches!(&self.model.units[leaf], Unit::Local(item) if item.members.len() > 1)
    }

    /// Whether the window shows one of `session`'s rows.
    fn shows_any_of(&self, session: usize) -> bool {
        let shown = self.desk.connection.shown.as_ref().map(|s| &s.resource);
        self.siblings(session)
            .into_iter()
            .any(|leaf| match &self.model.units[leaf] {
                Unit::Satellite { id, .. } => Some(*id) == shown,
                Unit::Local(item) => item.members.iter().any(|m| Some(&m.id) == shown),
            })
    }

    /// The leaves of `session`, for telling same-named rows apart.
    fn siblings(&self, session: usize) -> Vec<usize> {
        (0..self.model.leaves.len())
            .filter(|&l| self.model.leaves[l].session == session)
            .collect()
    }

    /// A row's session, for its press and drag, when no header is drawn
    /// with it.
    fn row_header(&self, leaf: usize) -> Header<'_> {
        let session = self.model.leaves[leaf].session;
        let (name, key, id) = match &self.model.sources[session] {
            Source::Local(d) => (d.name.as_str(), d.key, d.id),
            _ => (self.model.sessions[session].name.as_str(), None, 0),
        };
        Header {
            id,
            name,
            key,
            current: false,
            counts: Counts::default(),
            count: 2,
            host: None,
            color: crate::session_color::of(name),
            branch: false,
            target: false,
            fold: None,
        }
    }
}
