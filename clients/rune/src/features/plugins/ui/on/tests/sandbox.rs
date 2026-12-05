//! What a running plugin can and can't reach.

use super::*;

#[test]
fn a_section_draws_under_the_windows_heading_and_a_press_shows_its_pane() {
    let plugin = board(&["panes.read", "panes.focus"]);
    let mut rt = window(&plugin, true, true);
    poll(&mut rt, 0.0);
    let heading = crate::ui::element(&rt, "plugin-ui-test.board-agents-heading");
    assert_eq!(heading.label.as_deref(), Some("Agents, from Agent board"));
    assert!(drawn(&rt, "presses-0").is_some(), "{}", log(&rt));
    let before = going(&rt);
    let third = ui(&rt).running[0].reg.panes.borrow()[2].id.clone();
    assert_ne!(before.as_ref(), Some(&third));

    // A hover is not a gesture.
    hover(&mut rt, "pane-2");
    assert_eq!(going(&rt), before, "a hover moved the window");
    assert!(
        log(&rt).contains("hover: Panes.Focus runs only from a press"),
        "{}",
        log(&rt)
    );

    // A timer is not a gesture.
    for at in 1..4 {
        poll(&mut rt, f64::from(at) * 0.05);
    }
    assert_eq!(going(&rt), before, "a timer moved the window");
    assert!(
        log(&rt).contains("timer: Panes.Focus runs only from a press"),
        "{}",
        log(&rt)
    );

    // A press is.
    click(&mut rt, "pane-2");
    assert_eq!(going(&rt), Some(third), "{}", log(&rt));
    poll(&mut rt, 1.0);
    assert!(drawn(&rt, "presses-1").is_some());
}

#[test]
fn an_ungranted_capability_is_refused() {
    let plugin = board(&["panes.read"]);
    let mut rt = window(&plugin, true, true);
    poll(&mut rt, 0.0);
    let before = going(&rt);
    click(&mut rt, "pane-2");
    assert_eq!(going(&rt), before);
    let error = ui(&rt).running[0]
        .script
        .error()
        .map(|e| e.message)
        .unwrap_or_default();
    assert!(
        format!("{error}{}", log(&rt)).contains("Panes.Focus is not granted"),
        "{error} {}",
        log(&rt)
    );

    let none = board(&[]);
    let rt = window(&none, true, true);
    let error = ui(&rt).running[0].script.error().expect("stopped").message;
    assert!(error.contains("Panes is not granted"), "{error}");
    assert!(
        rt.find("plugin-ui-test.board-error").is_some(),
        "an error card"
    );
}

/// Every way out of the VM a script might try, each one's outcome drawn.
pub(super) const PROBE: &str = r#"
const plugin = require("@phux/plugin");
const ui = require("@phux/ui");
function attempt(f) {
  try { const v = f(); return `allowed: ${typeof v === "object" ? JSON.stringify(v) : String(v)}`; }
  catch (e) { return `refused: ${String(e.message || e).split("\n")[0]}`; }
}
let results = {};
module.exports = plugin.define((ctx) => {
  results = {
    fs: attempt(() => require("fs")),
    child_process: attempt(() => require("child_process")),
    node_fs: attempt(() => require("node:fs")),
    outside: attempt(() => require("../outside")),
    absolute: attempt(() => require("/etc/passwd")),
    fetch: attempt(() => fetch("https://example.com")),
    xhr: attempt(() => new XMLHttpRequest()),
    websocket: attempt(() => new WebSocket("wss://example.com")),
    process: attempt(() => process.env.HOME),
    deno: attempt(() => Deno.readTextFileSync("/etc/passwd")),
    bun: attempt(() => Bun.file("/etc/passwd")),
    eval: attempt(() => eval("1 + 1")),
    function: attempt(() => new Function("return 1")()),
    indirect_eval: attempt(() => (0, eval)("1")),
    import: attempt(() => import("fs")),
    service: attempt(() => ctx.GetService("Process")),
    actions: attempt(() => ctx.GetService("Actions")),
    storage: attempt(() => ctx.GetService("Storage")),
    focus_at_setup: attempt(() => ctx.GetService("Panes").Focus("@1")),
  };
  ctx.AddSidebarSection({
    id: "probe",
    title: "Probe",
    render() {
      return ui.col({ w: "full" }, [
        ui.row({ key: "spin", h: 20, w: "full", onPress() { for (;;) {} } }, [ui.text("Spin", {})]),
        ui.row({ key: "hog", h: 20, w: "full", onPress() { const a = []; for (;;) a.push(new Array(1e5).fill(1)); } }, [ui.text("Hog", {})]),
      ]);
    },
  });
  ctx.AddCommand({ id: "results", title: "Results", run() { return results; } });
});
"#;

fn probe_results(rt: &Runtime<Desk>) -> std::collections::BTreeMap<String, String> {
    let running = &ui(rt).running[0];
    let error = running.script.error().map(|e| e.message);
    assert!(error.is_none(), "{error:?} {}", log(rt));
    let run = running.reg.commands.borrow()[0].run.clone();
    let out = running.script.eval_fn(&run, &[]).expect("results");
    let rune_psychoscript::Data::Map(map) = out else {
        panic!("results are {out:?}");
    };
    map.into_iter()
        .map(|(k, v)| match v {
            rune_psychoscript::Data::String(s) => (k, s),
            other => (k, format!("{other:?}")),
        })
        .collect()
}

#[test]
fn a_script_reaches_no_file_process_network_eval_or_ungranted_service() {
    let plugin = Plugin::new(&["panes.read", "panes.focus"], PROBE);
    std::fs::write(
        plugin.dir.path().join("outside.js"),
        "module.exports = 'secret';",
    )
    .expect("outside");
    let rt = window(&plugin, true, true);
    let results = probe_results(&rt);
    assert_eq!(results.len(), 19, "{results:?}");
    for (name, outcome) in &results {
        assert!(outcome.starts_with("refused"), "{name}: {outcome}");
    }
    assert!(
        results["service"].contains("no service Process"),
        "{results:?}"
    );
    assert!(results["actions"].contains("not granted"), "{results:?}");
    assert!(results["storage"].contains("not granted"), "{results:?}");
    assert!(
        results["focus_at_setup"].contains("only from a press"),
        "{results:?}"
    );
}

#[test]
fn runaway_cpu_and_memory_stop_the_plugin_not_the_window() {
    let plugin = Plugin::new(&[], PROBE);
    for (button, word) in [("spin", "longer than 50ms"), ("hog", "memory limit")] {
        let mut rt = window(&plugin, true, true);
        let started = Instant::now();
        click(&mut rt, button);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{button} froze the window"
        );
        let error = ui(&rt).running[0].stopped();
        let error = error.unwrap_or_else(|| panic!("{button}: not stopped: {}", log(&rt)));
        assert!(error.contains(word), "{button}: {error}");
        assert!(
            rt.find("plugin-ui-test.board-error").is_some(),
            "{button}: a card"
        );
        assert!(
            rt.find("plugin-sections").is_some(),
            "the window still draws"
        );
        // Reload starts it again.
        click(&mut rt, "plugin-ui-test.board-reload");
        assert!(
            ui(&rt).running[0].stopped().is_none(),
            "{button}: reload: {:?}",
            ui(&rt).running[0].stopped()
        );
        assert!(drawn(&rt, button).is_some(), "{button}: drawn again");
    }
}
