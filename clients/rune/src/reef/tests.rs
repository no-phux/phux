use phux_protocol::ids::ResourceId;

use super::*;
use crate::playground::Scene;
use crate::playground::stage::fixtures::{first_known as hosts, who};

fn swimmer(n: u32, host: usize, mood: Mood) -> Swimmer {
    Swimmer {
        who: playground::Who {
            species: &playground::CLAUDE,
            ..who(n, host, mood)
        },
        school: n as usize,
        lane: lane(&format!("mini/project-{n}")),
    }
}

#[test]
fn crowded_reefs_draw_smaller_fish_down_to_a_floor() {
    assert_eq!(fish_scale(1), 1.0);
    assert_eq!(fish_scale(8), 1.0);
    assert!(fish_scale(16) < 1.0 && fish_scale(16) > 0.55);
    assert_eq!(fish_scale(100), 0.55);
}

#[test]
fn zones_split_the_width_in_order_and_keep_their_coral() {
    let mut reef = Reef::default();
    reef.layout(1200.0, 780.0, &hosts(&["mini", "macbook", "powerhouse-1"]));
    let z = &reef.zones;
    assert_eq!(z.len(), 3);
    assert_eq!(
        (z[0].l, z[1].l, z[2].l, z[2].r),
        (0.0, 400.0, 800.0, 1200.0)
    );
    assert_eq!(z[1].cx, 600.0);
    assert!(z[0].known && !z[1].known);
    // The same host makes the same reef wherever it sits.
    let alone = zone("macbook", false, 0, 400.0, reef.s, reef.floor_y);
    assert_eq!(alone.rocks[0].rx, z[1].rocks[0].rx);
    assert!(((alone.vent_x - alone.cx) - (z[1].vent_x - z[1].cx)).abs() < 1e-3);
    assert_ne!(z[0].rocks[0].rx, z[1].rocks[0].rx);
}

#[test]
fn each_mood_has_its_place_in_its_reef() {
    let mut reef = Reef::default();
    reef.layout(1200.0, 780.0, &hosts(&["mini", "macbook"]));
    let (s, sy) = (reef.s, reef.surface_y);
    let z = &reef.zones[1];
    let up = target(Mood::Waiting, z, [0, 1], 0.0, 0.0, s, sy);
    assert!(
        (up[1] - (sy + 30.0 * s)).abs() < 3.5 * s,
        "just under the surface"
    );
    assert!(up[0] > z.l && up[0] < z.r);
    // Done and idle fish keep above the coral, spread across the reef.
    for mood in [Mood::Done, Mood::Idle] {
        let at: Vec<Pt> = (0..4)
            .map(|k| target(mood, z, [k, 4], 0.0, 0.0, s, sy))
            .collect();
        assert!(
            at.iter().all(|p| p[1] < z.canopy),
            "{mood:?} above the coral"
        );
        assert!(at.iter().all(|p| p[0] > z.l && p[0] < z.r));
        assert!(at[3][0] - at[0][0] > z.w * 0.5, "{mood:?} spread across");
    }
    let home = target(Mood::Done, z, [0, 1], 0.0, 0.0, s, sy);
    let rest = target(Mood::Idle, z, [0, 1], 0.0, 0.0, s, sy);
    assert!(home[1] < rest[1], "done hovers higher than idle rests");
    // Two waiting fish in one reef spread apart.
    let a = target(Mood::Waiting, z, [0, 2], 0.0, 0.0, s, sy);
    let b = target(Mood::Waiting, z, [1, 2], 0.0, 0.0, s, sy);
    assert!(b[0] - a[0] > 30.0 * s);
}

#[test]
fn the_canopy_tops_every_coral_and_working_water_is_above_it() {
    let mut reef = Reef::default();
    reef.layout(1200.0, 780.0, &hosts(&["mini", "macbook", "powerhouse-1"]));
    let (s, sy) = (reef.s, reef.surface_y);
    for z in &reef.zones {
        let sand = |x| reef.sand_y(x);
        let tops = z
            .corals
            .iter()
            .map(|c| sand(c.x) + 3.0 * s - c.hmax)
            .chain(z.fans.iter().map(|f| sand(f.x) + 2.0 * s - f.h))
            .chain(
                z.anemones
                    .iter()
                    .map(|a| sand(a.x) + 3.0 * s - a.r * 0.9 - a.len),
            )
            .chain(z.brains.iter().map(|b| sand(b.x) + 4.0 * s - b.r * 0.78));
        for top in tops {
            assert!(z.canopy <= top + 1e-3);
        }
        assert!(z.canopy < reef.floor_y && z.canopy > sy);
        assert_eq!(z.home_y, z.canopy, "the buoy's rope ends at the canopy");
        let [top, bot] = band(z, sy, s);
        assert!(
            top < bot && bot < z.canopy - 60.0 * s,
            "the band is open water"
        );
    }
    // Two schools prefer different depths.
    assert!((lane("mini/phux") - lane("mini/website")).abs() > 0.05);
    for (key, want) in [
        ("mini/phux", 0.817),
        ("mini/website", 0.877),
        ("macbook/phux-mobile", 0.524),
    ] {
        assert!((lane(key) - want).abs() < 0.0005, "{key}: {}", lane(key));
    }
}

#[test]
fn the_fleet_becomes_fish_that_settle_where_their_mood_says() {
    let mut reef = Reef::default();
    reef.sync(vec![
        swimmer(1, 0, Mood::Working),
        swimmer(2, 0, Mood::Idle),
        swimmer(3, 1, Mood::Done),
    ]);
    reef.layout(1200.0, 780.0, &hosts(&["mini", "macbook"]));
    for _ in 0..600 {
        reef.step(1.0 / 60.0);
    }
    let z0 = reef.zones[0].clone();
    let work = &reef.fish[0];
    assert!(
        work.x > z0.l && work.x < z0.r + 40.0,
        "a working fish keeps to its reef"
    );
    assert!(work.y < z0.canopy, "a working fish swims above the coral");
    assert!(reef.fish[1].y < z0.canopy, "an idle fish rests on the reef");
    assert!(reef.fish[2].y < reef.zones[1].canopy);
    // A fish turning to need you rises, with a burst of bubbles.
    let bubbles = reef.bubbles.len();
    reef.sync(vec![
        swimmer(1, 0, Mood::Waiting),
        swimmer(2, 0, Mood::Idle),
        swimmer(3, 1, Mood::Done),
    ]);
    assert!(reef.bubbles.len() >= (bubbles + 10).min(320));
    for _ in 0..600 {
        reef.step(1.0 / 60.0);
    }
    assert!(reef.fish[0].y < reef.surface_y + 50.0 * reef.s);
    reef.stage.selected = Some(ResourceId::local(3));
    reef.sync(vec![swimmer(1, 0, Mood::Waiting)]);
    assert_eq!(reef.fish.len(), 1);
    assert_eq!(
        reef.stage.selected, None,
        "a gone fish is no longer selected"
    );
}

#[test]
fn crowds_scale_per_reef_and_the_scene_is_deterministic() {
    let fleet: Vec<Swimmer> = (0..12)
        .map(|n| swimmer(n, usize::from(n >= 10), Mood::Working))
        .collect();
    let run = || {
        let mut reef = Reef::default();
        reef.sync(fleet.clone());
        reef.layout(1100.0, 720.0, &hosts(&["mini", "macbook"]));
        reef.advance(0.04);
        reef
    };
    let (a, b) = (run(), run());
    assert_eq!(a.fish[0].k, fish_scale(10));
    assert_eq!(a.fish[11].k, 1.0);
    let at = |r: &Reef| r.fish.iter().map(|f| [f.x, f.y]).collect::<Vec<_>>();
    assert_eq!(at(&a), at(&b));
}

#[test]
fn selecting_a_fish_zooms_to_it_inside_the_scene() {
    let mut reef = Reef::default();
    reef.sync(vec![swimmer(1, 0, Mood::Idle)]);
    reef.layout(1200.0, 780.0, &hosts(&["mini"]));
    reef.follow(10.0);
    assert_eq!(reef.cam, FollowCam::whole(1200.0, 780.0));
    reef.stage.selected = Some(ResourceId::local(1));
    reef.follow(10.0);
    let cam = reef.cam;
    assert!(cam.z > 1.0, "zoomed in");
    let (hw, hh) = (1200.0 / (2.0 * cam.z), 780.0 / (2.0 * cam.z));
    assert!(
        cam.y <= 780.0 - hh + 0.01 && cam.x >= hw - 0.01,
        "clamped to the scene"
    );
}

#[test]
#[expect(clippy::float_cmp, reason = "one row shares the exact same y")]
fn waiting_fish_spread_across_the_reef_and_stagger_when_crowded() {
    let mut reef = Reef::default();
    reef.layout(1200.0, 780.0, &hosts(&["mini", "macbook"]));
    let (s, sy) = (reef.s, reef.surface_y);
    let z = &reef.zones[0];
    let at = |slot, n| target(Mood::Waiting, z, [slot, n], 0.0, 0.0, s, sy);
    // A few: one row, in order across the reef.
    let few: Vec<Pt> = (0..3).map(|k| at(k, 3)).collect();
    assert!(few.iter().all(|p| p[1] == few[0][1]), "one row");
    assert!(few[0][0] < few[1][0] && few[1][0] < few[2][0]);
    // Many: crowded tags alternate between two rows, all inside the reef.
    let many: Vec<Pt> = (0..8).map(|k| at(k, 8)).collect();
    for (k, p) in many.iter().enumerate() {
        assert_eq!(p[1], many[k % 2][1], "{k}");
        assert!(p[0] > z.l && p[0] < z.r);
    }
    assert!(many[1][1] > many[0][1], "the second row is lower");
}

#[test]
fn a_fish_grows_with_its_work_and_bursts_only_on_a_rise() {
    use crate::creature::Work;
    let work = |turns| {
        Some(Work {
            turns,
            working_s: 0.0,
        })
    };
    let mut who = swimmer(1, 0, Mood::Working);
    let mut reef = Reef::default();
    reef.sync(vec![who.clone()]);
    reef.layout(1200.0, 780.0, &hosts(&["mini"]));
    assert_eq!(reef.fish[0].who.tier, 1, "no stats is the plain reef fish");
    let plain = reef.fish[0].len(reef.s);
    let mut grade = |w: Option<Work>, reef: &mut Reef| {
        (who.who.work, who.who.tier) = (w, crate::creature::tier(w.as_ref()));
        let bubbles = reef.bubbles.len();
        reef.sync(vec![who.clone()]);
        let f = &reef.fish[0];
        (f.who.tier, f.level_up, reef.bubbles.len() - bubbles)
    };
    assert_eq!(grade(work(40), &mut reef), (4, 0.0, 0), "the first tally");
    assert!(reef.fish[0].len(reef.s) > plain, "more work, a bigger fish");
    assert_eq!(grade(work(2), &mut reef), (1, 0.0, 0), "a restart regrades");
    let (tier, up, bubbles) = grade(work(6), &mut reef);
    assert_eq!((tier, up), (2, 1.0), "a rise levels up");
    assert!(bubbles > 0 || reef.bubbles.len() == 320);
    grade(work(30), &mut reef);
    for _ in 0..60 {
        reef.step(1.0 / 60.0);
    }
    let f = &reef.fish[0];
    assert!(f.level_up > 0.0 && f.level_up < 1.0, "the glow fades");
    assert!(!reef.sparks.is_empty(), "a legendary leaves a trail");
}
