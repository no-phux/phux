//! Every playground view over a populated fleet, painted through Rune's
//! real renderer in both house modes and increased contrast, with an agent
//! that needs you picked so the whole HUD shows. `RUNE_PLAYGROUND_SNAP=DIR`
//! writes each as `DIR/NAME.png`; without it the frames are still built and
//! painted, so a view that stops drawing fails here.

use rune::{Env, Runtime};

use crate::desk::Desk;
use crate::desk::surfaces::Playground;
use crate::test_support::server::{self, agent, pane, session, settle};

/// Pixels per point: a Retina window.
const SCALE: f32 = 2.0;
const SIZE: (f32, f32) = (1280.0, 800.0);

/// Every view and the expected prefix of its elements' keys.
const SCENES: [(Playground, &str); 6] = [
    (Playground::Galaxy, "galaxy"),
    (Playground::Reef, "reef"),
    (Playground::Pitch, "pitch"),
    (Playground::Kitchen, "kitchen"),
    (Playground::PitLane, "pitlane"),
    (Playground::Hive, "hive"),
];

/// A window on a server with agents in every state, `open` showing.
fn window(dark: bool, open: fn(&mut Desk)) -> Runtime<Desk> {
    let replica = crate::test_support::terminal::Replica::new(120, 40, 1);
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(std::sync::Arc::clone(&replica.client));
    desk.connection
        .seed_view_sources(vec![1; 16], &replica.sources);
    let (phux, site) = (session(1, "phux", 1), session(2, "website", 2));
    let panes = vec![
        pane(1, &phux, "restyle sidebar", None),
        pane(2, &phux, "cargo test", None),
        pane(3, &phux, "review #2617", None),
        pane(4, &site, "docs build", None),
        pane(5, &site, "android build", None),
    ];
    let mut topology = crate::desk::topology(vec![phux, site], panes);
    server::terminal_resources(&mut topology);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, SIZE, Env::new(dark, SCALE));
    rt.on_key = Some(Desk::key);
    rt.frame(0.0);
    rt.update(move |d, _| {
        d.connection.topology = Some(topology);
        for event in [
            agent(1, "claude", "working"),
            agent(2, "codex", "blocked"),
            agent(3, "claude", "done"),
            agent(4, "opencode", "working"),
            agent(5, "gemini", "idle"),
        ] {
            d.activities.apply(&event, &[]);
        }
        open(d);
    });
    rt
}

fn paint(gpu: &rune::render::Gpu, rt: &mut Runtime<Desk>, name: &str) {
    server::paint(gpu, rt, SIZE, SCALE, "RUNE_PLAYGROUND_SNAP", name);
}

fn has(rt: &Runtime<Desk>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

#[test]
fn every_playground_paints_its_hud() {
    let gpu = rune::render::Gpu::headless();
    for (scene, key) in SCENES {
        for (dark, more, tag) in [
            (true, false, "dark"),
            (false, false, "light"),
            (true, true, "contrast-more-dark"),
            (false, true, "contrast-more-light"),
        ] {
            let mut rt = window(dark, scene.scene().toggle);
            if more {
                rt.set_system_increased_contrast(true);
            }
            settle(&mut rt);
            assert!(has(&rt, "playground-esc"), "{key}: the way out");
            assert!(has(&rt, &format!("{key}-close")), "{key}: close");
            let (x, y) = rt
                .find(&format!("{key}-next-waiting"))
                .unwrap_or_else(|| panic!("{key}: one agent needs you"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            paint(&gpu, &mut rt, &format!("{key}-{tag}"));
            if scene == Playground::Galaxy {
                assert!(rt.state.galaxy.picked.is_some(), "{key}: picked an agent");
            } else {
                assert!(has(&rt, &format!("{key}-open")), "{key}: picked an agent");
            }
        }
    }
}
