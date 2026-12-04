//! Saving a plugin's scripts reloads it in place.

use super::*;

#[test]
fn a_save_reloads_in_place_keeping_hot_state_and_live_handlers() {
    let plugin = board(&["panes.read", "panes.focus"]);
    let mut rt = window(&plugin, true, true);
    poll(&mut rt, 0.0);
    click(&mut rt, "pane-1");
    assert!(drawn(&rt, "presses-1").is_some());

    plugin.write("fmt.js", "exports.label = (p) => `saved ${p.index}`;");
    let found = plugin.found();
    rt.update(|d, _| d.features.plugin_ui.install(found));
    poll(&mut rt, 1.0);
    assert!(crate::ui::shows(&rt, "saved 0"), "the new script draws");
    assert_eq!(ui(&rt).running[0].script.metrics().reloads, 1);
    assert!(drawn(&rt, "presses-1").is_some(), "hot state kept");
    click(&mut rt, "pane-2");
    assert!(
        drawn(&rt, "presses-2").is_some(),
        "the new VM's handlers answer"
    );

    // A syntax error keeps the card until the next good save.
    plugin.write("fmt.js", "exports.label = (p) => {");
    let found = plugin.found();
    rt.update(|d, _| d.features.plugin_ui.install(found));
    poll(&mut rt, 2.0);
    assert!(
        ui(&rt).running[0].stopped().is_some(),
        "a broken save stops it"
    );
    assert!(
        rt.find("plugin-ui-test.board-error").is_some(),
        "with a card"
    );
    plugin.write("fmt.js", FMT);
    let found = plugin.found();
    rt.update(|d, _| d.features.plugin_ui.install(found));
    poll(&mut rt, 3.0);
    assert!(ui(&rt).running[0].stopped().is_none());
    assert!(
        drawn(&rt, "presses-2").is_some(),
        "recovered with its state"
    );
}

/// Poll until `done`, or panic after ten seconds.
pub(super) fn poll_until(
    rt: &mut Runtime<Desk>,
    what: &str,
    done: impl Fn(&Runtime<Desk>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut clock = 10.0;
    while !done(rt) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
        clock += 0.05;
        poll(rt, clock);
    }
}

#[test]
fn the_loader_thread_finds_the_plugin_and_reloads_it_on_save() {
    let plugin = board(&["panes.read", "panes.focus"]);
    let mut rt = plugins_window(true, GALLERY);
    let config = plugin.config();
    rt.update(|d, _| {
        d.labs.flags.insert(PLUGIN_UI.to_owned(), true);
        let mut ui = PluginUi::with_trust(trust(None));
        ui.loader = Some(super::super::Loader::start(config, None).expect("loader"));
        d.features.plugin_ui = ui;
    });
    poll_until(&mut rt, "the prompt", |rt| {
        rt.find("plugin-ui-prompt").is_some()
    });
    click(&mut rt, "plugin-ui-allow");
    poll_until(&mut rt, "the section", |rt| drawn(rt, "pane-1").is_some());
    click(&mut rt, "pane-1");
    poll_until(&mut rt, "a press", |rt| drawn(rt, "presses-1").is_some());

    plugin.write("fmt.js", "exports.label = (p) => `saved ${p.index}`;");
    poll_until(&mut rt, "the reload", |rt| crate::ui::shows(rt, "saved 0"));
    assert!(drawn(&rt, "presses-1").is_some(), "hot state kept");
    assert_eq!(ui(&rt).running[0].script.metrics().reloads, 1);
    assert!(
        rt.find("plugin-ui-prompt").is_none(),
        "a linked plugin's save asks nothing"
    );
}
