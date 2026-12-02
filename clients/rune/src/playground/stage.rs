//! What every fleet scene (hive, kitchen, pitch, pit lane, reef) runs on,
//! written once: an agent as the scenes know it, the clock and the night,
//! the pick, the layout's generation, and the fixed step. A scene keeps only
//! its art and how its creatures move; [`Scene`] says what differs. The
//! galaxy has its own camera and clock and stays apart.

use std::cell::{Ref, RefCell};

use phux_protocol::ids::ResourceId;

use super::{Mood, Pt, Species, ease};
use crate::creature::{self, Work};

/// One fixed step of scene time: the same scene whatever the frame rate.
pub(crate) const STEP: f32 = 1.0 / 60.0;
/// How fast night follows the theme, per second.
const NIGHT_RATE: f32 = 2.5;
/// Close enough to settled: a layer at full or no opacity paints without
/// blending.
const SETTLED: f32 = 0.002;
/// The longest frame a scene steps through; a stall doesn't fast-forward it.
const MAX_FRAME: f32 = 0.05;
/// Scene time's pace with reduced motion.
const REDUCED: f32 = 0.4;

/// The rank a card names, by creature tier, where a scene has no ranks of
/// its own.
pub(crate) const RANKS: [&str; 5] = ["Rookie", "Regular", "Veteran", "Star", "Legend"];

/// An agent as every fleet scene knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    pub id: ResourceId,
    pub name: String,
    /// Its machine, by index into the scene's machines.
    pub host: usize,
    pub mood: Mood,
    pub species: &'static Species,
    /// Its [`crate::creature`] tier, 0 to 4.
    pub tier: usize,
    /// Its work from its machine's agent stats, when published.
    pub work: Option<Work>,
    /// Its terminal's `@N`, else one from its name: the pitch's shirt number.
    pub number: u32,
}

impl Who {
    /// The card a scene with plain ranks shows: rank and work, when its
    /// machine publishes agent stats.
    pub fn rank_card(&self) -> Option<String> {
        let w = self.work?;
        let rank = RANKS[self.tier.min(RANKS.len() - 1)];
        Some(format!("Rank: {rank} · Work: {}", creature::work_line(&w)))
    }
}

/// A scene's creature, as the shared code reads it.
pub trait Actor {
    fn who(&self) -> &Who;
}

/// The state every fleet scene shares: its size and machines, the clock,
/// the night, the pick and the layout's generation. Clone, as the pitch
/// paints a copy of its scene on a worker.
#[derive(Debug, Clone, Default)]
pub struct Stage {
    pub w: f32,
    pub h: f32,
    /// The machines it was laid out for: name, and whether its agents are known.
    pub hosts: Vec<(String, bool)>,
    /// Scene seconds.
    pub t: f32,
    /// Night, 0 to 1, easing toward `nt_target`.
    pub nt: f32,
    pub nt_target: f32,
    /// Reduced motion: scene time slows and cameras snap.
    pub reduce: bool,
    /// The picked agent, whether or not it is still in the scene.
    pub selected: Option<ResourceId>,
    pub hovered: Option<ResourceId>,
    /// Bumped by every new layout, from 1: what is painted once per layout
    /// keys on it. 0 is not laid out yet.
    pub generation: u64,
    /// Scene time not yet stepped.
    carry: f32,
    /// What else the layout was made for (the pit lane's boxes).
    roster: u64,
}

impl Stage {
    pub const fn laid_out(&self) -> bool {
        self.generation > 0
    }

    /// Take a new layout at `w` by `h` for `hosts`, unless it is degenerate
    /// or the one it has. The size before, `[0, 0]` the first time; the
    /// first layout opens at the theme's time of day rather than fading to it.
    pub fn relayout(
        &mut self,
        [w, h]: [f32; 2],
        hosts: &[(String, bool)],
        roster: u64,
    ) -> Option<[f32; 2]> {
        let degenerate = w <= 0.0 || h <= 0.0 || hosts.is_empty();
        #[expect(
            clippy::float_cmp,
            reason = "the size laid out last, compared to tell a relayout from a repeat"
        )]
        let same = w == self.w && h == self.h && hosts == self.hosts && roster == self.roster;
        if degenerate || same {
            return None;
        }
        let old = [self.w, self.h];
        (self.w, self.h, self.roster) = (w, h, roster);
        self.hosts = hosts.to_vec();
        self.generation += 1;
        if !self.was_laid_out(old) {
            self.nt = self.nt_target;
        }
        Some(old)
    }

    fn was_laid_out(&self, [w, _]: [f32; 2]) -> bool {
        w > 0.0
    }

    /// Real seconds `dt` as whole fixed steps, slowed for reduced motion:
    /// how many to run, and the scene time it covers.
    pub fn steps(&mut self, dt: f32) -> (usize, f32) {
        let dt = dt.clamp(0.0, MAX_FRAME) * if self.reduce { REDUCED } else { 1.0 };
        self.carry += dt;
        let mut n = 0;
        #[expect(
            clippy::while_float,
            reason = "a fixed-step accumulator: taking STEP off one at a time is the rounding the sims were tuned on"
        )]
        while self.carry >= STEP {
            self.carry -= STEP;
            n += 1;
        }
        (n, dt)
    }

    /// One step of the clock, and night eased toward the theme's, landing
    /// on it once close.
    pub fn tick(&mut self, dt: f32) {
        self.t += dt;
        self.nt += (self.nt_target - self.nt) * ease(dt, NIGHT_RATE);
        if (self.nt_target - self.nt).abs() < SETTLED {
            self.nt = self.nt_target;
        }
    }

    /// A machine's index clamped to the ones laid out.
    pub fn host_at(&self, host: usize) -> usize {
        host.min(self.hosts.len().saturating_sub(1))
    }

    pub fn host_name(&self, host: usize) -> &str {
        self.hosts
            .get(self.host_at(host))
            .map_or("", |(name, _)| name.as_str())
    }
}

/// A fleet scene's simulation: what differs between scenes, and what each
/// shares through its [`Stage`].
pub trait Scene {
    /// One agent as the scene's `cast` takes it.
    type Cast;
    type Actor: Actor;

    fn stage(&self) -> &Stage;
    fn stage_mut(&mut self) -> &mut Stage;
    /// Every creature, one per agent.
    fn actors(&self) -> &[Self::Actor];
    /// Creatures for exactly `cast`, keeping each one's place and motion.
    fn cast(&mut self, cast: Vec<Self::Cast>);
    /// Lay the scene out at the stage's new size and machines; `old` is the
    /// size before, `[0, 0]` the first time.
    fn build(&mut self, old: [f32; 2]);
    /// One fixed step of the scene's own motion; the clock and the night
    /// have already moved.
    fn act(&mut self, dt: f32);

    /// After the steps of a frame, `dt` scene seconds long: a camera's turn.
    fn follow(&mut self, _dt: f32) {}
    /// What else the layout depends on beyond size and machines.
    fn roster(&self) -> u64 {
        0
    }
    /// The picked agent's card under its name.
    fn card(&self, who: &Who) -> Option<String> {
        who.rank_card()
    }

    /// Lay out at `w` by `h` for `hosts` (name, agents known), unless that
    /// is the layout it has.
    fn layout(&mut self, w: f32, h: f32, hosts: &[(String, bool)]) {
        let roster = self.roster();
        if let Some(old) = self.stage_mut().relayout([w, h], hosts, roster) {
            self.build(old);
        }
    }

    /// Creatures for exactly `cast`; a pick or hover that left goes.
    fn sync(&mut self, cast: Vec<Self::Cast>) {
        self.cast(cast);
        let here = |id: &Option<ResourceId>| id.as_ref().is_none_or(|id| self.actor(id).is_some());
        let (selected, hovered) = (here(&self.stage().selected), here(&self.stage().hovered));
        let stage = self.stage_mut();
        if !selected {
            stage.selected = None;
        }
        if !hovered {
            stage.hovered = None;
        }
    }

    /// One fixed step: the clock, the night, then the scene's motion.
    fn step(&mut self, dt: f32) {
        self.stage_mut().tick(dt);
        self.act(dt);
    }

    /// Advance `dt` real seconds in fixed steps, then the camera.
    fn advance(&mut self, dt: f32) {
        if !self.stage().laid_out() {
            return;
        }
        let (n, dt) = self.stage_mut().steps(dt);
        for _ in 0..n {
            self.step(STEP);
        }
        self.follow(dt);
    }

    fn actor(&self, id: &ResourceId) -> Option<&Self::Actor> {
        self.actors().iter().find(|a| &a.who().id == id)
    }

    /// The picked creature, when it is still in the scene.
    fn picked(&self) -> Option<&Self::Actor> {
        self.actor(self.stage().selected.as_ref()?)
    }

    fn selected_id(&self) -> Option<ResourceId> {
        self.picked().map(|a| a.who().id.clone())
    }

    /// The agents waiting on you, in the scene's order.
    fn waiting_ids(&self) -> Vec<ResourceId> {
        let waiting = self.actors().iter().map(Actor::who);
        let waiting = waiting.filter(|w| w.mood == Mood::Waiting);
        waiting.map(|w| w.id.clone()).collect()
    }

    /// How many of machine `host`'s agents there are, and how many need you.
    fn census(&self, host: usize) -> (usize, usize) {
        let stage = self.stage();
        let mine = self.actors().iter().map(Actor::who);
        let mine: Vec<&Who> = mine.filter(|w| stage.host_at(w.host) == host).collect();
        let waiting = mine.iter().filter(|w| w.mood == Mood::Waiting).count();
        (mine.len(), waiting)
    }
}

/// What a view paints once per layout: the layout's generation it was
/// made for, and the paint.
#[derive(Debug)]
pub struct LayoutCache<T>(RefCell<Option<(u64, T)>>);

impl<T> Default for LayoutCache<T> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl<T> LayoutCache<T> {
    /// The paint for `stage`'s layout, made by `paint` when it has none yet.
    #[expect(clippy::expect_used, reason = "the cell is filled just above")]
    pub fn get(&self, stage: &Stage, paint: impl FnOnce() -> T) -> Ref<'_, T> {
        let fresh =
            |made: &Option<(u64, T)>| made.as_ref().is_some_and(|(g, _)| *g == stage.generation);
        if !fresh(&self.0.borrow()) {
            *self.0.borrow_mut() = Some((stage.generation, paint()));
        }
        Ref::map(self.0.borrow(), |made| {
            &made.as_ref().expect("painted above").1
        })
    }
}

/// A view that zooms in on the picked creature: at about 1.8×, kept inside
/// the scene; else the whole scene. The hive's and the reef's camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowCam {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Default for FollowCam {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        }
    }
}

impl FollowCam {
    /// The whole of a `w` by `h` scene.
    pub fn whole(w: f32, h: f32) -> Self {
        Self {
            x: w / 2.0,
            y: h / 2.0,
            z: 1.0,
        }
    }

    /// Where it heads: `focus` zoomed in, kept inside the stage, else the
    /// whole stage.
    pub fn target(stage: &Stage, focus: Option<Pt>) -> Self {
        let (w, h) = (stage.w, stage.h);
        let Some([x, y]) = focus else {
            return Self::whole(w, h);
        };
        let z = if w < 640.0 { 1.6 } else { 1.85 };
        let (hw, hh) = (w / (2.0 * z), h / (2.0 * z));
        Self {
            x: x.clamp(hw, (w - hw).max(hw)),
            y: y.clamp(hh, (h - hh).max(hh)),
            z,
        }
    }

    /// Ease toward its target over `dt` seconds; near at once with reduced motion.
    pub fn follow(&mut self, stage: &Stage, focus: Option<Pt>, dt: f32) {
        let to = Self::target(stage, focus);
        let k = ease(dt, if stage.reduce { 12.0 } else { 2.6 });
        self.x += (to.x - self.x) * k;
        self.y += (to.y - self.y) * k;
        self.z += (to.z - self.z) * k;
    }

    /// World to screen for a `w` by `h` view: `world * z + o`.
    pub fn view(&self, w: f32, h: f32) -> (f32, Pt) {
        let z = self.z;
        (z, [w / 2.0 - self.x * z, h / 2.0 - self.y * z])
    }
}

#[cfg(test)]
mod tests;

/// What every scene's tests build their fleets from.
#[cfg(test)]
pub(crate) mod fixtures {
    use phux_protocol::ids::ResourceId;

    use super::Who;
    use crate::playground::{CLAUDE, CODEX, Mood};

    /// Machines named `names`, every one's agents known.
    pub(crate) fn hosts(names: &[&str]) -> Vec<(String, bool)> {
        names.iter().map(|n| ((*n).to_owned(), true)).collect()
    }

    /// Machines named `names`, only the first one's agents known.
    pub(crate) fn first_known(names: &[&str]) -> Vec<(String, bool)> {
        let mut hosts = hosts(names);
        for (_, known) in hosts.iter_mut().skip(1) {
            *known = false;
        }
        hosts
    }

    /// Agent `n` on machine `host`, an even one Claude and an odd one Codex,
    /// its shirt number `n`.
    pub(crate) fn who(n: u32, host: usize, mood: Mood) -> Who {
        Who {
            id: ResourceId::local(n),
            name: format!("agent-{n}"),
            host,
            mood,
            species: if n.is_multiple_of(2) { &CLAUDE } else { &CODEX },
            tier: 1,
            work: None,
            number: n,
        }
    }

    /// `who` with `turns` tasks finished, at the tier that earns.
    pub(crate) fn worked(who: Who, turns: u64) -> Who {
        let work = Some(crate::creature::Work {
            turns,
            working_s: 0.0,
        });
        let tier = crate::creature::tier(work.as_ref());
        Who { tier, work, ..who }
    }
}
