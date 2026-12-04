//! A plugin stopped for time or memory three times in one run stays off
//! until the person reloads it from its card.

use super::*;

/// Press "spin" and wait for the stop.
fn breach(rt: &mut Runtime<Desk>) {
    click(rt, "spin");
    poll(rt, 1.0);
    assert!(ui(rt).running[0].stopped().is_some(), "not stopped");
}

/// A save: the same scripts with one byte more.
fn save(rt: &mut Runtime<Desk>, plugin: &Plugin, n: usize) {
    plugin.write(
        "ui.js",
        &format!("{}\n{}\n", super::sandbox::PROBE, "/**/".repeat(n)),
    );
    let found = plugin.found();
    rt.update(|d, _| d.features.plugin_ui.install(found));
    poll(rt, 2.0);
}

#[test]
fn a_third_breach_keeps_the_plugin_off_until_its_card_reloads_it() {
    let plugin = Plugin::new(&[], super::sandbox::PROBE);
    let mut rt = window(&plugin, true, true);
    // Twice stopped, and a save starts it again each time.
    for n in 1..=2 {
        breach(&mut rt);
        save(&mut rt, &plugin, n);
        assert!(
            ui(&rt).running[0].stopped().is_none(),
            "save {n} restarts it: {:?} {}",
            ui(&rt).running[0].stopped(),
            ui(&rt).running.len()
        );
    }
    // The third stop holds: a save no longer starts it, and the card says so.
    breach(&mut rt);
    save(&mut rt, &plugin, 3);
    let why = ui(&rt).running[0].stopped().expect("held off");
    assert!(why.contains("3 times"), "{why}");
    assert!(rt.find("plugin-ui-test.board-error").is_some(), "a card");
    assert!(drawn(&rt, "spin").is_none(), "nothing of it runs");
    // The card's Reload does, with the count cleared.
    click(&mut rt, "plugin-ui-test.board-reload");
    assert!(
        ui(&rt).running[0].stopped().is_none(),
        "{:?}",
        ui(&rt).running[0].stopped()
    );
    assert!(drawn(&rt, "spin").is_some(), "drawn again");
    breach(&mut rt);
    save(&mut rt, &plugin, 4);
    assert!(
        ui(&rt).running[0].stopped().is_none(),
        "one stop after a reload is the first"
    );
}
