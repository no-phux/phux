//! A plugin's log and last error, read without a debugger.

use super::super::host::{MAX_LOG, MAX_LOG_LINE};
use super::*;

/// Logs at setup, logs a lot from a press, and fails from another.
const TALKER: &str = r#"
const plugin = require("@phux/plugin");
const ui = require("@phux/ui");
module.exports = plugin.define((ctx) => {
  console.log("set up");
  console.warn("no agents yet");
  ctx.AddSidebarSection({
    id: "talk",
    title: "Talk",
    render() {
      return ui.col({ w: "full" }, [
        ui.row({ key: "flood", h: 20, w: "full", onPress() {
          for (let i = 0; i < 100; i++) console.log(`line ${i}`);
          console.log("x".repeat(5000));
        } }, [ui.text("Flood", {})]),
        ui.row({ key: "spin", h: 20, w: "full", onPress() { for (;;) {} } }, [ui.text("Spin", {})]),
      ]);
    },
  });
});
"#;

fn open_log(rt: &mut Runtime<Desk>) {
    let items = crate::features::palette(&rt.state);
    let item = items
        .iter()
        .find(|item| item.title == "Show Agent board's Log")
        .expect("the log's palette row");
    let crate::palette::Target::Feature(id) = item.target.clone() else {
        panic!("a feature row");
    };
    rt.update(|d, tx| crate::features::palette_run(d, &id, tx));
    settle(rt);
}

#[test]
fn the_log_opens_from_the_palette_and_shows_lines_and_the_last_error() {
    let plugin = Plugin::new(&[], TALKER);
    let mut rt = window(&plugin, true, true);
    assert!(
        rt.find("plugin-ui-log").is_none(),
        "nothing opens by itself"
    );
    open_log(&mut rt);
    assert!(rt.find("plugin-ui-log").is_some());
    assert!(crate::ui::shows(&rt, "Agent board's log"));
    assert!(crate::ui::shows(&rt, "set up"));
    assert!(crate::ui::shows(&rt, "warning: no agents yet"));

    // Escape closes it.
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("plugin-ui-log").is_none());

    // Bounded: the newest lines, each cut short.
    click(&mut rt, "flood");
    let kept = ui(&rt).running[0].reg.log.borrow().clone();
    assert_eq!(kept.len(), MAX_LOG);
    assert_eq!(kept[MAX_LOG - 2].1, "line 99");
    assert_eq!(kept[MAX_LOG - 1].1.chars().count(), MAX_LOG_LINE + 1);

    // A stop: the card, and the full reason at the top of the log.
    click(&mut rt, "spin");
    assert!(ui(&rt).running[0].stopped().is_some());
    open_log(&mut rt);
    let stopped = crate::ui::element(&rt, "plugin-ui-log-stopped");
    assert!(
        stopped
            .text
            .as_deref()
            .is_some_and(|t| t.contains("longer than 50ms")),
        "{stopped:?}"
    );
}

#[test]
fn turning_a_plugin_off_closes_its_log() {
    let plugin = Plugin::new(&[], TALKER);
    let mut rt = window(&plugin, true, true);
    open_log(&mut rt);
    rt.update(|d, _| d.features.plugin_ui.turn_off("test.board"));
    settle(&mut rt);
    assert!(rt.find("plugin-ui-log").is_none());
}

/// A log with lines of each kind and a stop, light and dark:
/// `plugin-ui/log-*.png`.
#[test]
fn plugin_ui_log_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let plugin = Plugin::new(&[], TALKER);
    for (dark, mode) in [(true, "dark"), (false, "light")] {
        let mut rt = window(&plugin, true, dark);
        click(&mut rt, "spin");
        open_log(&mut rt);
        crate::test_support::server::paint(
            gpu,
            &mut rt,
            GALLERY,
            SCALE,
            "plugin-ui",
            &format!("log-{mode}"),
        );
        assert!(rt.find("plugin-ui-log").is_some(), "{mode}");
    }
}
