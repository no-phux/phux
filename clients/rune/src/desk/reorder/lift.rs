//! A drag as the sidebar and the tab strip draw it: the held row, session
//! or tab lifts and follows the pointer, and the sessions a held session
//! passes, or the tabs a held tab passes, step aside to show where it
//! would land.

use phux_protocol::ids::{ResourceId, SessionKey};

use super::Grab;
use crate::desk::Desk;

/// How long a dropped item stays over its neighbours, in seconds: past the
/// list spring that carries it into its place.
pub(super) const LANDING: f64 = 0.5;

/// How one item stands while a drag is under way: at rest, lifted under
/// the pointer by so many points along its list (down the sidebar, across
/// the strip), stepped aside by so many, or just dropped and settling into
/// its place over the ones it passes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stance {
    Rest,
    Lifted(f32),
    Aside(f32),
    Landing,
}

/// The drag the sidebar and the strip draw, worked out once a view.
#[derive(Clone, Debug, PartialEq)]
pub struct Lift {
    held: Grab,
    /// How far the pointer has carried the held item across and down.
    moved: [f32; 2],
    /// The sessions a held session passes, each with how far it steps.
    passing: Vec<(SessionKey, f32)>,
    /// Sibling tabs making room in the vertical list.
    rows: Vec<(Grab, f32)>,
    /// The tabs a held tab passes, each with how far it steps across.
    tabs: Vec<([u8; 16], f32)>,
    /// Dropped a moment ago, not held.
    landing: bool,
}

impl Lift {
    /// How the item `grab` of session `owner` stands: the held item and,
    /// when a session is held, everything of it rides the pointer.
    pub fn stance(&self, grab: Option<Grab>, owner: Option<SessionKey>) -> Stance {
        let session_held = matches!(self.held, Grab::Session(s) if Some(s) == owner);
        if session_held || (grab.is_some() && grab == Some(self.held)) {
            return if self.landing {
                Stance::Landing
            } else {
                Stance::Lifted(self.moved[1])
            };
        }
        if let Some((_, dy)) = self.rows.iter().find(|(row, _)| Some(*row) == grab) {
            return Stance::Aside(*dy);
        }
        let passed = (self.passing.iter()).find(|(key, _)| Some(*key) == owner);
        passed.map_or(Stance::Rest, |(_, dy)| Stance::Aside(*dy))
    }

    /// How the strip's tab `id` stands: the held tab rides the pointer
    /// across, and the ones it passes step aside along the strip.
    pub fn tab_stance(&self, id: [u8; 16]) -> Stance {
        if self.held == Grab::Tab(id) {
            return if self.landing {
                Stance::Landing
            } else {
                Stance::Lifted(self.moved[0])
            };
        }
        let passed = (self.tabs.iter()).find(|(tab, _)| *tab == id);
        passed.map_or(Stance::Rest, |(_, dx)| Stance::Aside(*dx))
    }

    /// Whether a tab is held, not just dropped: the strip's hairlines
    /// step out of the way of the gap.
    pub const fn carries_tab(&self) -> bool {
        matches!(self.held, Grab::Tab(_)) && !self.landing
    }
}

impl Desk {
    /// The drag the sidebar or the strip shows, if one is under way or
    /// just landed; `gap` is the room between the list's rows, or the
    /// strip's between its tabs.
    pub fn lift(&self, gap: f32) -> Option<Lift> {
        let Some((held, moved)) = self.connection.reorder.lift else {
            let (held, at) = self.connection.reorder.landed?;
            return (self.clock - at < LANDING).then_some(Lift {
                held,
                moved: [0.0; 2],
                passing: Vec::new(),
                rows: Vec::new(),
                tabs: Vec::new(),
                landing: true,
            });
        };
        let (mut passing, mut tabs) = (Vec::new(), Vec::new());
        let mut rows = Vec::new();
        match (held, self.connection.reorder.target()) {
            (Grab::Session(from), Some(Grab::Session(to))) => {
                passing = self.passing(from, to, gap);
            }
            (Grab::Tab(from), Some(Grab::Tab(to))) => tabs = self.passing_tabs(from, to, gap),
            (_, Some(Grab::Resource(id, owner))) => {
                rows = self.passing_rows(held, id, owner, gap).unwrap_or_default();
            }
            _ => {}
        }
        Some(Lift {
            held,
            moved,
            passing,
            rows,
            tabs,
            landing: false,
        })
    }

    /// The tabs between `from` and where it would land at `to`, each
    /// stepping toward where `from` stood by its width and the gap.
    fn passing_tabs(&self, from: [u8; 16], to: [u8; 16], gap: f32) -> Vec<([u8; 16], f32)> {
        let tabs = &self.connection.tabs;
        let at = |id| tabs.list.iter().position(|tab| tab.id == id);
        let (Some(a), Some(b)) = (at(from), at(to)) else {
            return Vec::new();
        };
        let Some(width) = self.tab_width(a) else {
            return Vec::new();
        };
        let step = width + gap;
        let (range, way) = if a < b {
            (a + 1..b + 1, -step)
        } else {
            (b..a, step)
        };
        tabs.list[range].iter().map(|tab| (tab.id, way)).collect()
    }

    /// The sessions between `from` and where it would land at `to`, each
    /// stepping toward where `from` stood by its height and a gap.
    fn passing(&self, from: SessionKey, to: SessionKey, gap: f32) -> Vec<(SessionKey, f32)> {
        let keys: Vec<_> = (self.ordered_sessions().iter())
            .filter_map(|s| s.key)
            .collect();
        let at = |key| keys.iter().position(|k| *k == key);
        let (Some(a), Some(b)) = (at(from), at(to)) else {
            return Vec::new();
        };
        let drawn = crate::ui::sidebar_drawn(self);
        // What `from` takes up, its room above included: down to the next
        // session's top, else from the last one's foot to its own.
        let next = keys.get(a + 1).and_then(|n| self.top(*n));
        let step = match (next, self.top(from)) {
            (Some(next), Some(top)) => Some(next - top),
            _ => a
                .checked_sub(1)
                .and_then(|p| Some(self.foot(from, &drawn)? - self.foot(keys[p], &drawn)?)),
        };
        let Some(step) = step.or_else(|| Some(self.foot(from, &drawn)? - self.top(from)? + gap))
        else {
            return Vec::new();
        };
        let (range, way) = if a < b {
            (a + 1..b + 1, -step)
        } else {
            (b..a, step)
        };
        keys[range].iter().map(|key| (*key, way)).collect()
    }

    /// Where session `key`'s header last laid out its top.
    fn top(&self, key: SessionKey) -> Option<f32> {
        (self.connection.reorder.rects.get(&Grab::Session(key))).map(|r| r[1])
    }

    /// Where session `key` ends in the sidebar: the foot of its header or
    /// of the last row drawn under it, as they last laid out.
    fn foot(&self, key: SessionKey, drawn: &crate::ui::SidebarDrawn) -> Option<f32> {
        let reorder = &self.connection.reorder;
        let [_, top, _, h] = *reorder.rects.get(&Grab::Session(key))?;
        let row = |grab: &Grab| {
            matches!(*grab, Grab::Resource(id, owner)
                if owner == key && drawn.rows.contains(&ResourceId::local(id)))
        };
        let foot = (reorder.rects.iter())
            .filter(|(grab, _)| row(grab))
            .map(|(_, r)| r[1] + r[3])
            .fold(top + h, f32::max);
        Some(foot)
    }
}
