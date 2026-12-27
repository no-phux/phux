//! Browse sessions without attaching or sending any input. The previewed
//! session shows as its terminal looks: the live grid for the one on
//! screen, else its last picture (`previews.rs`) while a read-only
//! snapshot refreshes it. Choosing the card commits navigation.
use phux_client_runtime::control::SessionDescriptor;
use rune::{Drag, Key, Live, Phase, Tx};

use super::super::Desk;
use super::haptics::Feedback;
use super::navigation::Page;
use super::previews::PreviewKey;
use super::swipe::{Across, FLICK_MIN, PAGE_COMMIT, rubber, tick};

#[derive(Clone, Debug)]
pub(crate) struct Switcher {
    sessions: Vec<Pick>,
    index: usize,
    namespace: u64,
    epoch: u64,
    /// The previewed session's read failed: there is no picture to wait for.
    pub(crate) unread: bool,
    pub(crate) caption: String,
    pub(crate) slide: Slide,
}

#[cfg(test)]
impl Switcher {
    /// Whether it lists the sessions as connection `epoch` has them.
    pub(crate) const fn epoch_is(&self, epoch: u64) -> bool {
        self.epoch == epoch
    }
}

/// Where a finger has the previewed card.
#[derive(Clone)]
pub(crate) struct Slide {
    /// The card's sideways shift: zero at rest.
    pub(crate) shift: Live<[f32; 2]>,
    finger: Option<Finger>,
    /// A paged card is drawn beside the stage, to settle at the speed
    /// (points a second) the finger let it go at, in the first frame after
    /// the one (its clock) that paged it, so it is seen beside first.
    arriving: Option<(f32, f64)>,
}

impl Default for Slide {
    fn default() -> Self {
        Self {
            shift: Live::new([0.0; 2]),
            finger: None,
            arriving: None,
        }
    }
}

impl Slide {
    /// The next card is drawn `at` beside the stage, on a value of its own
    /// (the card it replaces leaves from where it is, on the old one), and
    /// settles from there at `speed` points a second in a frame after the
    /// one at `clock`.
    fn beside(&mut self, at: f32, speed: f32, clock: f64) {
        self.shift = Live::new([at, 0.0]);
        self.arriving = Some((speed, clock));
    }
}

impl std::fmt::Debug for Slide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slide")
            .field("shift", &self.shift.get())
            .field("finger", &self.finger)
            .finish_non_exhaustive()
    }
}

/// The card under a finger: the stage it pages across, when the step
/// happened ([`Desk::touch_time`]), and which of how many sessions it
/// previews.
#[derive(Debug, Clone, Copy)]
struct Card {
    w: f32,
    clock: f64,
    /// The frame's clock the handler runs on.
    frame: f64,
    index: usize,
    len: usize,
}

impl Card {
    /// A session lies beyond the card the way `dx` pulls it.
    const fn beyond(self, dx: f32) -> bool {
        if dx < 0.0 {
            self.index + 1 < self.len
        } else {
            dx > 0.0 && self.index > 0
        }
    }

    /// A move: the card where the finger has it, or a rubber band's give
    /// where nothing lies beyond, ticking once as it crosses its point. A
    /// finger that went upright first is not the card's.
    fn follow(self, slide: &mut Slide, drag: &Drag) -> bool {
        let finger = slide.finger.get_or_insert_with(|| Finger {
            across: Across::new(self.clock),
            sideways: drag.dx.abs() > drag.dy.abs(),
            past: false,
        });
        if !finger.sideways {
            return false;
        }
        finger.across.sample(drag.dx, self.clock);
        let (dx, w) = (drag.dx, self.w);
        let shown = if self.beyond(dx) {
            dx.clamp(-w, w)
        } else {
            rubber(dx, w)
        };
        slide.shift.snap([shown, 0.0]);
        let past = self.beyond(dx) && dx.abs() >= w * PAGE_COMMIT;
        tick(&mut finger.past, past)
    }

    /// The lift: past its point or flicked, the step to page and whether
    /// it still owes its detent; else the card springs home.
    fn release(self, slide: &mut Slide, drag: &Drag) -> Option<(isize, bool)> {
        let mut finger = slide.finger.take().filter(|f| f.sideways)?;
        finger.across.sample(drag.dx, self.clock);
        let (dx, w) = (drag.dx, self.w);
        let pages = !drag.cancelled()
            && self.beyond(dx)
            && (finger.across).commits(dx, w, PAGE_COMMIT, FLICK_MIN, self.clock);
        // Either way the card carries on at the finger's speed.
        let speed = finger.across.velocity(self.clock);
        if !pages {
            slide.shift.set_with_velocity([0.0; 2], [speed, 0.0]);
            return None;
        }
        // The next card carries on the finger's way: it is drawn where the
        // old one would have had it beside, on the side that one left by,
        // and settles from there next frame.
        let step = if dx < 0.0 { 1 } else { -1 };
        slide.beside(dx + w * step as f32, speed, self.frame);
        // A flick short of the point has not ticked yet.
        Some((step, !finger.past))
    }
}

#[derive(Debug, Clone)]
struct Finger {
    across: Across,
    /// Its first movement was sideways: the card's to follow.
    sideways: bool,
    /// Past the commit point, so the detent ticks once per crossing.
    past: bool,
}

/// A session the switcher pages through: its live id, and what names it
/// across a reconnect.
#[derive(Debug, Clone)]
pub(super) struct Pick {
    pub(super) id: u32,
    pub(super) key: PreviewKey,
}

/// The session that the switcher is at, for its card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Previewed {
    pub(crate) id: u32,
    pub(crate) name: String,
}

impl Switcher {
    /// Where it is, its place and how many there are.
    #[cfg(feature = "line2")]
    pub(super) fn at(&self) -> Option<(&Pick, usize, usize)> {
        let pick = self.sessions.get(self.index)?;
        Some((pick, self.index, self.sessions.len()))
    }
}

impl Desk {
    pub(crate) fn open_phone_switcher(&mut self) {
        // The same admission as every phone destination: a higher modal keeps
        // the screen (and is refused before any switcher side effect), while a
        // focused writable prompt yields to the page.
        if !self.admit_phone_navigation() {
            return;
        }
        let sessions = self.switcher_picks();
        if sessions.is_empty() {
            self.open_phone_sessions();
            return;
        }
        let index = self.pick_here(&sessions).unwrap_or(0);
        // Where you are is kept as it looks now, for the way back to it.
        self.keep_current_preview();
        self.open_phone_navigation(Page::Switcher);
        let Some(phone) = &mut self.phone else { return };
        phone.switcher = Some(Switcher {
            sessions,
            index,
            namespace: self.connection.namespace(),
            epoch: self.connection.view_epoch,
            unread: false,
            caption: String::new(),
            slide: Slide::default(),
        });
        self.request_session_preview();
    }

    /// The place in `picks` of the session the phone is in.
    fn pick_here(&self, picks: &[Pick]) -> Option<usize> {
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.pick_on_two(picks);
        }
        let name = self.phone_current_session()?;
        let here = self.connection.topology.as_ref()?.session_named(&name)?.id;
        picks.iter().position(|pick| pick.id == here)
    }

    /// The sessions in the order Sessions lists them.
    fn switcher_picks(&self) -> Vec<Pick> {
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.picks_of_two();
        }
        let namespace = self.connection.namespace();
        (self.ordered_sessions().into_iter())
            .map(|session| Pick {
                id: session.id,
                key: PreviewKey::of(namespace, session),
            })
            .collect()
    }

    /// The previewed session, its place and how many there are. Across a
    /// reconnect its live id may name another session, so it is found by
    /// its key until the switcher has caught up (`follow_reconnect`).
    /// `None` only once it is gone.
    pub(crate) fn switcher_selection(&self) -> Option<(&SessionDescriptor, usize, usize)> {
        let page = self.phone.as_ref()?.switcher.as_ref()?;
        if page.namespace != self.connection.namespace() {
            return None;
        }
        let pick = page.sessions.get(page.index)?;
        let topology = self.connection.topology.as_ref()?;
        let session = if page.epoch == self.connection.view_epoch {
            topology.session(pick.id)
        } else {
            topology.sessions.iter().find(|s| pick.key.names(s))
        }?;
        Some((session, page.index, page.sessions.len()))
    }

    /// The same for the page, whichever protocol the computer speaks.
    pub(crate) fn previewed(&self) -> Option<(Previewed, usize, usize)> {
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.previewed_on_two();
        }
        let (session, index, len) = self.switcher_selection()?;
        let (id, name) = (session.id, session.name.clone());
        Some((Previewed { id, name }, index, len))
    }

    /// A reconnect (a phone's every resume) moved the view epoch on: the
    /// switcher lists the sessions as they are now, still on the one it
    /// previewed, and reads it again. True when it caught up.
    fn follow_reconnect(&mut self) -> bool {
        let epoch = self.connection.view_epoch;
        let namespace = self.connection.namespace();
        let Some(page) = self.phone.as_ref().and_then(|p| p.switcher.as_ref()) else {
            return false;
        };
        if page.epoch == epoch || page.namespace != namespace {
            return false;
        }
        let Some(previewed) = page.sessions.get(page.index).map(|p| p.key.clone()) else {
            return false;
        };
        let sessions = self.switcher_picks();
        // Gone, or not listed yet: the page says so until it is.
        let Some(index) = sessions.iter().position(|pick| pick.key == previewed) else {
            return false;
        };
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        // What the old connection was asked can no longer be answered.
        phone.previews.forget_asked();
        if let Some(page) = phone.switcher.as_mut() {
            page.sessions = sessions;
            page.index = index;
            page.epoch = epoch;
        }
        self.request_session_preview();
        true
    }

    /// The arrows and keys: a step with its detent. The card pages in from
    /// the side its session lies on, as a swipe pages it, to settle next
    /// frame; its caption comes with it.
    pub(crate) fn step_phone_switcher(&mut self, step: isize, tx: &mut Tx) {
        let (w, clock) = (self.stage_w(), tx.clock());
        if self.step_switcher(step, true, tx) {
            self.switcher_slide(|slide| slide.beside(w * step as f32, 0.0, clock));
            tx.wake_after(std::time::Duration::ZERO);
        }
    }

    /// Preview the session `step` places over, ticking a detent unless a
    /// swipe already ticked its own crossing. False at either end.
    fn step_switcher(&mut self, step: isize, detent: bool, tx: &mut Tx) -> bool {
        let Some((_, index, len)) = self.previewed() else {
            return false;
        };
        let Some(next) = index.checked_add_signed(step).filter(|next| *next < len) else {
            return false;
        };
        let Some(page) = self.phone.as_mut().and_then(|p| p.switcher.as_mut()) else {
            return false;
        };
        page.index = next;
        page.unread = false;
        if detent {
            tx.haptic(Feedback::Detent.haptic());
        }
        self.request_session_preview();
        true
    }

    /// Open the previewed session. The session being left is kept as it
    /// looks now and the target's picture stays the most recent, so the
    /// stage can stand it in; like a Sessions pick, the switcher stays up a
    /// moment for its terminal, then goes onto it or onto the session
    /// standing in for it, never back onto the old terminal.
    pub(crate) fn confirm_phone_switcher(&mut self) {
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.confirm_on_two();
        }
        let Some((session, ..)) = self.switcher_selection() else {
            return;
        };
        let name = session.name.clone();
        let key = self.preview_key(session);
        if self.phone_current_session().as_deref() == Some(name.as_str()) {
            return self.close_phone_navigation();
        }
        self.keep_current_preview();
        if let Some(phone) = self.phone.as_mut() {
            phone.previews.touch(&key);
        }
        self.show_session(&name);
        self.hold_page_for_switch();
    }

    /// A finger on the previewed card, as the terminal's sideways swipe
    /// takes one: the card follows it one to one (a live value, so a move
    /// runs no view), resists like a rubber band where there is no session
    /// beyond, ticks a detent at a third of the stage and pages there or
    /// on a flick. Let go short, it springs home. A drag that starts
    /// upright is the page's, not the card's.
    pub(crate) fn switcher_drag(&mut self, drag: &Drag, tx: &mut Tx) {
        let Some((_, index, len)) = self.previewed() else {
            return;
        };
        let card = Card {
            w: self.stage_w(),
            // The touch's own time, else the frame's clock a handler runs
            // on: what a flick is timed by.
            clock: self.touch_stamp(drag).unwrap_or_else(|| tx.clock()),
            frame: tx.clock(),
            index,
            len,
        };
        let paged = match drag.phase {
            Phase::Down => {
                self.switcher_slide(|slide| slide.finger = None);
                None
            }
            Phase::Move => {
                if self.switcher_slide(|slide| card.follow(slide, drag)) == Some(true) {
                    self.phone_feedback(Feedback::Detent, tx);
                }
                None
            }
            Phase::Up => self
                .switcher_slide(|slide| card.release(slide, drag))
                .flatten(),
        };
        let Some((step, detent)) = paged else {
            // Only live values changed: no view runs.
            tx.live_only();
            return;
        };
        tx.wake_after(std::time::Duration::ZERO);
        self.step_switcher(step, detent, tx);
    }

    /// Whether the previewed session is the one the phone is in.
    pub(crate) fn switcher_on_current(&self) -> bool {
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.is_at_session_of_two();
        }
        let selected = self.phone_current_session();
        self.switcher_selection()
            .is_some_and(|(session, ..)| selected.as_deref() == Some(session.name.as_str()))
    }

    /// `f` on the switcher's slide, if it is open.
    fn switcher_slide<T>(&mut self, f: impl FnOnce(&mut Slide) -> T) -> Option<T> {
        let page = self.phone.as_mut()?.switcher.as_mut()?;
        Some(f(&mut page.slide))
    }

    /// Once a poll: the switcher catches up with a reconnect, and a paged
    /// card drawn beside the stage settles into place, a frame after it was
    /// drawn there: a poll in the frame that paged it (which runs before
    /// that frame draws) waits for the next. True when the view must run
    /// again.
    pub(crate) fn settle_switcher(&mut self, tx: &mut Tx) -> bool {
        let rebuilt = self.follow_reconnect();
        let clock = tx.clock();
        let slide = self.phone.as_mut().and_then(|p| p.switcher.as_mut());
        let Some(slide) = slide.map(|page| &mut page.slide) else {
            return rebuilt;
        };
        match slide.arriving {
            Some((speed, paged)) if clock > paged => {
                slide.arriving = None;
                slide.shift.set_with_velocity([0.0; 2], [speed, 0.0]);
            }
            Some(_) => tx.wake_after(std::time::Duration::ZERO),
            None => {}
        }
        rebuilt
    }

    pub(super) fn switcher_key(&mut self, key: &Key, tx: &mut Tx) -> bool {
        match key {
            Key::Left => self.step_phone_switcher(-1, tx),
            Key::Right => self.step_phone_switcher(1, tx),
            Key::Enter => self.confirm_phone_switcher(),
            _ => return false,
        }
        true
    }
}
