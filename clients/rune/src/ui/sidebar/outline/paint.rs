//! Draws the outline: headings for machines, projects, states and kinds,
//! session headers, and rows, each acting as its kind.

use phux_client_runtime::outline::{Group, Level, Node};
use rune::{El, el, memo, text};

use super::super::row::{self, Owner, Row};
use super::super::{Header, hosts, session_header};
use super::chevron;
use super::model::{Listing, Model, Source, Unit};
use crate::desk::Desk;
use crate::ui::element_keys;
use crate::ui::item::Item;
use crate::ui::state_marks::attention_count;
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
        let mut line = crate::ui::pressable(element_keys::group(&group.path), t)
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
        let line = line.child(attention_count(group.needs_you, &t.ty, t));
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
                let header = Header::satellite(
                    index,
                    &name,
                    &session.name,
                    &host.name,
                    self.shows_any_of(index),
                    group,
                );
                let mut out = vec![memo(header.element_key(), (&header, t.version), || {
                    session_header(&header, t)
                })];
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
                let counts = self.model.counts.get(&descriptor.id).copied();
                let header = Header::local(
                    desk,
                    descriptor,
                    counts.unwrap_or_default(),
                    session.linked,
                    group,
                );
                let merged = group.and_then(|g| g.merged);
                if let Some(merged) = merged.filter(|l| !self.split(*l)) {
                    return vec![self.leaf(merged, Some(&header))];
                }
                let mut out = vec![memo(header.element_key(), (&header, t.version), || {
                    session_header(&header, t)
                })];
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
        let session = self.model.leaves[index].session;
        let row = match &self.model.units[index] {
            Unit::Local(item) => {
                let owner = merged.map_or_else(|| self.owner(session), Header::owner);
                Row::for_item(desk, item, owner, self.twin(index, item))
            }
            Unit::Satellite(satellite) => {
                let host = &self.model.hosts[self.model.sessions[session].host].name;
                Row::for_satellite(desk, satellite, host)
            }
        };
        row::draw(&row, merged, t)
    }

    /// Whether another row of `leaf`'s session shares `item`'s name.
    fn twin(&self, leaf: usize, item: &Item) -> bool {
        let name = item.name(self.desk);
        let named = |other: usize| match &self.model.units[other] {
            Unit::Local(other) => other.name(self.desk) == name,
            Unit::Satellite(_) => false,
        };
        (self.siblings(self.model.leaves[leaf].session).into_iter())
            .filter(|&other| named(other))
            .count()
            > 1
    }

    /// Whether row `leaf` is a tab of more than one pane.
    fn split(&self, leaf: usize) -> bool {
        matches!(&self.model.units[leaf], Unit::Local(item) if item.members().len() > 1)
    }

    /// Whether the window shows one of `session`'s rows.
    fn shows_any_of(&self, session: usize) -> bool {
        (self.siblings(session).into_iter()).any(|leaf| self.model.units[leaf].shown(self.desk))
    }

    /// The leaves of `session`, for telling same-named rows apart.
    fn siblings(&self, session: usize) -> Vec<usize> {
        (0..self.model.leaves.len())
            .filter(|&l| self.model.leaves[l].session == session)
            .collect()
    }

    /// Session `session`, which its rows belong to, when no header is
    /// drawn with them.
    fn owner(&self, session: usize) -> Owner<'_> {
        match &self.model.sources[session] {
            Source::Local(d) => Owner::new(&d.name, d.key),
            _ => Owner::new(&self.model.sessions[session].name, None),
        }
    }
}
