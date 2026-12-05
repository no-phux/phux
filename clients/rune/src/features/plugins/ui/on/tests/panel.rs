//! A plugin's panel: drawn under the window's sheet, opened only from a
//! gesture, closed by Escape.

use super::*;

/// A panel opened by a press, by a command, and tried from setup, a
/// timer and a hover; and a second panel, which is refused.
const PANELLER: &str = r#"
const plugin = require("@phux/plugin");
const ui = require("@phux/ui");
module.exports = plugin.define((ctx) => {
  const attempt = (f) => { try { f(); return "allowed"; } catch (e) { return `refused: ${e.message}`; } };
  const tried = [];
  ctx.AddPanel({
    id: "details",
    title: "Agent details",
    render() {
      const rows = [];
      for (let i = 0; i < 60; i++) rows.push(ui.text(`row ${i}`, { key: `panel-row-${i}`, size: 12, color: "text" }));
      rows.push(ui.row({ key: "panel-close", h: 20, w: "full", onPress() { ctx.ClosePanel(); } }, [ui.text("Done", {})]));
      return ui.col({ w: "full", gap: 4 }, rows);
    },
  });
  tried.push(attempt(() => ctx.AddPanel({ id: "second", title: "Second", render() { return ui.text("x", {}); } })));
  tried.push(attempt(() => ctx.OpenPanel()));
  ctx.AddSidebarSection({
    id: "open",
    title: "Open",
    render() {
      return ui.col({ w: "full" }, [
        ui.row({
          key: "open-details", h: 20, w: "full",
          onPress() { ctx.OpenPanel(); },
          onHover(on) { if (on) tried.push(attempt(() => ctx.OpenPanel())); },
        }, [ui.text("Open", {})]),
      ]);
    },
  });
  ctx.AddCommand({ id: "open", title: "Open Agent Details", run() { ctx.OpenPanel(); } });
  ctx.AddCommand({ id: "tried", title: "Tried", run() { return tried.join("\n"); } });
  task.delay(0.05, () => { tried.push(attempt(() => ctx.OpenPanel())); });
});
"#;

fn panel_shown(rt: &Runtime<Desk>) -> bool {
    rt.find("plugin-ui-panel").is_some()
}

fn tried(rt: &Runtime<Desk>) -> Vec<String> {
    let running = &ui(rt).running[0];
    let run = (running.reg.commands.borrow().iter())
        .find(|c| c.id == "tried")
        .expect("tried")
        .run
        .clone();
    let rune_psychoscript::Data::String(tried) = running.script.eval_fn(&run, &[]).expect("tried")
    else {
        panic!("tried");
    };
    tried.lines().map(str::to_owned).collect()
}

#[test]
fn a_panel_opens_only_from_a_gesture() {
    let plugin = Plugin::new(&[], PANELLER);
    let mut rt = window(&plugin, true, true);
    for at in 1..4 {
        poll(&mut rt, f64::from(at) * 0.05);
    }
    hover(&mut rt, "open-details");
    assert!(!panel_shown(&rt), "opened without a gesture");
    let tried = tried(&rt);
    assert_eq!(
        tried[0], "refused: a plugin adds at most 1 panel",
        "{tried:?}"
    );
    assert_eq!(
        tried[1], "refused: OpenPanel runs only from a press",
        "{tried:?}"
    );
    assert!(
        tried[2..]
            .iter()
            .all(|t| t == "refused: OpenPanel runs only from a press"),
        "{tried:?}"
    );
    assert!(tried.len() >= 4, "the timer and the hover tried: {tried:?}");

    // A press opens it, in the window's sheet, the plugin named.
    click(&mut rt, "open-details");
    assert!(panel_shown(&rt), "{}", log(&rt));
    assert!(crate::ui::shows(&rt, "Agent details"));
    assert!(crate::ui::shows(&rt, "from Agent board"));
    let body = crate::test_support::drive::rect(&rt, "plugin-ui-panel-test.board-body");
    assert!(
        body[3] <= crate::ui::tokens::layout::PLUGIN_UI.panel + 0.5,
        "{body:?}"
    );

    // Escape closes it.
    key(&mut rt, Key::Escape, Mods::default());
    assert!(!panel_shown(&rt));

    // A palette pick opens it; its own press inside closes it.
    let target = crate::features::palette(&rt.state)
        .into_iter()
        .find(|item| item.title == "Open Agent Details")
        .expect("the command")
        .target;
    rt.update(|d, tx| {
        if let crate::palette::Target::Feature(id) = target {
            crate::features::palette_run(d, &id, tx);
        }
    });
    settle(&mut rt);
    assert!(panel_shown(&rt));
    click(&mut rt, "panel-close");
    assert!(!panel_shown(&rt));
}

#[test]
fn turning_a_plugin_off_closes_its_panel() {
    let plugin = Plugin::new(&[], PANELLER);
    let mut rt = window(&plugin, true, true);
    click(&mut rt, "open-details");
    assert!(panel_shown(&rt));
    rt.update(|d, _| d.features.plugin_ui.turn_off("test.board"));
    settle(&mut rt);
    assert!(!panel_shown(&rt));
}

/// A panel over the window, light and dark: `plugin-ui/panel-*.png`.
#[test]
fn plugin_ui_panel_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let plugin = Plugin::new(&[], PANELLER);
    for (dark, mode) in [(true, "dark"), (false, "light")] {
        let mut rt = window(&plugin, true, dark);
        click(&mut rt, "open-details");
        crate::test_support::server::paint(
            gpu,
            &mut rt,
            GALLERY,
            SCALE,
            "plugin-ui",
            &format!("panel-{mode}"),
        );
        assert!(panel_shown(&rt), "{mode}");
    }
}
