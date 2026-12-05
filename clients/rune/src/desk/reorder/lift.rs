//! A drag in the sidebar as it is drawn: the held row or session lifts and
//! follows the pointer, and the sessions a held session passes step aside
//! to show where it would land.

use phux_protocol::ids::{ResourceId, SessionKey};

use super::Grab;
use crate::desk::Desk;

/// How long a dropped item stays over its neighbours, in seconds: past the
/// list spring that carries it into its place.
pub(super) const LANDING: f64 = 0.5;

/// How one sidebar item stands while a drag is under way: at rest, lifted
/// under the pointer by so many points, stepped aside by so many, or just
/// dropped and settling into its place over the rows it passes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stance {
    Rest,
    Lifted(f32),
    Aside(f32),
    Landing,
}

/// The drag the sidebar draws, worked out once a view.
#[derive(Clone, Debug, PartialEq)]
pub struct Lift {
    held: Grab,
    dy: f32,
    /// The sessions a held session passes, each with how far it steps.
    passing: Vec<(SessionKey, f32)>,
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
                Stance::Lifted(self.dy)
            };
        }
        let passed = (self.passing.iter()).find(|(key, _)| Some(*key) == owner);
        passed.map_or(Stance::Rest, |(_, dy)| Stance::Aside(*dy))
    }
}

impl Desk {
    /// The drag the sidebar shows, if one is under way or just landed;
    /// `gap` is the room between the list's rows.
    pub fn lift(&self, gap: f32) -> Option<Lift> {
        let Some((held, dy)) = self.connection.reorder.lift else {
            let (held, at) = self.connection.reorder.landed?;
            return (self.clock - at < LANDING).then_some(Lift {
                held,
                dy: 0.0,
                passing: Vec::new(),
                landing: true,
            });
        };
        let passing = match (held, self.connection.reorder.target()) {
            (Grab::Session(from), Some(Grab::Session(to))) => self.passing(from, to, gap),
            _ => Vec::new(),
        };
        Some(Lift {
            held,
            dy,
            passing,
            landing: false,
        })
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
