//! Where a finger has the terminal's page, the Sessions drawer it pulls in
//! and the pane canvas it swipes, as live values their views bind: a move
//! paints without running the view or laying it out, as the dismiss swipes
//! and the switcher card already do. The view runs again only when what it
//! shows changes (a gesture starting, its target, its commit point). A lift
//! hands the finger's speed on to whatever moves next.

use phux_design::tokens::SPACE;
use rune::Live;

use super::swipe::PULL_COMMIT;

/// How far Sessions' list drifts in behind a pulling finger, as far as a
/// Settings level's cover drifts out (`ui/phone/motion.rs`, `drift`).
pub(crate) const DRIFT: f32 = SPACE.s16;

#[derive(Clone)]
pub struct Follow {
    /// The page's sideways shift from its place: zero at rest.
    pub page: Live<[f32; 2]>,
    /// The strip a paging page uncovers: a stage-wide lane shifted so its
    /// part on the stage is that strip, its far edge on the page's.
    pub lane: Live<[f32; 2]>,
    /// The peek's share of the way to committing: its opacity.
    pub cue: Live<f32>,
    /// How far Sessions is pulled in, 0 to 1: its list's opacity, applied
    /// twice so the list trails the frost.
    pub shown: Live<f32>,
    /// The list's drift behind the finger.
    pub drift: Live<[f32; 2]>,
    /// The frost's thickness: whole by the point a lift opens.
    pub frost: Live<f32>,
    /// The pane canvas's travel toward a neighbouring split.
    pub travel: Live<[f32; 2]>,
    /// The shown terminal's grid, stretched past its history's top
    /// (`overscroll.rs`).
    pub overscroll: Live<[f32; 2]>,
    /// A page a swipe paged to, drawn beside the one it left: it settles
    /// next poll from there at this speed.
    arriving: Option<f32>,
}

impl Default for Follow {
    fn default() -> Self {
        Self {
            page: Live::new([0.0; 2]),
            lane: Live::new([0.0; 2]),
            cue: Live::new(0.0),
            shown: Live::new(1.0),
            drift: Live::new([0.0; 2]),
            frost: Live::new(1.0),
            travel: Live::new([0.0; 2]),
            overscroll: Live::new([0.0; 2]),
            arriving: None,
        }
    }
}

impl std::fmt::Debug for Follow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Follow")
            .field("page", &self.page.get())
            .field("shown", &self.shown.get())
            .field("travel", &self.travel.get())
            .field("arriving", &self.arriving)
            .finish_non_exhaustive()
    }
}

impl Follow {
    /// The page `shown` from its place on a stage `w` wide, `share` of the
    /// way to committing.
    pub(super) fn page_at(&self, shown: f32, w: f32, share: f32) {
        self.page.snap([shown, 0.0]);
        let lane = if shown < 0.0 { w + shown } else { shown - w };
        self.lane.snap([lane, 0.0]);
        self.cue.snap(share.clamp(0.0, 1.0));
    }

    /// Let go short: the page springs home from the finger's `speed`.
    pub(super) fn page_home(&self, speed: f32) {
        self.page.set_with_velocity([0.0; 2], [speed, 0.0]);
    }

    /// A committed page: the one shown slides on to `to` at the finger's
    /// `speed` and keeps these values; a page that replaced it at once
    /// starts beside it (`from`), at the same speed, on fresh ones.
    pub(super) fn page_away(&mut self, to: f32, speed: f32, from: Option<f32>) {
        self.page.set_with_velocity([to, 0.0], [speed, 0.0]);
        let Some(from) = from else { return };
        self.page = Live::new([from, 0.0]);
        self.lane = Live::new([0.0; 2]);
        self.cue = Live::new(0.0);
        self.arriving = Some(speed);
    }

    /// Whether a page a swipe paged to is drawn beside the stage, waiting
    /// to settle in.
    pub const fn arriving(&self) -> bool {
        self.arriving.is_some()
    }

    /// The page paged to was drawn beside the stage last frame: it settles
    /// in now, at the speed the finger left it. True when one did.
    pub(super) fn settle_page(&mut self) -> bool {
        let Some(speed) = self.arriving.take() else {
            return false;
        };
        self.page_home(speed);
        true
    }

    /// The page a switch waited for came: it lands on fresh values while
    /// the one paged away keeps its own, parked off the stage.
    pub(super) fn page_landed(&mut self) {
        self.page = Live::new([0.0; 2]);
    }

    /// Sessions pulled `fraction` of the stage in.
    pub(super) fn pull_at(&self, fraction: f32) {
        let fraction = fraction.clamp(0.0, 1.0);
        self.shown.snap(fraction);
        self.drift.snap([-DRIFT * (1.0 - fraction), 0.0]);
        self.frost.snap((fraction / PULL_COMMIT).min(1.0));
    }

    /// A pull lifted at `speed` (stage widths a second): open, Sessions
    /// settles whole from where the finger left it; let go short, it goes
    /// back out the same way, and the next pull or opening gets fresh,
    /// whole values.
    pub(super) fn pull_lifted(&mut self, open: bool, speed: f32) {
        let to = if open { 1.0 } else { 0.0 };
        let thin = self.frost.get() < 1.0;
        self.shown.set_with_velocity(to, speed);
        self.drift
            .set_with_velocity([-DRIFT * (1.0 - to), 0.0], [DRIFT * speed, 0.0]);
        let thickening = if thin { speed / PULL_COMMIT } else { 0.0 };
        self.frost
            .set_with_velocity((to / PULL_COMMIT).min(1.0), thickening);
        if !open {
            self.shown = Live::new(1.0);
            self.drift = Live::new([0.0; 2]);
            self.frost = Live::new(1.0);
        }
    }

    /// The canvas carried `travel` toward a neighbour.
    pub(super) fn travel_at(&self, travel: [f32; 2]) {
        self.travel.snap(travel);
    }

    /// The canvas let go at `speed`: it springs to its place (the new
    /// focus's, when the swipe committed) from there.
    pub(super) fn travel_home(&self, speed: [f32; 2]) {
        self.travel.set_with_velocity([0.0; 2], speed);
    }

    /// A gesture dropped mid-way: everything springs back where it rests.
    pub(super) fn rest(&mut self) {
        self.arriving = None;
        self.page_home(0.0);
        self.travel_home([0.0; 2]);
        self.overscroll.set([0.0; 2]);
        if self.shown.get() < 1.0 {
            self.pull_lifted(false, 0.0);
        }
    }
}
