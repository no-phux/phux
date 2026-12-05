//! The docs' worked example, `examples/plugins/agent-board`, as shipped:
//! found by the loader thread, turned on from the prompt, and used.

use super::*;

/// A config.toml in a temporary folder enabling the repo's agent board.
fn example_config() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins/agent-board/phux-plugin.toml")
        .canonicalize()
        .expect("the agent board example");
    let config = dir.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "[[plugins]]\nmanifest = {:?}\n",
            manifest.display().to_string()
        ),
    )
    .expect("config");
    (dir, config)
}

#[test]
fn the_agent_board_example_runs_end_to_end() {
    let (dir, config) = example_config();
    let mut rt = plugins_window(true, GALLERY);
    rt.on_key = Some(Desk::key);
    let loader_config = config.clone();
    rt.update(|d, _| {
        d.labs.flags.insert(PLUGIN_UI.to_owned(), true);
        let mut ui = PluginUi::with_trust(trust(None));
        ui.loader = Some(super::super::Loader::start(loader_config, None).expect("loader"));
        d.features.plugin_ui = ui;
        d.plugins.actions.config = config.clone();
        d.plugins.actions.log = dir.path().join("actions.log");
    });
    reload::poll_until(&mut rt, "the prompt", |rt| {
        rt.find("plugin-ui-prompt").is_some()
    });
    let words = view::prompt_words(&ui(&rt).asking[0]);
    assert_eq!(words[0], "Agent board 0.1.0");
    click(&mut rt, "plugin-ui-allow");
    reload::poll_until(&mut rt, "the board", |rt| crate::ui::shows(rt, "2 agents"));
    let id = "com.phux.demo.agent-board";

    // The section, under the window's heading, lists the two agents with
    // their states; the title bar counts them.
    let heading = crate::ui::element(&rt, &format!("plugin-ui-{id}-agents-heading"));
    assert_eq!(heading.label.as_deref(), Some("Agents, from Agent board"));
    assert!(crate::ui::shows(&rt, "working"), "{}", log(&rt));
    assert!(crate::ui::shows(&rt, "needs you"), "{}", log(&rt));
    assert!(crate::ui::shows(&rt, "2 agents"), "{}", log(&rt));
    assert!(crate::ui::shows(&rt, "1 needs you"), "{}", log(&rt));
    assert!(
        log(&rt).is_empty(),
        "the example logs nothing: {}",
        log(&rt)
    );

    // A press on the count opens its panel, which Escape closes.
    click(&mut rt, "agent-count");
    assert!(rt.find("plugin-ui-panel").is_some(), "{}", log(&rt));
    assert!(crate::ui::shows(&rt, "Agents in this session"));
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("plugin-ui-panel").is_none());

    // A press on an agent shows its pane.
    let (agents, rows): (Vec<ResourceId>, Vec<String>) =
        (ui(&rt).running[0].reg.panes.borrow().iter())
            .filter(|p| p.agent.is_some())
            .map(|p| (p.id.clone(), format!("agent-{}", p.index)))
            .unzip();
    assert_eq!(agents.len(), 2);
    click(&mut rt, &rows[1]);
    assert_eq!(going(&rt), Some(agents[1].clone()), "{}", log(&rt));

    // The palette command walks the agents, and where it got to survives
    // a reload.
    let items = crate::features::palette(&rt.state);
    let next = items
        .iter()
        .find(|item| item.title == "Show the Next Agent")
        .expect("the command")
        .target
        .clone();
    let pick = |rt: &mut Runtime<Desk>| {
        let next = next.clone();
        rt.update(|d, tx| {
            if let crate::palette::Target::Feature(id) = next {
                crate::features::palette_run(d, &id, tx);
            }
        });
        settle(rt);
    };
    pick(&mut rt);
    assert_eq!(going(&rt), Some(agents[0].clone()));
    rt.update(|d, _| {
        let running = &mut d.features.plugin_ui.running[0];
        let bundle = running.found.bundle.clone().expect("bundle");
        running.reload(&bundle);
    });
    poll(&mut rt, 20.0);
    assert_eq!(ui(&rt).running[0].script.metrics().reloads, 1);
    pick(&mut rt);
    assert_eq!(going(&rt), Some(agents[1].clone()), "hot state kept");

    // Its action runs from a press, through the window's runner.
    click(&mut rt, "inspect");
    let actions_log = dir.path().join("actions.log");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !std::fs::read_to_string(&actions_log).is_ok_and(|log| log.contains("rune_plugin")) {
        assert!(Instant::now() < deadline, "the action never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    let ran = std::fs::read_to_string(&actions_log).expect("action log");
    assert!(ran.contains("action_id=inspect"), "{ran}");
}

/// The example turned on in a window, read without the loader thread.
fn example_window(dark: bool) -> (tempfile::TempDir, Runtime<Desk>) {
    let (dir, config) = example_config();
    let mut rt = plugins_window(dark, GALLERY);
    rt.on_key = Some(Desk::key);
    let found = load::scan(&config);
    rt.update(|d, _| {
        d.labs.flags.insert(PLUGIN_UI.to_owned(), true);
        let mut ui = PluginUi::with_trust(trust(None));
        ui.install(found);
        ui.allow();
        d.features.plugin_ui = ui;
    });
    settle(&mut rt);
    poll(&mut rt, 0.0);
    (dir, rt)
}

/// The agent board's section and title bar count, then its panel, light
/// and dark: `plugin-ui/example-*.png` and `plugin-ui/example-panel-*.png`.
#[test]
fn plugin_ui_example_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (dark, mode) in [(true, "dark"), (false, "light")] {
        let (_dir, mut rt) = example_window(dark);
        assert!(crate::ui::shows(&rt, "2 agents"), "{mode}: {}", log(&rt));
        crate::test_support::server::paint(
            gpu,
            &mut rt,
            GALLERY,
            SCALE,
            "plugin-ui",
            &format!("example-{mode}"),
        );
        // A fresh window per frame: one painted twice loses glyphs.
        let (_dir, mut rt) = example_window(dark);
        click(&mut rt, "agent-count");
        assert!(rt.find("plugin-ui-panel").is_some(), "{mode}");
        crate::test_support::server::paint(
            gpu,
            &mut rt,
            GALLERY,
            SCALE,
            "plugin-ui",
            &format!("example-panel-{mode}"),
        );
    }
}
