//! The phone, as a thumb drives it: every page coming and going by its
//! control and by its swipe, a let-go short springing home, and the
//! terminal paging tabs, sessions and splits under a sideways drag. Each
//! touch goes through the native host's path (`mobile::touch`), one move a
//! frame at 120 Hz, as a finger on a phone's screen sends them.

use rune::TouchPhase::{Ended, Moved, Started};
use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell};
use crate::desk::Desk;

/// Why a page's holder may mount whole.
const HOLDER: &str = "a page's holder (its modal frame, its scrim's frame) arrives as \
     nothing and leaves its entrance to the page in it (`ui/phone/motion.rs`, \
     `holding`); what mounts whole with it is its copy of the dock, where \
     the background's stands";

/// Why the dock may hand over in one frame.
const DOCK: &str = "the background's dock hands over to the top modal's copy of it, \
     standing where it does with the same keys, in one frame \
     (`ui/phone.rs`, `dock`): nothing on screen changes";

/// Why Sessions' frost may read as ink under its list.
const FROST_INK: &str = "Sessions comes up on frost: the terminal and its bar blur in \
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
        cell("phone/palette-swipe-down", palette_swipe_down),
        cell("phone/canvas-next-session", canvas_next_session),
        cell("phone/canvas-let-go-short", canvas_let_go_short),
        cell("phone/canvas-split", canvas_split),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    let mut rows = crowded();
    rows.extend([
        AllowRow::new("fade-snap", "phone/phone-dock", "phone/", DOCK).max(24),
        AllowRow::new("pop-in", "-modal", "phone/", HOLDER).max(10),
        AllowRow::new("pop-in", "-scrim", "phone/", HOLDER).max(4),
        AllowRow::new(
            "pop-in",
            "phone-drawer-frost",
            "phone/sessions-",
            "the frost mounts clear under a finger at the edge and thickens \
             as it pulls (`navigation/layer.rs`, `frost`)",
        )
        .max(2),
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
        AllowRow::new("ink-overlap", "", "phone/sessions-", FROST_INK).max(60),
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
        AllowRow::new("ink-overlap", "grid-@1/", CELL, FROST_INK).max(25),
        AllowRow::new("ink-overlap", "phone-place-title", CELL, FROST_INK).max(1),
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
        self.act("finger down", |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 2, Started, from[0], from[1], at);
        });
        let n = crate::num::sat_u16((travel / self.run.dt).round().max(1.0));
        for k in 1..=n {
            // Ease in and out: a thumb speeds up, then slows to its lift.
            let t = f32::from(k) / f32::from(n);
            let s = t * t * (3.0 - 2.0 * t);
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
