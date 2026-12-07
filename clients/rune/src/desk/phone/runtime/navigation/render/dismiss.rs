//! Every page swiped away the way it came, painted through the host's touch
//! path: at rest, in the finger's hand, at the lift and once settled, and a
//! let-go short of leaving springing home. Each frame's `.motion.json`
//! binds the scenario, frame, elapsed time and the live values the page was
//! drawn with, so a reviewer reads one-to-one following and settle timing
//! off the evidence rather than trusting it.
use super::*;
use crate::desk::phone::dismiss::Away;
use rune::TouchPhase::{Ended, Moved, Started};

/// One gesture: the page it starts on and how a thumb takes it away.
struct Gesture {
    name: &'static str,
    open: fn(&mut Desk),
    away: Away,
    /// The element that moves with the finger.
    layer: &'static str,
    /// Where the finger lands, as a share of the phone's width and height.
    from: [f32; 2],
    /// Its travel at the mid-drag frame and at the lift, in points.
    mid: [f32; 2],
    lift: [f32; 2],
}

const GESTURES: [Gesture; 7] = [
    Gesture {
        name: "sessions-left",
        open: Desk::open_phone_sessions,
        away: Away::Sessions,
        layer: "phone-navigation-layer",
        from: [0.75, 0.55],
        mid: [-80.0, 4.0],
        lift: [-190.0, 6.0],
    },
    Gesture {
        name: "actions-down",
        open: Desk::open_phone_actions,
        away: Away::Sheet(Page::Actions),
        layer: "phone-actions-layer",
        from: [0.5, 0.3],
        mid: [4.0, 140.0],
        lift: [6.0, 300.0],
    },
    Gesture {
        name: "switcher-down",
        open: Desk::open_phone_switcher,
        away: Away::Sheet(Page::Switcher),
        layer: "phone-switcher-layer",
        from: [0.5, 0.4],
        mid: [4.0, 140.0],
        lift: [6.0, 300.0],
    },
    Gesture {
        name: "inbox-down",
        open: Desk::toggle_inbox,
        away: Away::Inbox,
        layer: "inbox",
        from: [0.5, 0.12],
        mid: [4.0, 140.0],
        lift: [6.0, 300.0],
    },
    Gesture {
        name: "palette-down",
        open: Desk::toggle_palette,
        away: Away::Palette,
        layer: "palette",
        from: [0.5, 0.45],
        mid: [4.0, 140.0],
        lift: [6.0, 300.0],
    },
    Gesture {
        name: "settings-back",
        open: |d| {
            d.toggle_settings();
            d.settings_category(crate::desk::settings::Category::Appearance);
        },
        away: Away::Settings,
        // A level open, the swipe slides it off the list, not the page.
        layer: "settings-content-appearance",
        from: [0.02, 0.5],
        mid: [80.0, 4.0],
        lift: [200.0, 6.0],
    },
    // A sheet resting on the bottom edge, held by its header: the finger
    // lands a little under its top, wherever that is.
    Gesture {
        name: "rename-down",
        open: |d| {
            let key = phux_protocol::ids::SessionKey::new([1; 16]).unwrap();
            d.rename_session(key, "phux");
        },
        away: Away::Bottom(crate::desk::phone::dismiss::Bottom::Rename),
        layer: "rename",
        from: [0.33, HEADER],
        mid: [4.0, 40.0],
        lift: [6.0, 120.0],
    },
];

/// A `from` height that means the moving page's header, a little under
/// its top, rather than a share of the phone.
const HEADER: f32 = -1.0;

#[test]
fn dismiss_motion_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for gesture in &GESTURES {
        for size in [(393, 852), (320, 568)] {
            for (tag, theme) in [("dark", None), ("light", crate::theme::find("phux-light"))] {
                for reduced in [false, true] {
                    frames(gpu, gesture, size, tag, theme, reduced);
                }
            }
        }
    }
}

fn frames(
    gpu: &rune::render::Gpu,
    gesture: &Gesture,
    size: (u32, u32),
    theme_name: &str,
    theme: Option<&'static crate::theme::Theme>,
    reduced: bool,
) {
    let (client, mut rt) = detailed_at(size, 2.0);
    rt.set_system_reduced_motion(reduced);
    rt.set_srgb_blend(true);
    rt.update(|d, tx| {
        d.settings.theme = theme;
        d.phone.as_mut().unwrap().keyboard = false;
        (gesture.open)(d);
        // The keyboard a field raises would hide what the swipe moves.
        d.palette_query.focused = false;
        d.inbox.reply.focused = false;
        tx.blur();
        tx.instant();
    });
    run_frames(&mut rt, 90);
    assert_eq!(
        rt.state.swipe_away(),
        Some(gesture.away),
        "{}",
        gesture.name
    );
    let _ = client.take_outbound();
    let top = rt.presented(gesture.layer).map_or(0.0, |(rect, _)| rect[1]);
    let mut scene = Scene {
        renderer: app_renderer(gpu),
        pixels: (size.0 * 2, size.1 * 2),
        name: format!(
            "dismiss-{}-{theme_name}-{}x{}-2x-reduced-{reduced}",
            gesture.name, size.0, size.1
        ),
        gesture,
        reduced,
        from: [
            size.0 as f32 * gesture.from[0],
            if gesture.from[1] == HEADER {
                top + 24.0
            } else {
                size.1 as f32 * gesture.from[1]
            },
        ],
    };
    scene.capture(&mut rt, "idle", 0);
    let rest = rt.presented(gesture.layer).expect("the page").0;
    scene.drag_mid(&mut rt, rest);
    scene.let_go_short(&mut rt, rest);
    scene.swipe_away(&mut rt);
    no_terminal_input(&client);
}

/// One scenario's painter and the finger's landing point.
struct Scene<'a> {
    renderer: Painter<'a>,
    pixels: (u32, u32),
    name: String,
    gesture: &'a Gesture,
    reduced: bool,
    from: [f32; 2],
}

impl Scene<'_> {
    /// Where the finger is after `travel` from where it landed.
    fn at(&self, travel: [f32; 2]) -> [f32; 2] {
        [self.from[0] + travel[0], self.from[1] + travel[1]]
    }

    fn half(&self) -> [f32; 2] {
        [self.gesture.mid[0] * 0.5, self.gesture.mid[1] * 0.5]
    }

    /// Paint `stage` and bind its `.motion.json` evidence.
    fn capture(&mut self, rt: &mut Runtime<Desk>, stage: &str, frame: u32) {
        let name = &self.name;
        let image = self.renderer.as_app(rt, self.pixels);
        touch_targets(&rt.accessibility_json(), name);
        assert!(crate::ui::glass_panels(rt) <= 1, "{name}: one blur");
        let Some(directory) = crate::test_support::snap::dir("navigation") else {
            return;
        };
        let path = directory.join(format!("{name}-{stage}.png"));
        crate::test_support::snap::write(&path, rt, self.pixels, &image, name);
        std::fs::write(
            path.with_extension("motion.json"),
            serde_json::to_vec_pretty(&self.motion(rt, stage, frame)).unwrap(),
        )
        .unwrap();
    }

    fn motion(&self, rt: &Runtime<Desk>, stage: &str, frame: u32) -> serde_json::Value {
        let gesture = self.gesture;
        let dismiss = &rt.state.phone.as_ref().unwrap().dismiss;
        serde_json::json!({
            "schema": 1, "scenario": self.name, "stage": stage, "frame": frame,
            "elapsed_ms": f64::from(frame) * 1000.0 / 60.0,
            "runtime_clock": rt.clock,
            "reduced_motion": self.reduced,
            "gesture": gesture.name,
            "travel_mid_points": gesture.mid, "travel_lift_points": gesture.lift,
            "live_shift": dismiss.shift.get(), "live_shown": dismiss.shown.get(),
            "swiping": dismiss.swiping(),
            // Where the page was drawn: one to one with the finger
            // mid-drag, home again once settled.
            "drawn_rect": rt.presented(gesture.layer).map(|(rect, _)| rect),
            "drawn_opacity": rt.presented(gesture.layer).map(|(_, opacity)| opacity),
            // Sessions' frost under it: never clearer than the list.
            "frost_opacity": rt.presented("phone-drawer-frost").map(|(_, opacity)| opacity),
            "page_on_top": format!("{:?}", rt.state.swipe_away()),
        })
    }

    /// In the finger's hand: it follows one to one, mid-drag, and further
    /// moves paint without a commit.
    fn drag_mid(&mut self, rt: &mut Runtime<Desk>, rest: [f32; 4]) {
        let (gesture, from) = (self.gesture, self.from);
        crate::mobile::touch(rt, 7, Started, from[0], from[1], 1.0);
        let [x, y] = self.at(self.half());
        crate::mobile::touch(rt, 7, Moved, x, y, 1.05);
        let [x, y] = self.at(gesture.mid);
        crate::mobile::touch(rt, 7, Moved, x, y, 1.1);
        rt.frame(1.0 / 60.0);
        let name = &self.name;
        assert!(rt.state.phone.as_ref().unwrap().dismiss.swiping(), "{name}");
        // Drawn one to one with the finger along the page's way out, in the
        // very frame it moved: no spring between them.
        let drawn = rt.presented(gesture.layer).expect("the page").0;
        let moved = [drawn[0] - rest[0], drawn[1] - rest[1]];
        let along = match gesture.away.way() {
            crate::desk::phone::dismiss::Way::Down => [0.0, gesture.mid[1]],
            _ => [gesture.mid[0], 0.0],
        };
        assert!(
            (moved[0] - along[0]).abs() < 0.5 && (moved[1] - along[1]).abs() < 0.5,
            "{name}: drawn {moved:?} for a finger's {along:?}"
        );
        self.capture(rt, "mid-drag", 1);
        // Further moves paint without a commit: no view runs, nothing lays out.
        let commits = rt.stats.commits;
        for step in 1..=4u8 {
            let k = 1.0 + f32::from(step) * 0.05;
            crate::mobile::touch(
                rt,
                7,
                Moved,
                from[0] + gesture.mid[0] * k,
                from[1] + gesture.mid[1] * k,
                1.1 + f64::from(step) * 0.016,
            );
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.stats.commits, commits, "{}: a move committed", self.name);
    }

    /// Let go short: home on the drawer spring, or at once.
    fn let_go_short(&mut self, rt: &mut Runtime<Desk>, rest: [f32; 4]) {
        let gesture = self.gesture;
        let [x, y] = self.at(gesture.mid);
        crate::mobile::touch(rt, 7, Moved, x, y, 1.2);
        crate::mobile::touch(rt, 7, Ended, x, y, 1.6);
        rt.frame(1.0 / 60.0);
        self.capture(rt, "short-release", 2);
        run_frames(rt, 6);
        self.capture(rt, "short-release-plus-100ms", 8);
        run_frames(rt, 60);
        let name = &self.name;
        assert_eq!(rt.state.swipe_away(), Some(gesture.away), "{name} stayed");
        let home = rt.presented(gesture.layer).expect("the page").0;
        assert!(
            (home[0] - rest[0]).abs() < 0.5 && (home[1] - rest[1]).abs() < 0.5,
            "{name} home"
        );
        self.capture(rt, "short-settled", 68);
    }

    /// Past its point: it leaves the way it was going.
    fn swipe_away(&mut self, rt: &mut Runtime<Desk>) {
        let (gesture, from) = (self.gesture, self.from);
        crate::mobile::touch(rt, 7, Started, from[0], from[1], 3.0);
        let [x, y] = self.at(self.half());
        crate::mobile::touch(rt, 7, Moved, x, y, 3.05);
        let [x, y] = self.at(gesture.lift);
        crate::mobile::touch(rt, 7, Moved, x, y, 3.1);
        rt.frame(1.0 / 60.0);
        self.capture(rt, "past-commit", 69);
        crate::mobile::touch(rt, 7, Ended, x, y, 3.5);
        rt.frame(1.0 / 60.0);
        self.capture(rt, "release", 70);
        run_frames(rt, 6);
        self.capture(rt, "release-plus-100ms", 76);
        frost_outlasts_the_list(rt, gesture, &self.name);
        run_frames(rt, 6);
        self.capture(rt, "release-plus-200ms", 82);
        frost_outlasts_the_list(rt, gesture, &self.name);
        run_frames(rt, 54);
        self.capture(rt, "settled", 136);
        let name = &self.name;
        if gesture.away == Away::Settings {
            assert_eq!(rt.state.settings_ui.category, None, "{name} went back");
        } else {
            assert_ne!(rt.state.swipe_away(), Some(gesture.away), "{name} left");
        }
    }
}

/// Sessions leaving: its frost stays thicker than the list on it, so the
/// list never shows over a terminal the frost has already cleared from.
fn frost_outlasts_the_list(rt: &Runtime<Desk>, gesture: &Gesture, name: &str) {
    if gesture.away != Away::Sessions {
        return;
    }
    let list = rt.presented(gesture.layer).map_or(0.0, |(_, o)| o);
    let frost = rt.presented("phone-drawer-frost").map_or(0.0, |(_, o)| o);
    assert!(
        list <= 0.02 || list <= frost * frost,
        "{name}: list {list} over frost {frost}"
    );
}
