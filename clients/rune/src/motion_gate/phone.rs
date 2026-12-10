//! The phone, as a thumb drives it: every page coming and going by its
//! control and by its swipe, a let-go short springing home, and the
//! terminal paging tabs, sessions and splits under a sideways drag, and
//! each of those thrown: a flick lifts at speed, which the page, the card
//! or the canvas carries on at rather than starting again. Each
//! touch goes through the native host's path (`mobile::touch`), one move a
//! frame at 120 Hz, as a finger on a phone's screen sends them.

use rune::TouchPhase::{Ended, Moved, Started};
use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell};
use crate::desk::Desk;

/// Why a page's holder may mount whole.
pub(super) const HOLDER: &str = "a page's holder (its modal frame, its scrim's frame) arrives as \
     nothing and leaves its entrance to the page in it (`ui/phone/motion.rs`, \
     `holding`); what mounts whole with it is its copy of the dock, where \
     the background's stands";

/// Why the dock may hand over in one frame.
pub(super) const DOCK: &str = "the background's dock hands over to the top modal's copy of it, \
     standing where it does with the same keys, in one frame \
     (`ui/phone.rs`, `dock`): nothing on screen changes";

/// Why Sessions' frost may read as ink under its list.
pub(super) const FROST_INK: &str = "Sessions comes up on frost: the terminal and its bar blur in \
     place under the list (`navigation/layer.rs`, `frost`), which the gate \
     reads as ink; the list trails the frost in and leaves ahead of it";

/// An iPhone's screen, in points.
pub(super) const PHONE: (f32, f32) = (393.0, 852.0);

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("phone/sessions-tap", sessions_tap),
        cell("phone/crowded-sessions-tap", crowded_sessions_tap),
        cell("phone/sessions-edge-swipe", sessions_edge_swipe),
        cell("phone/sessions-let-go-short", sessions_let_go_short),
        cell("phone/actions-tap", actions_tap),
        cell("phone/actions-swipe-down", actions_swipe_down),
        cell("phone/switcher-tap", switcher_tap),
        cell("phone/switcher-to-sessions", switcher_to_sessions),
        cell("phone/settings-levels", settings_levels),
        cell("phone/settings-edge-back", settings_edge_back),
        cell("phone/inbox-tap", inbox_tap),
        cell("phone/inbox-answered", inbox_answered),
        cell("phone/palette-swipe-down", palette_swipe_down),
        cell("phone/canvas-next-session", canvas_next_session),
        cell("phone/canvas-let-go-short", canvas_let_go_short),
        cell("phone/canvas-split", canvas_split),
        cell("phone/canvas-flick-next", canvas_flick_next),
        cell("phone/canvas-flick-split", canvas_flick_split),
        cell("phone/canvas-flick-short", canvas_flick_short),
        cell("phone/sessions-flick-close", sessions_flick_close),
        cell("phone/scrollback-top-stretch", scrollback_top_stretch),
        cell("phone/keyboard-rise-and-fall", keyboard_rise_and_fall),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    let mut rows = crowded();
    rows.extend([
        AllowRow::new(
            "excursion",
            "pane-host-",
            "phone/scrollback-top-stretch",
            "a grid stretched past history's top and thrown back springs \
             from the finger's speed past its rest and back, as a phone's \
             scroll view does (`desk/phone/overscroll.rs`, \
             `release_stretch`)",
        )
        .max(1),
        AllowRow::new(
            "jump",
            "",
            "phone/keyboard-",
            "the terminal takes the system keyboard's settled room in one \
             frame as the keyboard sets off, so the PTY refits once a show \
             or hide (`desk/phone/ride.rs`); where it gains room the \
             keyboard still covers it, and where it gives room up the \
             keyboard is on its way over it, the key bar riding its edge; \
             the stage's pages (`ui/spatial.rs`, `pages`: the page and a \
             switch's stand-in) take the stage's size with it",
        )
        .max(22),
        AllowRow::new(
            "",
            "phone-tab-strip",
            "phone/keyboard-",
            "typing hands the tab strip's place on the keyboard's edge to \
             the key bar in one frame and takes it back under the bar riding \
             the keyboard down, which then fades: the edge is what moves",
        )
        .max(2),
        AllowRow::new(
            "pop-in",
            "phone-accessory",
            "phone/keyboard-",
            "the key bar takes the tab strip's place in the frame the \
             keyboard sets off, whole at the screen's foot, and rides it up",
        )
        .max(1),
        AllowRow::new("fade-snap", "phone/phone-dock", "phone/", DOCK).max(24),
        AllowRow::new("pop-in", "-modal", "phone/", HOLDER).max(11),
        AllowRow::new("pop-in", "-scrim", "phone/", HOLDER).max(4),
        AllowRow::new(
            "jerk",
            "",
            "phone/",
            "a page its control closes starts its spring from rest, as a \
             system sheet does: over a phone's height its first frames at \
             120 Hz speed up by more than the jerk step. A swipe hands its \
             finger's speed on instead",
        )
        .max(16),
        // Linux's fallback fonts set a few more grid runs under the frost
        // than the Mac's: the cap is the larger count.
        AllowRow::new("ink-overlap", "", "phone/sessions-", FROST_INK).max(93),
        AllowRow::new(
            "",
            "phone-s",
            "phone/settings-",
            "Settings is an opaque page over the stage, which lands at once \
             where it goes under it as Settings comes and goes, its top bar \
             back whole (`returning`, `phone_stage` in `ui/phone.rs`): only \
             the page is seen to move",
        )
        .max(10),
    ]);
    rows
}

/// The crowded Sessions moves as `phone/sessions-tap` does, so it gets
/// that cell's rows scoped to itself and capped at exactly what it shows,
/// ahead of the shared `phone/` rows so it spends none of their caps. Its
/// arrival (the forty sessions landing) shows nothing: any other finding
/// there, or one more of these, fails.
fn crowded() -> Vec<AllowRow> {
    const CELL: &str = "phone/crowded-sessions-";
    vec![
        AllowRow::new("fade-snap", "phone/phone-dock", CELL, DOCK).max(2),
        AllowRow::new("pop-in", "phone-navigation-layer-modal", CELL, HOLDER).max(1),
        AllowRow::new("ink-overlap", "grid-@1/", CELL, FROST_INK).max(31),
        // Sessions' heading stands where the bar's title does (one page
        // header, `navigation::page_header`), so the bar frosted under it
        // reads as ink under the heading while Sessions is up.
        AllowRow::new("ink-overlap", "phone-place", CELL, FROST_INK).max(2),
    ]
}

impl Stage {
    /// The populated window as the phone app holds it: the keyboard down,
    /// as the iOS app opens.
    pub(super) fn phone(split: bool) -> Self {
        Self::sized(split, PHONE, as_phone)
    }

    /// The phone over a session the server laid out as two panes side by
    /// side, the first on screen: what a sideways swipe moves between.
    fn phone_split() -> Self {
        let doc = super::tabs_of(&[super::panes::two(0.5)], 0);
        Self::arranged_in(&doc, PHONE, as_phone)
    }

    /// A finger taps the element keyed `key`, held 50 ms, then `secs` play.
    fn touch_tap(&mut self, key: &str, secs: f64) -> &mut Self {
        let (x, y) = self.run.rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        self.act(&format!("tap {key}"), |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 1, Started, x, y, at);
        });
        self.play(0.05);
        self.act(&format!("lift {key}"), |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 1, Ended, x, y, at);
        });
        self.play(secs);
        self
    }

    /// A finger lands at `from`, travels to `to` over `travel` seconds with
    /// a move every frame, eased as a thumb is, lifts, then `secs` play.
    fn swipe(&mut self, from: [f32; 2], to: [f32; 2], travel: f64, secs: f64) -> &mut Self {
        self.stroke(from, to, travel, secs, true)
    }

    /// A flick: a finger lands at `from` and is thrown to `to` at an even
    /// speed over `travel` seconds, lifting at that speed, then `secs` play.
    fn flick(&mut self, from: [f32; 2], to: [f32; 2], travel: f64, secs: f64) -> &mut Self {
        self.stroke(from, to, travel, secs, false)
    }

    fn stroke(
        &mut self,
        from: [f32; 2],
        to: [f32; 2],
        travel: f64,
        secs: f64,
        eased: bool,
    ) -> &mut Self {
        self.act("finger down", |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 2, Started, from[0], from[1], at);
        });
        let n = crate::num::sat_u16((travel / self.run.dt).round().max(1.0));
        for k in 1..=n {
            // Ease in and out: a thumb speeds up, then slows to its lift.
            let t = f32::from(k) / f32::from(n);
            let s = if eased { t * t * (3.0 - 2.0 * t) } else { t };
            let (x, y) = (
                from[0] + (to[0] - from[0]) * s,
                from[1] + (to[1] - from[1]) * s,
            );
            self.act("finger moves", |rt| {
                let at = rt.clock;
                crate::mobile::touch(rt, 2, Moved, x, y, at);
            });
        }
        self.act("finger lifts", |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 2, Ended, to[0], to[1], at);
        });
        self.play(secs);
        self
    }

    /// Typing starts or ends, and with it the native host's system
    /// keyboard moves its edge from `from` to `to` points over the
    /// surface's bottom on an ease as `UIKit`'s keyboard curve, reported a
    /// frame at a time, then `secs` play. The first report comes with the
    /// typing change, before a frame draws, as the host sends it.
    fn keyboard(&mut self, typing: bool, from: f32, to: f32, secs: f64) -> &mut Self {
        const TRAVEL: f64 = 0.25;
        let n = crate::num::sat_u16((TRAVEL / self.run.dt).round().max(1.0));
        for k in 0..=n {
            let t = f32::from(k) / f32::from(n);
            let drawn = from + (to - from) * t * t * (3.0 - 2.0 * t);
            self.act("keyboard moves", |rt| {
                if k == 0 {
                    // As the keyboard control's press changes it.
                    rt.update(|d, tx| {
                        d.phone.as_mut().expect("a phone").keyboard = typing;
                        tx.animated();
                    });
                }
                crate::mobile::keyboard(rt, to, drawn);
            });
        }
        self.play(secs);
        self
    }

    /// The desk changes as a control's press changes it, moving as a
    /// press's change does, then `secs` play.
    fn phone_do(&mut self, what: &str, change: fn(&mut Desk), secs: f64) -> &mut Self {
        self.act(what, |rt| {
            rt.update(|d, tx| {
                change(d);
                tx.animated();
            });
        });
        self.play(secs);
        self
    }
}

/// The desk as the phone app holds it: the keyboard down, as the iOS app
/// opens.
fn as_phone(d: &mut Desk) {
    let mut phone = crate::desk::phone::Phone::default();
    phone.keyboard = false;
    d.phone = Some(phone);
}

const MID_Y: f32 = PHONE.1 * 0.5;

fn sessions_tap() -> Recording {
    let mut s = Stage::phone(false);
    s.touch_tap("phone-back", 0.8);
    s.touch_tap("phone-navigation-close", 0.8);
    s.done()
}

/// Sessions over forty sessions with an agent at work in each: the first
/// mount of a long inventory, which the frame budget (`times.rs`) holds to
/// the same two frames as a short one.
fn crowded_sessions_tap() -> Recording {
    let mut s = Stage::phone(false);
    s.arrive(crowd, 0.5);
    s.touch_tap("phone-back", 0.8);
    s.touch_tap("phone-navigation-close", 0.8);
    s.done()
}

/// Forty more sessions of four panes, each with a working agent, so none
/// folds under Quiet.
fn crowd(d: &mut Desk) {
    use crate::test_support::server::{agent, pane, session, terminal_resources};
    let Some(topology) = d.connection.topology.as_mut() else {
        return;
    };
    for n in 4..44u32 {
        let key = crate::num::sat_u8(f64::from(n));
        let descriptor = session(n, format!("project-{n}"), key);
        for p in 0..4 {
            let id = 100 + n * 4 + p;
            let title = format!("task {p}");
            topology
                .panes
                .push(pane(id, &descriptor, title, Some("~/work")));
            if p == 0 {
                d.activities.apply(&agent(id, "claude", "working"), &[]);
            }
        }
        topology.sessions.push(descriptor);
    }
    terminal_resources(topology);
}

fn sessions_edge_swipe() -> Recording {
    let mut s = Stage::phone(false);
    s.swipe([6.0, MID_Y], [260.0, MID_Y + 6.0], 0.22, 0.8);
    s.swipe([300.0, MID_Y], [80.0, MID_Y + 4.0], 0.2, 0.8);
    s.done()
}

fn sessions_let_go_short() -> Recording {
    let mut s = Stage::phone(false);
    s.swipe([6.0, MID_Y], [70.0, MID_Y], 0.25, 0.8);
    s.done()
}

fn actions_tap() -> Recording {
    let mut s = Stage::phone(false);
    s.touch_tap("phone-more", 0.8);
    s.touch_tap("phone-navigation-close", 0.8);
    s.done()
}

fn actions_swipe_down() -> Recording {
    let mut s = Stage::phone(false);
    s.touch_tap("phone-more", 0.8);
    let top = s
        .run
        .rt
        .presented("phone-actions-layer")
        .map_or(300.0, |(r, _)| r[1]);
    s.swipe([200.0, top + 24.0], [204.0, top + 340.0], 0.2, 0.8);
    s.done()
}

fn switcher_tap() -> Recording {
    let mut s = Stage::phone(false);
    s.touch_tap("phone-place", 0.8);
    s.touch_tap("phone-switcher-close", 0.8);
    s.done()
}

fn switcher_to_sessions() -> Recording {
    let mut s = Stage::phone(false);
    s.touch_tap("phone-place", 0.8);
    s.touch_tap("phone-session-switcher", 0.8);
    s.done()
}

fn settings_levels() -> Recording {
    let mut s = Stage::phone(false);
    s.phone_do("open settings", Desk::toggle_settings, 0.8);
    s.phone_do(
        "appearance",
        |d| d.settings_category(crate::desk::SettingsCategory::Appearance),
        0.8,
    );
    s.phone_do("back", Desk::settings_back, 0.8);
    s.touch_tap("settings-close", 0.8);
    s.done()
}

fn settings_edge_back() -> Recording {
    let mut s = Stage::phone(false);
    s.phone_do("open settings", Desk::toggle_settings, 0.8);
    s.phone_do(
        "appearance",
        |d| d.settings_category(crate::desk::SettingsCategory::Appearance),
        0.8,
    );
    s.swipe([6.0, MID_Y], [250.0, MID_Y + 4.0], 0.2, 0.8);
    s.done()
}

fn inbox_tap() -> Recording {
    let mut s = Stage::phone(false);
    s.phone_do("open inbox", Desk::toggle_inbox, 0.8);
    s.touch_tap("inbox-close", 0.8);
    s.done()
}

/// Two agents wait in the open Inbox, rows of its one grouped card; the
/// first is answered elsewhere and its row closes out, the one under it
/// sliding up to fill the gap and the card's foot easing with them.
fn inbox_answered() -> Recording {
    let mut s = Stage::phone(false);
    s.arrive(reports(6, "opencode", "blocked"), 0.6);
    s.phone_do("open inbox", Desk::toggle_inbox, 1.0);
    s.arrive(reports(3, "codex", "working"), 1.2);
    s.done()
}

/// The agent in terminal `id` reports `state`.
fn reports(id: u32, kind: &'static str, state: &'static str) -> impl FnOnce(&mut Desk) {
    move |d| {
        d.activities
            .apply(&crate::test_support::server::agent(id, kind, state), &[]);
    }
}

fn palette_swipe_down() -> Recording {
    let mut s = Stage::phone(false);
    s.phone_do(
        "open palette",
        |d| {
            d.toggle_palette();
            d.palette_query.focused = false;
        },
        0.8,
    );
    s.swipe([196.0, 380.0], [200.0, 720.0], 0.2, 0.8);
    s.done()
}

/// The key bar rides the system keyboard up as typing starts, and down
/// as it ends, on the keyboard's edge every frame.
fn keyboard_rise_and_fall() -> Recording {
    const KEYBOARD: f32 = 336.0;
    let mut s = Stage::sized(false, PHONE, |d| {
        as_phone(d);
        d.native = Some(crate::mobile::Platform::test());
    });
    s.keyboard(true, 0.0, KEYBOARD, 0.5);
    s.keyboard(false, KEYBOARD, 0.0, 0.5);
    s.done()
}

fn canvas_next_session() -> Recording {
    let mut s = Stage::phone(false);
    s.swipe([320.0, MID_Y], [40.0, MID_Y + 6.0], 0.22, 1.0);
    s.done()
}

fn canvas_let_go_short() -> Recording {
    let mut s = Stage::phone(false);
    s.swipe([320.0, MID_Y], [250.0, MID_Y + 4.0], 0.2, 1.0);
    s.done()
}

fn canvas_split() -> Recording {
    let mut s = Stage::phone_split();
    s.swipe([320.0, MID_Y], [60.0, MID_Y + 4.0], 0.2, 1.0);
    s.swipe([60.0, MID_Y], [330.0, MID_Y + 4.0], 0.2, 1.0);
    s.done()
}

fn canvas_flick_next() -> Recording {
    let mut s = Stage::phone(false);
    s.flick([320.0, MID_Y], [160.0, MID_Y + 4.0], 0.08, 1.0);
    s.done()
}

/// Thrown toward the split beside it: the canvas carries on into the next
/// pane at the finger's speed, through the focus change it commits.
fn canvas_flick_split() -> Recording {
    let mut s = Stage::phone_split();
    s.flick([320.0, MID_Y], [160.0, MID_Y + 4.0], 0.08, 1.0);
    s.done()
}

fn canvas_flick_short() -> Recording {
    let mut s = Stage::phone(false);
    s.flick([320.0, MID_Y], [296.0, MID_Y + 2.0], 0.05, 1.0);
    s.done()
}

fn sessions_flick_close() -> Recording {
    let mut s = Stage::phone(false);
    s.touch_tap("phone-back", 0.8);
    s.flick([300.0, MID_Y], [180.0, MID_Y + 4.0], 0.06, 0.8);
    s.done()
}

/// The shown terminal scrolled to the top of its history, as a wheel does.
fn to_history_top(d: &mut Desk) {
    if let Some(shown) = d.connection.shown.as_ref().map(|s| s.resource.clone()) {
        let mods = rune::Mods::default();
        d.wheel(&shown, 10.0, 10.0, 100_000.0, mods);
    }
}

/// The grid stretched past history's top and let go, dragged slowly and
/// thrown: each springs back from the finger's speed. A coast's bounce
/// is not filmed here: a coast needs history to run through, and a phone
/// scrolls it a whole row at a time, which this gate reads as jumps. The
/// bounce is pinned by `a_coast_into_history_top_bounces_there`.
fn scrollback_top_stretch() -> Recording {
    let mut s = Stage::phone(false);
    s.phone_do("scroll to history's top", to_history_top, 0.5);
    s.swipe([200.0, MID_Y - 120.0], [204.0, MID_Y + 180.0], 0.3, 1.0);
    s.flick([200.0, MID_Y], [201.0, MID_Y + 30.0], 0.025, 1.0);
    s.done()
}
