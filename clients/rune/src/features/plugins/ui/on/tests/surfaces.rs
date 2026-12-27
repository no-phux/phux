//! Commands, status items, the lab, actions and the review frames.

use super::*;

#[test]
fn commands_reach_the_palette_and_a_pick_is_a_gesture() {
    let plugin = board(&["panes.read", "panes.focus"]);
    let mut rt = window(&plugin, true, true);
    poll(&mut rt, 0.0);
    let items = plugin_rows(&rt.state);
    let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Show the Third Pane",
            "Show Agent board's Log",
            "Turn Off Agent board in the Window"
        ]
    );
    let third = ui(&rt).running[0].reg.panes.borrow()[2].id.clone();
    let target = items[0].target.clone();
    rt.update(|d, tx| {
        if let crate::palette::Target::Feature(id) = target {
            crate::features::palette_run(d, &id, tx);
        }
    });
    assert_eq!(going(&rt), Some(third));

    // Turning it off stops it and forgets the answer.
    let off = items[2].target.clone();
    rt.update(|d, tx| {
        if let crate::palette::Target::Feature(id) = off {
            crate::features::palette_run(d, &id, tx);
        }
    });
    settle(&mut rt);
    assert!(ui(&rt).running.is_empty());
    assert!(rt.find("plugin-ui-test.board-agents").is_none());
    assert!(plugin_rows(&rt.state).is_empty());
}

/// The palette rows features add, less the terminal UI's scenes, which are
/// always there.
fn plugin_rows(desk: &Desk) -> Vec<crate::palette::Item> {
    let mut items = crate::features::palette(desk);
    items.retain(|item| !item.title.starts_with("Terminal UI Scene"));
    items
}

#[test]
fn a_status_item_draws_in_the_title_bar_within_its_slot() {
    let plugin = board(&["panes.read"]);
    let mut rt = window(&plugin, true, true);
    poll(&mut rt, 0.0);
    let slot = crate::test_support::drive::rect(&rt, "plugin-ui-status-test.board-count");
    assert!(slot[3] <= view::STATUS_MAX_H + 0.5, "{slot:?}");
    assert!(crate::ui::shows(&rt, "5 panes"));
}

#[test]
fn the_lab_off_or_the_phone_draws_nothing() {
    let plugin = board(&["panes.read"]);
    let mut rt = window(&plugin, true, true);
    poll(&mut rt, 0.0);
    assert!(rt.find("plugin-ui-sections").is_some());
    rt.update(|d, _| {
        d.labs.flags.insert(PLUGIN_UI.to_owned(), false);
    });
    poll(&mut rt, 1.0);
    assert!(rt.find("plugin-ui-sections").is_none());
    assert!(ui(&rt).running.is_empty(), "the VMs stop with the lab");
}

/// An action that writes the context it was given where the test reads it.
fn actions_plugin(out: &Path) -> Plugin {
    let plugin = Plugin::new(
        &["actions.run"],
        r#"
const plugin = require("@phux/plugin");
const ui = require("@phux/ui");
const tried = [];
module.exports = plugin.define((ctx) => {
  const Actions = ctx.GetService("Actions");
  const attempt = (f) => { try { f(); return "allowed"; } catch (e) { return `refused: ${e.message}`; } };
  ctx.AddSidebarSection({
    id: "act",
    title: "Act",
    render() {
      return ui.col({ w: "full" }, [
        ui.row({ key: "run", h: 20, w: "full", onPress() {
          tried.push(attempt(() => Actions.Run("other.plugin.action")));
          tried.push(attempt(() => Actions.Run("context")));
          tried.push(attempt(() => Actions.Run("context")));
        } }, [ui.text("Run", {})]),
      ]);
    },
  });
  ctx.AddCommand({ id: "tried", title: "Tried", run() { return tried.join("\n"); } });
  task.delay(0.05, () => { tried.push(attempt(() => Actions.Run("context"))); });
});
"#,
    );
    plugin.manifest(
        &["actions.run"],
        &format!(
            "\n[[actions]]\nid = \"context\"\ntitle = \"Echo context\"\n\
             command = [\"/bin/sh\", \"-c\", 'printf \"%s\" \"$PHUX_ACTION_CONTEXT\" > {}']\n",
            out.display()
        ),
    );
    plugin
}

#[test]
fn actions_run_only_the_plugins_own_from_a_press_once() {
    let out_dir = tempfile::tempdir().expect("tempdir");
    let out = out_dir.path().join("context.json");
    let plugin = actions_plugin(&out);
    let mut rt = window(&plugin, true, true);
    rt.update(|d, _| {
        d.plugins.actions.config = plugin.config();
        d.plugins.actions.log = out_dir.path().join("actions.log");
    });
    admit_native_source(&mut rt, &plugin.config());
    for at in 1..4 {
        poll(&mut rt, f64::from(at) * 0.05);
    }
    assert!(!out.exists(), "a timer ran an action");
    click(&mut rt, "run");
    let deadline = Instant::now() + Duration::from_secs(10);
    // The shell makes the file before `printf` fills it.
    while std::fs::read(&out).map_or(true, |text| text.is_empty()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let context: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).expect("the action ran"))
            .expect("json");
    assert_eq!(context["source"], "rune_plugin");

    let running = &ui(&rt).running[0];
    let tried = running.reg.commands.borrow()[0].run.clone();
    let rune_psychoscript::Data::String(tried) =
        running.script.eval_fn(&tried, &[]).expect("tried")
    else {
        panic!("tried");
    };
    let lines: Vec<&str> = tried.lines().collect();
    assert_eq!(
        lines[0], "refused: Actions.Run runs only from a press",
        "{tried}"
    );
    assert_eq!(
        lines[1], "refused: test.board has no action other.plugin.action",
        "{tried}"
    );
    assert_eq!(lines[2], "allowed", "{tried}");
    assert_eq!(lines[3], "refused: one action runs per press", "{tried}");
}

/// The prompt, a loaded section with its status item, and a stopped
/// plugin's card, light and dark: `plugin-ui/*.png`.
#[test]
fn plugin_ui_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let plugin = board(&["panes.read", "panes.focus", "actions.run"]);
    let broken = board(&[]);
    for (dark, mode) in [(true, "dark"), (false, "light")] {
        let mut rt = window(&plugin, false, dark);
        crate::test_support::server::paint(
            gpu,
            &mut rt,
            GALLERY,
            SCALE,
            "plugin-ui",
            &format!("prompt-{mode}"),
        );
        assert!(rt.find("plugin-ui-prompt").is_some(), "{mode}");

        let mut rt = window(&plugin, true, dark);
        poll(&mut rt, 0.0);
        crate::test_support::server::paint(
            gpu,
            &mut rt,
            GALLERY,
            SCALE,
            "plugin-ui",
            &format!("section-{mode}"),
        );
        assert!(rt.find("plugin-ui-test.board-agents").is_some(), "{mode}");
        assert!(
            rt.find("plugin-ui-status-test.board-count").is_some(),
            "{mode}"
        );

        let mut rt = window(&broken, true, dark);
        crate::test_support::server::paint(
            gpu,
            &mut rt,
            GALLERY,
            SCALE,
            "plugin-ui",
            &format!("error-{mode}"),
        );
        assert!(rt.find("plugin-ui-test.board-error").is_some(), "{mode}");
    }
}
