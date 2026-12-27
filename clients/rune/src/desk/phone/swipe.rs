//! A sideways finger on the terminal: it pages to the neighbouring tab, and
//! past a session's last (or first) tab over to the next session, or,
//! landing at the left edge, pulls Sessions in over a blur. Paging follows
//! the finger one to one; crossing into another session is heavier, giving
//! less and asking for more travel with a firmer detent, so it is chosen
//! rather than slid into. Nowhere to go resists like a rubber band. A quick
//! flick does for a long drag, as a phone's pager and its edge drawers do.

use rune_motion::VelocityTracker;

use super::super::Desk;
use super::haptics::Feedback;

/// Points from the left edge where a sideways drag pulls the drawer (or,
/// in Settings, goes back): a thumb's reach past a case's lip and a little
/// over, so a thumb that lands just inside the screen still finds it. The
/// rest of the stage still pages tabs.
pub(crate) const EDGE: f32 = 32.0;
/// How much of the stage a drag crosses to commit when lifted slowly.
pub(crate) const PAGE_COMMIT: f32 = 0.33;
/// How much of the stage a drag crosses to step over into another session.
pub(crate) const SESSION_COMMIT: f32 = 0.5;
/// How much of the finger's travel the page takes while crossing into
/// another session: the weight that tells it apart from a tab.
pub(crate) const SESSION_GIVE: f32 = 0.6;
pub(crate) const PULL_COMMIT: f32 = 0.3;
/// A lift at least this fast (points a second) along the drag commits it.
const FLICK: f32 = 450.0;
/// A flick still travels this far, so a nudge never pages.
pub(super) const FLICK_MIN: f32 = 32.0;
/// A finger still for this long before lifting throws nothing.
const SETTLE: f64 = 0.1;
/// Stage width when none is laid out yet.
const FALLBACK_W: f32 = 390.0;
/// How long a paged-away session waits off the stage for the next one
/// once nothing is on its way any more: a switch that fell through.
const LANDING: f64 = 1.5;

/// What the sideways gesture is, read by the stage and the drawer. Where
/// the finger has them moves through live values instead
/// ([`super::follow::Follow`]), so the view reads only what changes less
/// often than a move: that a finger pages or pulls, where a lift goes,
/// and whether it would commit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Swipe {
    /// The terminal's sideways offset while paging; 0 at rest. The view
    /// draws [`super::follow::Follow::page`] instead.
    pub page: f32,
    /// A finger is on the page offset: it follows that, not a spring.
    pub paging: bool,
    /// Where lifting the paging finger goes.
    pub beside: Option<Beside>,
    /// The finger is past the commit point: lifting now goes there.
    pub lit: bool,
    /// How far the drawer is pulled in while the finger holds it.
    pub pull: Option<f32>,
    /// Which way the last committed page went: the incoming session
    /// slides in from the opposite side. -1 forward, 1 back.
    pub arrival: Option<f32>,
    /// The page paged away from ([`Desk::page_key`]), parked off the stage
    /// until the next one shows, and when: a switch that never lands brings
    /// it back.
    pub leaving: Option<(String, f64)>,
    /// A switch to another terminal on its way: what the stage shows
    /// while the old one is kept off it.
    pub switch: Switch,
}

/// Where a sideways drag goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Beside {
    /// Another tab of this session.
    Tab(TabAt),
    /// Past this session's last or first tab, the next session over.
    Session(SessionAt),
}

/// A tab, as the server names it: 1.x by its place among the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabAt {
    Index(usize),
    #[cfg(feature = "line2")]
    Key(phux_core::block::TabKey),
}

/// A session, as the server names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionAt {
    Name(String),
    #[cfg(feature = "line2")]
    Key(phux_core::SessionKey),
}

impl Beside {
    /// The share of the stage a slow drag crosses to commit.
    const fn commit(&self) -> f32 {
        match self {
            Self::Tab(_) => PAGE_COMMIT,
            Self::Session(_) => SESSION_COMMIT,
        }
    }
}

/// Travel along one axis and its speed: a least-squares fit over the last
/// 100 ms of samples, each at its own touch's time ([`Desk::touch_time`]),
/// as a phone's own scroll views and pagers estimate a lift. The same
/// flick then commits and coasts alike however frames happened to land.
#[derive(Debug, Clone)]
pub(crate) struct Across {
    dx: f32,
    /// The fit, and when its newest sample was taken.
    tracker: VelocityTracker<f32>,
    sampled: f64,
    /// Past the commit point, so the detent ticks once per crossing.
    past: bool,
}

impl Across {
    /// A finger landing at `time`: no travel yet, itself a sample.
    pub(super) fn new(time: f64) -> Self {
        let mut tracker = VelocityTracker::new();
        tracker.add(time, 0.0);
        Self {
            dx: 0.0,
            tracker,
            sampled: time,
            past: false,
        }
    }

    /// Whether a move to `dx` leaves the finger where it was. Rune lifts a
    /// finger as one last move to where it lifted, then the release, in
    /// one frame, and lands a drag's moves at once; a move that goes
    /// nowhere must leave that frame to the release, which hands the page
    /// to its spring.
    #[expect(
        clippy::float_cmp,
        reason = "the same reported point, not a computed one"
    )]
    pub(super) fn still(&self, dx: f32) -> bool {
        dx == self.dx
    }

    /// The finger at `dx` at `time`. Moves one frame delivers together may
    /// share a time: each still counts toward the fit, and distance always
    /// follows the last.
    pub(super) fn sample(&mut self, dx: f32, time: f64) {
        self.tracker.add(time, dx);
        self.sampled = self.sampled.max(time);
        self.dx = dx;
    }

    /// The lift's speed along the drag, points a second, at `time` on the
    /// samples' clock. A finger that rested has none left to throw with,
    /// whatever the roll-off of its lift adds: the fit stops at a 40 ms
    /// gap between samples, and nothing is thrown [`SETTLE`] after the
    /// last.
    pub(super) fn velocity(&self, time: f64) -> f32 {
        if time - self.sampled > SETTLE {
            0.0
        } else {
            self.tracker.velocity()
        }
    }

    /// A slow drag past `fraction` of `w`, or a flick along it at least
    /// `flick_min` points long, lifted at `time`.
    pub(super) fn commits(
        &self,
        dx: f32,
        w: f32,
        fraction: f32,
        flick_min: f32,
        time: f64,
    ) -> bool {
        let v = self.velocity(time);
        let flicked = v.abs() >= FLICK && v.signum() == dx.signum() && dx.abs() >= flick_min;
        // A flick back against the drag cancels it, however far it went.
        let reversed = v.abs() >= FLICK && v.signum() != dx.signum();
        flicked || (dx.abs() >= w * fraction && !reversed)
    }
}

/// Past the end, the page gives less and less: a system scroll view's
/// rubber band, `(1 − 1 / (x·c / w + 1)) · w`.
pub(super) fn rubber(dx: f32, w: f32) -> f32 {
    const C: f32 = 0.55;
    dx.signum() * (1.0 - 1.0 / (dx.abs() * C / w + 1.0)) * w
}

/// A finger moving left pages forward.
fn step_of(dx: f32) -> isize {
    if dx < 0.0 { 1 } else { -1 }
}

impl super::Phone {
    /// The way across of the finger on the terminal.
    fn finger(&mut self) -> Option<&mut Across> {
        #[cfg(feature = "line2")]
        if self.two().is_some_and(|on| on.aside.is_none()) {
            return self.two_mut()?.across();
        }
        self.touch.as_mut().map(|touch| &mut touch.across)
    }
}

impl Desk {
    pub(super) fn stage_w(&self) -> f32 {
        self.phone
            .as_ref()
            .map(|phone| phone.stage[0])
            .filter(|w| *w > 1.0)
            .unwrap_or(FALLBACK_W)
    }

    /// The session `step` places from the one the phone is in (the bar's:
    /// one on its way counts) in the sidebar's order, without wrapping: a
    /// swipe stops at either end.
    pub fn session_beside(&self, step: isize) -> Option<String> {
        let current = self.phone_current_session()?;
        let names = self.ordered_sessions();
        let at = names.iter().position(|s| s.name == current)?;
        let next = at.checked_add_signed(step)?;
        names.get(next).map(|s| s.name.clone())
    }

    /// A finger is pulling the Sessions drawer in from the left edge.
    pub fn phone_pulling(&self) -> bool {
        self.phone
            .as_ref()
            .is_some_and(|phone| phone.swipe.pull.is_some())
    }

    /// The tab `step` places from the active one in this session.
    fn tab_beside(&self, step: isize) -> Option<usize> {
        let tabs = &self.connection.tabs.list;
        let at = tabs.iter().position(|t| t.active)?;
        let next = at.checked_add_signed(step)?;
        (next < tabs.len()).then_some(next)
    }

    /// Where a sideways drag of `dx` would page to: the tab beside, else
    /// the session beside.
    pub fn page_target(&self, dx: f32) -> Option<Beside> {
        if dx == 0.0 {
            return None;
        }
        let step = step_of(dx);
        #[cfg(feature = "line2")]
        if let Some(two) = self.two() {
            return two.beside(step);
        }
        let tab = self.tab_beside(step).map(TabAt::Index);
        let session = || self.session_beside(step).map(SessionAt::Name);
        (tab.map(Beside::Tab)).or_else(|| session().map(Beside::Session))
    }

    /// The tab beside, else the session beside, as a sideways swipe pages
    /// them, moving `forward` as a finger moving left does: only on the
    /// terminal, with no page over it. For a reader's three-finger swipe.
    pub(crate) fn page_beside(&mut self, forward: bool) -> bool {
        if self.phone.is_none() || self.modal().is_some() {
            return false;
        }
        let Some(next) = self.page_target(if forward { -1.0 } else { 1.0 }) else {
            return false;
        };
        self.go_beside(&next);
        true
    }

    fn go_beside(&mut self, next: &Beside) {
        #[cfg(feature = "line2")]
        if self.go_beside_on_two(next) {
            return;
        }
        match next {
            Beside::Tab(TabAt::Index(at)) => self.select_tab(*at),
            Beside::Session(SessionAt::Name(name)) => self.show_session(name),
            #[cfg(feature = "line2")]
            _ => {}
        }
    }

    /// What a person calls where a sideways drag goes.
    pub(crate) fn beside_name(&self, next: &Beside) -> Option<String> {
        #[cfg(feature = "line2")]
        if let Some(two) = self.two() {
            return two.beside_name(next);
        }
        match next {
            Beside::Tab(TabAt::Index(at)) => {
                let tab = self.connection.tabs.list.get(*at)?;
                Some(self.tab_label(tab))
            }
            Beside::Session(SessionAt::Name(name)) => Some(name.clone()),
            #[cfg(feature = "line2")]
            _ => None,
        }
    }

    /// What the stage's page is: the session and tab of the terminal it
    /// shows, so a page to either slides the old one off as the new one
    /// comes in. It follows what is drawn, not what was chosen: a session
    /// is selected the moment it is asked for, while its terminal is still
    /// on its way, and the page must not take its name before its grid.
    pub fn page_key(&self) -> String {
        #[cfg(feature = "line2")]
        if let Some(two) = self.two() {
            return format!("two-{}", two.page());
        }
        let shown = self.shown_resource();
        let session = shown
            .and_then(|id| self.session_of_terminal(id))
            .or_else(|| self.selected_session_name())
            .unwrap_or_default();
        let tabs = &self.connection.tabs;
        // The drawn terminal's own tab, among its session's: `list` is the
        // selected session's, which a switch selects before its terminal
        // shows. Not found, it has none, rather than another's active one.
        let tab = shown.map_or_else(
            || tabs.list.iter().find(|t| t.active),
            |id| {
                (self.connection.topology.as_ref())
                    .and_then(|t| t.pane(id))
                    .and_then(|pane| tabs.by_session.get(&pane.session_id))
                    .into_iter()
                    .flatten()
                    .chain(&tabs.list)
                    .find(|t| t.resources.contains(id))
            },
        );
        let tab: String = tab.map_or_else(String::new, |tab| crate::num::hex(&tab.id));
        format!("{session}/{tab}")
    }

    /// The finger's sideways travel since it landed, paging. True when the
    /// view must run: the page started following a finger, or where a
    /// lift goes (or whether it would) changed. Otherwise only live values
    /// moved.
    pub(super) fn page_move(&mut self, dx: f32, tx: &mut rune::Tx) -> bool {
        // A stand-in on the stage owns the gesture until its switch settles:
        // a drag that slipped in before the terminal went inert must not
        // uncover the old page or drop the switch it is waiting on.
        if self.switch_covers() {
            return false;
        }
        let w = self.stage_w();
        let next = self.page_target(dx);
        let shown = match &next {
            Some(Beside::Tab(_)) => dx.clamp(-w, w),
            Some(Beside::Session(_)) => (dx * SESSION_GIVE).clamp(-w, w),
            None => rubber(dx, w),
        };
        let commit = next.as_ref().map(Beside::commit);
        let share = commit.map_or(0.0, |commit| dx.abs() / (w * commit));
        let past = share >= 1.0;
        let detent = match next {
            Some(Beside::Session(_)) => Feedback::Threshold,
            _ => Feedback::Detent,
        };
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        // A previous page's arrival ends with this drag: snapping to the
        // new finger must not leave its arrival pending, or the next poll
        // would pull the page home under the finger.
        phone.follow.settle_page();
        let swipe = &mut phone.swipe;
        let parked = swipe.leaving.is_some() || swipe.arrival.is_some();
        let reshaped = !swipe.paging || parked || swipe.beside != next || swipe.lit != past;
        swipe.page = shown;
        swipe.paging = true;
        swipe.beside = next;
        swipe.lit = past;
        swipe.arrival = None;
        swipe.leaving = None;
        phone.follow.page_at(shown, w, share);
        if let Some(across) = phone.finger()
            && tick(&mut across.past, past)
        {
            self.phone_feedback(detent, tx);
        }
        reshaped
    }

    /// The finger's sideways travel from the edge, pulling the drawer.
    /// True when the view must run: the drawer just mounted.
    pub(super) fn pull_move(&mut self, dx: f32, tx: &mut rune::Tx) -> bool {
        let w = self.stage_w();
        let pulled = dx.clamp(0.0, w);
        let past = pulled >= w * PULL_COMMIT;
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        let mounting = phone.swipe.pull.is_none();
        phone.swipe.pull = Some(pulled);
        phone.follow.pull_at(pulled / w);
        if let Some(across) = phone.finger()
            && tick(&mut across.past, past)
        {
            self.phone_feedback(Feedback::Detent, tx);
        }
        mounting
    }

    /// Lift while paging at `time`: on to the neighbour, or back where it
    /// was, either way at the finger's speed. A flick into another session
    /// must still have crossed a tab's worth.
    pub(super) fn page_release(&mut self, across: &Across, time: f64) {
        // A drag that never paged (it arrived under a stand-in), or that
        // finds a stand-in over the stage, leaves that switch untouched.
        let paging =
            self.phone.as_ref().is_some_and(|phone| phone.swipe.paging) && !self.switch_covers();
        if !paging {
            self.end_swipe();
            return;
        }
        let dx = across.dx;
        let w = self.stage_w();
        let next = self.page_target(dx).filter(|next| {
            let flick_min = match next {
                Beside::Tab(_) => FLICK_MIN,
                Beside::Session(_) => w * PAGE_COMMIT,
            };
            across.commits(dx, w, next.commit(), flick_min, time)
        });
        let speed = across.velocity(time);
        let shown = self.phone.as_ref().map_or(0.0, |phone| phone.swipe.page);
        self.end_swipe();
        let Some(next) = next else {
            if let Some(phone) = self.phone.as_mut() {
                phone.follow.page_home(speed);
            }
            return;
        };
        let leaving = self.page_key();
        self.go_beside(&next);
        // Its size goes out right behind its subscription.
        if let Some(client) = self.connection.client.clone() {
            self.fit_wanted_pane(&client);
        }
        // A tab already here shows at once, so the next page comes in
        // beside the one going; a terminal still on its way from the server
        // waits, the page parked off the stage and where it goes in its place.
        let landed = self.page_key() != leaving && !self.switch_pending();
        let clock = self.clock;
        let covered = if landed { None } else { self.covering(clock) };
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let way = dx.signum();
        phone.follow.settle_page();
        phone.swipe.arrival = Some(way);
        phone.swipe.leaving = (!landed).then_some((leaving, clock));
        phone.swipe.switch.covered = covered;
        let beside = landed.then_some(shown - way * w);
        phone.follow.page_away(way * w, speed, beside);
    }

    /// A paged-away page still shown after [`LANDING`] did not switch:
    /// bring it back rather than leave the stage empty. One that switched
    /// lets the next page land on its own values. While its terminal is on
    /// its way, standing in, the page waits for it, up to the switch's
    /// own bound (`switch::GIVE_UP`).
    pub(in crate::desk) fn land_swipe(&mut self, tx: &mut rune::Tx) -> bool {
        let clock = self.clock;
        let selected = Some(self.page_key());
        let pending = self.switch_pending();
        let unsettled = self.switch_unsettled();
        let picked = self.settle_pick(pending, tx);
        let switched = self.settle_switch(unsettled, tx) | picked;
        let Some(phone) = self.phone.as_mut() else {
            return switched;
        };
        let settled = phone.follow.settle_page() | switched;
        // Still on its way, and still standing in: the page waits.
        let waiting = pending && phone.swipe.switch.covered.is_some();
        let Some((name, since)) = &phone.swipe.leaving else {
            return settled;
        };
        if selected.as_ref() != Some(name) && !pending {
            // Where it went stood on the stage meanwhile: the page fades
            // in over it where it is, rather than sliding in again.
            phone.swipe.leaving = None;
            phone.swipe.arrival = None;
            phone.follow.page_landed();
            true
        } else if clock - since >= LANDING && !waiting {
            phone.swipe.leaving = None;
            phone.swipe.arrival = None;
            phone.follow.page_home(0.0);
            true
        } else {
            // While the terminal is on its way, its frame or the switch's
            // bound wakes the poll.
            if !waiting {
                tx.wake_after(std::time::Duration::from_secs_f64(
                    (LANDING - (clock - since)).max(0.0),
                ));
            }
            settled
        }
    }

    /// Lift while pulling at `time`: the drawer opens, or slides back out,
    /// either way at the finger's speed.
    pub(super) fn pull_release(&mut self, across: &Across, time: f64) {
        let w = self.stage_w();
        let open = across.commits(across.dx, w, PULL_COMMIT, FLICK_MIN, time) && across.dx > 0.0;
        let speed = across.velocity(time) / w;
        if let Some(phone) = self.phone.as_mut() {
            phone.follow.pull_lifted(open, speed);
        }
        self.end_swipe();
        if open {
            self.open_phone_sessions();
        }
    }

    /// Let the page spring home and the drawer go.
    pub(in crate::desk) fn settle_swipe(&mut self) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        if phone.swipe.paging {
            phone.follow.page_home(0.0);
        }
        if phone.swipe.pull.is_some() {
            phone.follow.pull_lifted(false, 0.0);
        }
        self.end_swipe();
    }

    /// No finger on the page or the drawer any more.
    fn end_swipe(&mut self) {
        if let Some(phone) = self.phone.as_mut() {
            let swipe = &mut phone.swipe;
            swipe.page = 0.0;
            swipe.paging = false;
            swipe.beside = None;
            swipe.lit = false;
            swipe.pull = None;
        }
    }
}

/// Whether the drag just crossed into committing, not back out: when its
/// detent plays.
pub(super) const fn tick(past: &mut bool, now: bool) -> bool {
    let crossed = now && !*past;
    *past = now;
    crossed
}

mod switch;
#[cfg(test)]
pub(crate) use switch::{CUE, GIVE_UP};
pub(crate) use switch::{Covered, PICK_HOLD, Switch};

#[cfg(test)]
mod tests;
