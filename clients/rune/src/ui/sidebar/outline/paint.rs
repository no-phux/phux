//! Draws the outline: headings for machines, projects, states and kinds,
//! session headers, and rows, each acting as its kind.

use phux_client_runtime::outline::{Group, Level, Node};
use phux_protocol::ids::SessionKey;
use rune::{El, el, memo, text};

use super::super::heading::{Level as Heading, disclosure};
use super::super::row::{self, Owner, Row};
use super::super::{Header, hosts, session_header};
use super::model::{Listing, Model, Source, Unit};
use crate::desk::{Desk, Grab, Lift, Stance};
use crate::ui::item::Item;
use crate::ui::sidebar::UNREACHABLE;
use crate::ui::state_marks::attention_count;
use crate::ui::tokens::{Paint, Tokens, Voice};
use crate::ui::{Pressable, delay, element_keys, motion};

/// Draws the outline.
pub(in crate::ui::sidebar) struct Painter<'a, 'm> {
    pub(in crate::ui::sidebar) desk: &'a Desk,
    pub(in crate::ui::sidebar) model: &'m Model<'a>,
    pub(in crate::ui::sidebar) t: &'a Tokens,
    /// A drag under way, as the list draws it.
    pub(in crate::ui::sidebar) lift: Option<Lift>,
}

impl Painter<'_, '_> {
    /// Draws `nodes` at outline `depth`, 1 at the top.
    pub(in crate::ui::sidebar) fn nodes(&self, nodes: &[Node], depth: u32, out: &mut Vec<El>) {
        for node in nodes {
            match node {
                Node::Leaf(leaf) => out.push(self.leaf(*leaf, None, depth)),
                Node::Session(session) => out.extend(self.session(*session, None, depth)),
                Node::Group(group) => self.group(group, depth, out),
            }
        }
    }

    fn group(&self, group: &Group, depth: u32, out: &mut Vec<El>) {
        match group.level {
            Level::Session => {
                if let Some(session) = group.session {
                    out.extend(self.session(session, Some(group), depth));
                }
            }
            Level::Host => {
                // This machine's name already heads the sidebar, in its
                // machine picker; only other machines get a heading.
                let here = group.host.is_some_and(|h| self.model.hosts[h].here);
                if !here {
                    out.push(self.slot(self.host_heading(group), None, None, false));
                }
                self.nodes(&group.children, depth + u32::from(!here), out);
                if !group.folded && group.children.is_empty() {
                    out.extend(
                        self.host_note(group)
                            .map(|note| self.slot(note, None, None, false)),
                    );
                }
            }
            Level::Project | Level::State | Level::Kind => {
                out.push(self.slot(self.heading(group).level(depth), None, None, false));
                self.nodes(&group.children, depth + 1, out);
            }
        }
    }

    fn host_heading(&self, group: &Group) -> El {
        let listing = group.host.map(|h| &self.model.listings[h]);
        let count = match listing {
            Some(Listing::Listed(Ok(n))) => Some(n.to_string()),
            Some(Listing::Listed(Err(_))) => Some("offline".to_owned()),
            Some(Listing::Paused) => Some("paused".to_owned()),
            _ if group.leaves > 0 => Some(group.leaves.to_string()),
            _ => None,
        };
        let health = match (listing, group.host) {
            (Some(Listing::Listed(Err(_))), _) => Some(hosts::Health::OFFLINE),
            (Some(Listing::Live), Some(h)) => {
                hosts::Health::relayed(self.desk, &self.model.hosts[h].name)
            }
            _ => None,
        };
        let (path, folded) = (group.path.clone(), group.folded);
        hosts::host_header(
            &group.label,
            !folded,
            (count, health),
            group.needs_you,
            self.t,
            move |d: &mut Desk| d.toggle_fold(&path, folded),
        )
    }

    /// Why an open machine shows no sessions. Its first listing says
    /// nothing until it takes long enough to notice: most come back first.
    fn host_note(&self, group: &Group) -> Option<El> {
        let listing = group.host.map(|h| &self.model.listings[h])?;
        let words = match listing {
            Listing::Listed(Ok(_)) => "No sessions",
            Listing::Listed(Err(_)) => UNREACHABLE,
            Listing::Unlisted => "Loading…",
            Listing::Paused => "Resume to list its sessions",
            Listing::Here | Listing::Live => return None,
        };
        let (s, t) = (&self.t.space, self.t);
        let note = el()
            .key(format!("host-note-{}", group.path))
            .w_full()
            .pl(crate::ui::tile::word_column(t))
            .pr(s.s2)
            .py(s.s0_5)
            .child(
                text(words)
                    .font(t.ty.caption)
                    .color(t.roles.text.dim.paint())
                    .truncate(),
            );
        Some(match listing {
            Listing::Unlisted => delay::after(note, delay::LIST_AFTER, &self.desk.waits, t),
            _ => note,
        })
    }

    /// A project, state or kind heading: its name, what needs you under it,
    /// and a press that folds it.
    fn heading(&self, group: &Group) -> El {
        let t = self.t;
        let (path, folded) = (group.path.clone(), group.folded);
        let level = if group.level == Level::Project {
            Heading::Project
        } else {
            Heading::Group
        };
        // A project is led by what it is: a folder, or its branch when it
        // holds only its own work.
        let lead = (level == Heading::Project).then(|| {
            if group.children.is_empty() && !folded {
                super::super::branch_mark(t)
            } else {
                rune::icon(&crate::ui::icons::FOLDER, t.icon.size.sm)
                    .color(t.roles.text.dim.paint())
                    .a11y_hidden()
            }
        });
        let count = (folded && group.leaves > 0).then(|| {
            text(group.leaves.to_string())
                .font(t.ty.caption.figures())
                .color(t.roles.text.faint.paint())
                .a11y_hidden()
        });
        level
            .shell(element_keys::group(&group.path), t)
            .pressable(t)
            .role("treeitem")
            // The list's arrows press what they reach: a heading they
            // passed would fold, so headings take the pointer only.
            .focusable(false)
            .expanded(!folded)
            .label(group.label.clone())
            .help(level.fold_help(folded))
            .on_press(move |d: &mut Desk| d.toggle_fold(&path, folded))
            .children(lead)
            .child(level.title(group.label.clone(), t))
            .children(count)
            .child(attention_count(group.needs_you, &t.ty, t))
            .child(disclosure(folded, t))
    }

    /// A session: its header and rows, its one row when merged, or another
    /// machine's listing. `group` is `None` where the view does not nest by
    /// session.
    fn session(&self, index: usize, group: Option<&Group>, depth: u32) -> Vec<El> {
        let (desk, t) = (self.desk, self.t);
        let session = &self.model.sessions[index];
        let host = &self.model.hosts[session.host];
        match &self.model.sources[index] {
            Source::Glance {
                machine,
                glance,
                dial,
            } => {
                vec![
                    self.slot(
                        // Out of the arrows' reach: one passing it would move the
                        // window to that machine.
                        hosts::glance_row(machine.clone(), &host.name, glance, *dial, t)
                            .focusable(false),
                        None,
                        None,
                        false,
                    ),
                ]
            }
            Source::Satellite => {
                let name = format!("{} · {}", host.name, session.name);
                let mut header = Header::satellite(
                    index,
                    &name,
                    &session.name,
                    &host.name,
                    self.shows_any_of(index),
                    group,
                );
                header.level = depth;
                let header = memo(header.element_key(), (&header, t.version), || {
                    session_header(&header, t)
                });
                let mut out = vec![self.slot(header, None, None, false)];
                // A satellite session keeps its `host · session` header over
                // even one row: the row alone would not say whose it is.
                if let Some(merged) = group.and_then(|g| g.merged) {
                    out.push(self.leaf(merged, None, depth + 1));
                } else if let Some(group) = group {
                    self.nodes(&group.children, depth + 1, &mut out);
                }
                out
            }
            Source::Local(descriptor) => {
                let counts = self.model.counts.get(&descriptor.id).copied();
                let mut header = Header::local(
                    desk,
                    descriptor,
                    counts.unwrap_or_default(),
                    self.model
                        .pane_counts
                        .get(&descriptor.id)
                        .copied()
                        .unwrap_or_default(),
                    session.linked,
                    group,
                );
                header.level = depth;
                let merged = group.and_then(|g| g.merged);
                if let Some(merged) = merged.filter(|l| !self.split(*l)) {
                    return vec![self.leaf(merged, Some(&header), depth)];
                }
                let key = descriptor.key;
                let header = memo(header.element_key(), (&header, t.version), || {
                    session_header(&header, t)
                });
                let mut out = vec![self.slot(header, key.map(Grab::Session), key, false)];
                // A split tab keeps its session's header over its row: the
                // row has no room for the session's name, close and fold.
                match (group, merged) {
                    (Some(group), Some(split)) if !group.folded => {
                        out.push(self.leaf(split, None, depth + 1));
                    }
                    (Some(group), _) => self.nodes(&group.children, depth + 1, &mut out),
                    (None, _) => {}
                }
                out
            }
        }
    }

    /// One row. `merged` is its session's header, drawn on the row's line.
    fn leaf(&self, index: usize, merged: Option<&Header<'_>>, depth: u32) -> El {
        let (desk, t) = (self.desk, self.t);
        let session = self.model.leaves[index].session;
        let mut row = match &self.model.units[index] {
            Unit::Local(item) => {
                let owner = merged.map_or_else(|| self.owner(session), Header::owner);
                Row::for_item(desk, item, owner, self.twin(index, item))
            }
            Unit::Satellite(satellite) => {
                let host = &self.model.hosts[self.model.sessions[session].host].name;
                Row::for_satellite(desk, satellite, host)
            }
        };
        row.level = depth;
        let owner = row.key;
        let grab = (row.id.local_id())
            .zip(owner)
            .map(|(id, key)| Grab::Resource(id, key));
        let carried = desk.carried(row.id);
        let body = if let Unit::Local(item) = &self.model.units[index]
            && let Some(child) = item.companion
        {
            row::paired(desk, row, child, merged, t)
        } else {
            row::draw(&row, merged, t)
        };
        self.slot(body, grab, owner, carried)
    }

    /// `e` as one row of the list's growth stack: it folds open and shut
    /// on its own, and lifts or steps aside while something is dragged.
    /// `grab` is what dragging it holds, `owner` the session it is of.
    /// `carried`: the server's news is carrying it past its neighbours,
    /// so it passes over them on the sidebar's ground.
    fn slot(&self, e: El, grab: Option<Grab>, owner: Option<SessionKey>, carried: bool) -> El {
        let t = self.t;
        let key = e.key_ref().map(|key| format!("{key}-slot"));
        let slot = el()
            .key(key.unwrap_or_default())
            .w_full()
            .pb(t.list.gap)
            .radius(t.radius.sm)
            .fold_glide(motion::fold(t))
            // What changes along a row in place (a state's word for its
            // place, a folded session's dot) moves and fades in rather
            // than snapping while the row's height holds still.
            .animate_layout()
            .child(if carried {
                motion::carried(e, t.roles.layer.sidebar.paint())
            } else {
                e
            });
        let slot = motion::list_row(slot, t);
        let slot = if carried { slot.raise() } else { slot };
        let ground = t.roles.layer.sidebar.paint();
        let stance = (self.lift.as_ref()).map_or(Stance::Rest, |lift| lift.stance(grab, owner));
        motion::stance(slot, stance, false, ground, t)
    }

    /// When another row of `leaf`'s session shares `item`'s name, the row's
    /// place among its session's rows (from 1), which tells them apart.
    fn twin(&self, leaf: usize, item: &Item<'_>) -> Option<usize> {
        let name = item.name(self.desk);
        let named = |other: usize| match &self.model.units[other] {
            Unit::Local(other) => other.name(self.desk) == name,
            Unit::Satellite(_) => false,
        };
        let siblings = self.siblings(self.model.leaves[leaf].session);
        let twins = siblings.iter().filter(|&&other| named(other)).count() > 1;
        twins.then(|| {
            siblings
                .iter()
                .position(|&l| l == leaf)
                .map_or(1, |at| at + 1)
        })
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

#[cfg(test)]
mod tests;
