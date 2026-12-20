//! What the stage shows while the window has no picture of its own, and how
//! it goes from one to the next. A wait that ends between two frames is
//! never seen: for the first moment only the ground shows. Past it the
//! wait fades in, then says more as it lasts, its title never moving, and
//! offers a way out only once a person would want one. The first picture
//! fades in over the ground as the wait fades out over it, and a picture
//! held across a new connection dims until the new one's own arrives.
//!
//! Every step lands on the window's own clock (`ui::motion::Fade`): these
//! changes arrive from a poll, which a new connection's never animates.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use phux_protocol::ids::ResourceId;
use rune::{Live, Tx};

use super::{Banner, Desk, Standing};
use crate::ui::motion::Fade;

/// How long the window waits before saying it is waiting: launch, a dial
/// and a first picture usually finish sooner, and then nothing shows.
const SHOW_AFTER: f64 = 0.25;
/// The same for a window's first picture, which waits on the dial and the
/// whole inventory too: a launch that lands then shows it whole, with no
/// word about waiting a moment before.
const FIRST_SHOW_AFTER: f64 = 0.5;
/// When a wait on this computer says it is taking longer than usual.
const SLOW_HERE: f64 = 3.0;
/// The same on another machine, whose network is slower to begin with.
const SLOW_THERE: f64 = 5.0;
/// When a wait offers a way out: a retry and the other hosts.
const OFFER_AFTER: f64 = 8.0;
/// How long a pane's own wait stays once it shows, so it never blinks.
const PANE_WAIT_LEAST: f64 = 0.3;
/// How long a fade stays drawn: past every token's exit spring.
pub(super) const FADING: f64 = 0.3;
/// What a picture held from the last connection dims to.
const HELD: f32 = 0.55;
/// What a picture the connection has stopped updating dims to: the same
/// as the controls that need its server (`Desk::offline`).
const STALE: f32 = crate::ui::tokens::OFFLINE_OPACITY;

/// How far a wait with nothing to show has come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WaitStep {
    /// Too soon to say anything: the ground alone.
    #[default]
    Quiet,
    /// What the window is doing.
    Shown,
    /// That it is taking longer than usual.
    Slow,
    /// What can be done about it.
    Offer,
}

impl WaitStep {
    fn after(elapsed: f64, remote: bool, show_after: f64) -> (Self, Option<f64>) {
        let slow = if remote { SLOW_THERE } else { SLOW_HERE };
        if elapsed >= OFFER_AFTER {
            (Self::Offer, None)
        } else if elapsed >= slow {
            (Self::Slow, Some(OFFER_AFTER))
        } else if elapsed >= show_after {
            (Self::Shown, Some(slow))
        } else {
            (Self::Quiet, Some(show_after))
        }
    }
}

/// The window's stage across connections.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent stage flags (awaiting, visible, dirty, hidden), not one state"
)]
pub(crate) struct Stage {
    /// When (app clock) the window began waiting for a picture.
    since: Option<f64>,
    /// The window had no picture at its last look.
    awaiting: bool,
    pub(crate) step: WaitStep,
    /// The step the wait was first drawn at: it fades in whole there.
    pub(crate) first: WaitStep,
    /// The wait is on the stage (not a dead end's, not under a held picture).
    pub(crate) visible: bool,
    /// When (app clock) the window first drew a picture of its own.
    opened: Option<f64>,
    /// What the latest step brings, fading in.
    pub(crate) fade: Fade,
    /// The wait fading out over the first picture, until then.
    pub(crate) leaving: Option<(f64, WaitStep, Fade)>,
    /// The first picture fading in over the ground, until then.
    pub(crate) reveal: Option<(f64, Fade)>,
    /// The ground a desktop's stage stands on while it has no layout:
    /// fading in, or out until the time given.
    pub(crate) ground: Option<(Option<f64>, Fade)>,
    /// The banner as last drawn, and its entrance.
    pub(crate) banner: Option<Banner>,
    pub(crate) banner_fade: Fade,
    /// Where the banner's top sits, in window points, when the cursor was
    /// in its pane's top third as it came: just under the cursor's row,
    /// where the one under the title bar would cover it.
    pub(crate) banner_low: Option<f32>,
    /// A banner fading out, until then.
    pub(crate) banner_leaving: Option<(f64, Banner, Fade)>,
    /// The panes' opacity: full, or dimmed while they can't update.
    pub(crate) picture: Live<f32>,
    /// The last connection's picture, until this one's own arrives.
    pub(crate) held: Option<super::Held>,
    /// The last screens of panes drawn lately, for after a replacement.
    pub(crate) seen: super::held::Seen,
    /// This connection's panes on their way to their first frame.
    pub(crate) panes: PaneFades,
    /// Changed since the poll last said so.
    pub(super) dirty: bool,
    /// The window opened hidden: it comes on screen once it has more than
    /// its ground to show, its first picture or the wait saying so.
    pub(crate) hidden: bool,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            since: None,
            awaiting: false,
            step: WaitStep::Quiet,
            first: WaitStep::Quiet,
            visible: false,
            opened: None,
            fade: Fade::appear(),
            leaving: None,
            reveal: None,
            // A window opens on its ground: nothing fades in under it.
            ground: Some((None, Fade::landed())),
            banner: None,
            banner_fade: Fade::appear(),
            banner_low: None,
            banner_leaving: None,
            picture: Live::new(1.0),
            held: None,
            seen: super::held::Seen::default(),
            panes: PaneFades::default(),
            dirty: false,
            hidden: false,
        }
    }
}

/// One connection's panes on their way to their first frame.
#[derive(Debug, Default)]
pub(crate) struct PaneFades {
    /// Drawn on the ground alone at the last look.
    bare: HashSet<ResourceId>,
    /// A pane's own wait, since it showed.
    pub(crate) waits: HashMap<ResourceId, (f64, Fade)>,
    /// A first frame fading in over the ground, until then.
    pub(crate) reveals: HashMap<ResourceId, (f64, Fade)>,
}

/// Whether `standing` is a wait that ends on its own.
pub(crate) const fn waits(standing: &Standing) -> bool {
    matches!(
        standing,
        Standing::Starting | Standing::Opening | Standing::Connecting(_)
    )
}

impl Desk {
    /// Once a poll: the wait's step, the first picture's arrival, a pane's
    /// own wait, a held picture's release and the banner's coming and
    /// going. True when the stage changed.
    pub(in crate::desk) fn tend_stage(&mut self, tx: &mut Tx) -> bool {
        let now = self.clock;
        let was_holding = self.holding().is_some();
        let mut changed = self.settle_held();
        changed |= self.tend_ground(now, tx);
        changed |= self.tend_panes(now, tx);
        changed |= self.tend_wait(now, was_holding, tx);
        changed |= self.tend_banner(now, tx);
        changed |= self.expire_fades(now, tx);
        let level = if self.holding().is_some() {
            HELD
        } else if self.link.stage.held.is_some() {
            // Going: it fades out as the plain stage comes.
            0.0
        } else if self.link.stage.banner.is_some() {
            STALE
        } else {
            1.0
        };
        self.link.stage.picture.set(level);
        self.link.stage.dirty |= changed;
        if self.link.stage.hidden && !self.holds_rows() {
            self.link.stage.hidden = false;
            // What it shows is there as it comes on screen: nothing fades in.
            self.link.stage.fade = Fade::landed();
            if let Some(window) = &self.machines.window {
                window.open();
            }
        }
        changed
    }

    /// The app's clock, as the last poll set it.
    #[cfg(test)]
    pub(crate) const fn app_clock(&self) -> f64 {
        self.clock
    }

    /// The terminal ids the stage lays out, in order.
    pub(crate) fn stage_leaves(&self) -> Vec<ResourceId> {
        (self.connection.layout.as_ref()).map_or_else(Vec::new, phux_client_core::layout::leaves)
    }

    /// Whether `id` shows a grid: its first frame is here.
    fn framed(&self, id: &ResourceId) -> bool {
        let client = self.connection.client.as_ref();
        self.view_of(id)
            .and_then(|view| client?.view_generation(view))
            .is_some_and(|generation| generation > 0)
    }

    /// The window has nothing of its own to show: no pane of the stage has
    /// a picture yet, or one held from the last connection stands in.
    fn awaiting_picture(&self) -> bool {
        if self.holding().is_some() {
            return true;
        }
        if self.phone.is_some() {
            // A document (a timeline included) is drawn without a terminal
            // view, so it is a picture as soon as it is shown. Parked on
            // Sessions, the phone waits on no picture.
            return !self.phone_parked()
                && self.connection.shown.as_ref().is_none_or(|shown| {
                    !self.is_document(&shown.resource) && !self.framed(&shown.resource)
                });
        }
        !self
            .stage_leaves()
            .iter()
            .any(|id| self.is_document(id) || self.framed(id))
    }

    fn tend_wait(&mut self, now: f64, was_holding: bool, tx: &mut Tx) -> bool {
        let awaiting = self.awaiting_picture();
        let standing = self.standing();
        let pending = awaiting && (self.holding().is_some() || waits(&standing));
        let remote = self.machines.current.is_some() || self.native.is_some();
        let was_awaiting = std::mem::replace(&mut self.link.stage.awaiting, awaiting);
        let stage = &mut self.link.stage;
        let was_visible = stage.visible;
        let before = stage.step;
        if pending {
            let since = *stage.since.get_or_insert(now);
            let show_after = if stage.opened.is_some() {
                SHOW_AFTER
            } else {
                FIRST_SHOW_AFTER
            };
            let (step, next) = WaitStep::after(now - since, remote, show_after);
            if let Some(next) = next {
                tx.wake_after(Duration::from_secs_f64((since + next - now).max(0.0)));
            }
            stage.step = step;
        } else {
            stage.since = None;
            stage.step = WaitStep::Quiet;
        }
        let held = self.holding().is_some();
        let stage = &mut self.link.stage;
        // Never over a held picture, nor while it fades out: one message
        // at a time, the banner's until the picture has gone.
        let covered = stage.held.is_some();
        stage.visible = pending && !covered && waits(&standing) && stage.step > WaitStep::Quiet;
        if stage.step != before {
            stage.fade = Fade::appear();
        }
        if stage.visible && !was_visible {
            stage.first = stage.step;
            stage.leaving = None;
        }
        let arrived = was_awaiting && !awaiting;
        if was_visible && !stage.visible && arrived {
            stage.leaving = Some((now + FADING, before, Fade::vanish()));
        }
        // A held picture the new one replaces brightens instead (`picture`).
        // A window's first picture after a quiet wait lands whole, as its
        // rows do: nothing about it was said, so nothing fades.
        if arrived && !held && !was_holding {
            if was_visible || stage.opened.is_some() {
                stage.reveal = Some((now + FADING, Fade::appear()));
            }
            // The whole stage fades in or lands: no pane fades inside it.
            self.link.stage.panes.reveals.clear();
        }
        if arrived {
            self.link.stage.opened.get_or_insert(now);
        }
        let stage = &self.link.stage;
        let changed = stage.step != before || stage.visible != was_visible || arrived;
        if stage.leaving.is_some() || stage.reveal.is_some() {
            tx.wake_after(Duration::from_secs_f64(FADING));
        }
        changed
    }

    /// The window's first picture is due and its wait still says nothing:
    /// the sidebar holds its rows, so they land with the picture.
    pub(crate) fn holds_rows(&self) -> bool {
        let stage = &self.link.stage;
        self.phone.is_none()
            && stage.opened.is_none()
            && stage.since.is_some()
            && stage.step == WaitStep::Quiet
            && self.holding().is_none()
    }

    /// A desktop without a layout stands on the ground: it fades in when
    /// the layout goes and out when one comes, never cut under a picture.
    fn tend_ground(&mut self, now: f64, tx: &mut Tx) -> bool {
        // Under a held picture it stays as it was: the picture is dimmed,
        // and a ground coming or going would show through it.
        if self.holding().is_some() {
            return false;
        }
        let want = self.phone.is_none() && self.connection.layout.is_none();
        let ground = &mut self.link.stage.ground;
        let drawn = matches!(ground, Some((None, _)));
        if want == drawn {
            return false;
        }
        *ground = if want {
            Some((None, Fade::appear()))
        } else {
            tx.wake_after(Duration::from_secs_f64(FADING));
            Some((Some(now + FADING), Fade::vanish()))
        };
        true
    }

    /// Each pane's own wait and first frame: a wait shown stays a moment,
    /// and a grid that arrives where the ground showed fades in over it.
    fn tend_panes(&mut self, now: f64, tx: &mut Tx) -> bool {
        // The new host's panes wait unseen under the last one's picture:
        // none shows a wait, nor fades in, as that picture gives way.
        if self.held_switch().is_some() {
            return false;
        }
        let leaves = self.stage_leaves();
        let mut changed = false;
        for id in &leaves {
            if self.is_document(id) {
                continue;
            }
            let framed = self.framed(id) || self.held_frame(id).is_some();
            let quiet = self.link.stage.visible;
            let shows_wait = !framed && !quiet && self.opening_visible(id);
            let fades = &mut self.link.stage.panes;
            if shows_wait && !fades.waits.contains_key(id) {
                fades.waits.insert(id.clone(), (now, Fade::appear()));
                changed = true;
            }
            let fades = &mut self.link.stage.panes;
            let holding = fades
                .waits
                .get(id)
                .map(|(at, _)| at + PANE_WAIT_LEAST - now)
                .filter(|left| *left > 0.0);
            if let Some(left) = holding.filter(|_| framed) {
                tx.wake_after(Duration::from_secs_f64(left));
                continue;
            }
            if framed {
                let waited = fades.waits.remove(id).is_some();
                if fades.bare.remove(id) || waited {
                    fades
                        .reveals
                        .insert(id.clone(), (now + FADING, Fade::appear()));
                    tx.wake_after(Duration::from_secs_f64(FADING));
                    changed = true;
                }
            } else {
                fades.bare.insert(id.clone());
            }
        }
        let fades = &mut self.link.stage.panes;
        fades.bare.retain(|id| leaves.contains(id));
        fades.waits.retain(|id, _| leaves.contains(id));
        changed
    }

    /// A pane whose wait showed a moment ago keeps it on the stage, even
    /// with its first frame here: a wait never blinks.
    pub(crate) fn pane_wait_holds(&self, id: &ResourceId) -> bool {
        (self.link.stage.panes.waits.get(id))
            .is_some_and(|(at, _)| self.clock < at + PANE_WAIT_LEAST)
    }

    fn tend_banner(&mut self, now: f64, tx: &mut Tx) -> bool {
        let banner = self.banner();
        let low = self.below_cursor();
        let stage = &mut self.link.stage;
        if banner == stage.banner {
            return false;
        }
        match (stage.banner.take(), &banner) {
            (None, Some(_)) => {
                stage.banner_fade = Fade::appear();
                stage.banner_low = low;
                stage.banner_leaving = None;
            }
            (Some(old), None) => {
                stage.banner_leaving = Some((now + FADING, old, Fade::vanish()));
                tx.wake_after(Duration::from_secs_f64(FADING));
            }
            // Its words change in place.
            _ => {}
        }
        stage.banner = banner;
        true
    }

    /// Just under the focused terminal's cursor, in window points, when
    /// the cursor is in its top third: its own frame, or the one held.
    fn below_cursor(&self) -> Option<f32> {
        if self.phone.is_some() {
            return None;
        }
        // Under a switch's held picture, the new host's focus isn't drawn.
        let keyboard = self.keyboard().filter(|_| self.held_switch().is_none());
        let held = self.link.stage.held.as_ref();
        let own =
            keyboard.and_then(|(_, view)| self.connection.client.as_ref()?.acquire_view(view?));
        let focus = keyboard
            .map(|(id, _)| id)
            .or_else(|| held.map(|held| &held.focus))?;
        let frame = own.or_else(|| self.held_frame(focus))?;
        if !frame.cursor.visible || frame.cursor.row >= frame.rows / 3 {
            return None;
        }
        let origin = (self.connection.origins.get(focus).copied())
            .or_else(|| held.and_then(|held| held.origin))?;
        let rows = f32::from(frame.cursor.row.saturating_add(1));
        Some(origin[1] + rows * self.metrics().cell_h + phux_design::tokens::SPACE.s3)
    }

    fn expire_fades(&mut self, now: f64, tx: &mut Tx) -> bool {
        let done = |until: f64| until <= now;
        let stage = &mut self.link.stage;
        let mut changed = false;
        for ended in [
            stage.leaving.take_if(|(until, ..)| done(*until)).is_some(),
            stage.reveal.take_if(|(until, _)| done(*until)).is_some(),
            (stage.ground)
                .take_if(|(until, _)| until.is_some_and(done))
                .is_some(),
            (stage.banner_leaving)
                .take_if(|(until, ..)| done(*until))
                .is_some(),
        ] {
            changed |= ended;
        }
        let reveals = &mut self.link.stage.panes.reveals;
        let before = reveals.len();
        reveals.retain(|_, (until, _)| !done(*until));
        changed |= reveals.len() != before;
        if let Some(next) = self.next_fade_end() {
            tx.wake_after(Duration::from_secs_f64((next - now).max(0.0)));
        }
        changed
    }

    fn next_fade_end(&self) -> Option<f64> {
        let stage = &self.link.stage;
        let ends = [
            stage.leaving.as_ref().map(|(until, ..)| *until),
            stage.reveal.as_ref().map(|(until, _)| *until),
            stage.banner_leaving.as_ref().map(|(until, ..)| *until),
            stage.ground.as_ref().and_then(|(until, _)| *until),
            self.link.stage.held.as_ref().and_then(|held| held.leaving),
        ];
        let panes = self
            .link
            .stage
            .panes
            .reveals
            .values()
            .map(|(until, _)| *until);
        ends.into_iter().flatten().chain(panes).reduce(f64::min)
    }
}
