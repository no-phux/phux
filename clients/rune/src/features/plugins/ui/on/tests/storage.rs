//! Each plugin's own store: caps, isolation, the grant, reloads and restarts.

use super::super::storage::{MAX_KEY, MAX_KEYS, MAX_TOTAL, MAX_VALUE, Store};
use super::*;

/// Store what a palette command is given, and draw what is stored.
const KEEPER: &str = r#"
const plugin = require("@phux/plugin");
const ui = require("@phux/ui");
module.exports = plugin.define((ctx) => {
  const attempt = (f) => { try { const v = f(); return v === undefined ? "ok" : JSON.stringify(v); } catch (e) { return `refused: ${e.message}`; } };
  let Storage = null;
  const granted = attempt(() => { Storage = ctx.GetService("Storage"); });
  ctx.AddSidebarSection({
    id: "kept",
    title: "Kept",
    render() {
      const count = Storage ? (Storage.Get("count") || 0) : 0;
      return ui.col({ w: "full" }, [ui.text(`kept ${count}`, { key: `kept-${count}`, size: 12, color: "text" })]);
    },
  });
  ctx.AddCommand({ id: "bump", title: "Bump", run() {
    Storage.Set("count", (Storage.Get("count") || 0) + 1);
  } });
  ctx.AddCommand({ id: "try", title: "Try", run() {
    if (!Storage) return { granted };
    return {
      granted,
      long_key: attempt(() => Storage.Set("k".repeat(MAX_KEY + 1), 1)),
      big_value: attempt(() => Storage.Set("big", "x".repeat(MAX_VALUE + 1))),
      bytes: attempt(() => Storage.Set("bytes", new Uint8Array(4))),
      nan: attempt(() => Storage.Set("nan", NaN)),
      nested: attempt(() => Storage.Set("nested", { a: [1, 2.5, "three", true, null] })),
      read_back: attempt(() => Storage.Get("nested")),
      keys: attempt(() => Storage.Keys()),
      delete: attempt(() => { Storage.Delete("nested"); return Storage.Get("nested") === undefined; }),
      too_many: attempt(() => { for (let i = 0; i < MAX_KEYS + 1; i++) Storage.Set(`k${i}`, i); }),
      too_much: attempt(() => {
        for (const k of Storage.Keys()) Storage.Delete(k);
        for (let i = 0; i < 8; i++) Storage.Set(`chunk${i}`, "y".repeat(MAX_VALUE - 64));
      }),
    };
  } });
});
"#;

fn keeper(capabilities: &[&str]) -> Plugin {
    Plugin::new(capabilities, &SCRIPT)
}

/// The window with `plugin` allowed and its store in `store`.
fn window_with_store(plugin: &Plugin, store: Store) -> Runtime<Desk> {
    let mut rt = window(plugin, false, true);
    let found = plugin.found();
    rt.update(|d, _| {
        let mut ui = PluginUi::with_trust(trust(None));
        ui.store = Some(std::rc::Rc::new(std::cell::RefCell::new(store)));
        ui.install(found);
        ui.allow();
        d.features.plugin_ui = ui;
        crate::features::before_poll(d);
    });
    settle(&mut rt);
    rt
}

fn run(rt: &mut Runtime<Desk>, plugin: &str, command: &str) {
    let id =
        super::super::admission::palette_key(&rt.state, super::super::COMMAND, plugin, command);
    rt.update(|d, tx| crate::features::palette_run(d, &id, tx));
    settle(rt);
}

fn tried(rt: &Runtime<Desk>) -> std::collections::BTreeMap<String, String> {
    let running = &ui(rt).running[0];
    let run = (running.reg.commands.borrow().iter())
        .find(|c| c.id == "try")
        .expect("try")
        .run
        .clone();
    let rune_psychoscript::Data::Map(map) = running.script.eval_fn(&run, &[]).expect("try") else {
        panic!("try");
    };
    map.into_iter()
        .map(|(k, v)| match v {
            rune_psychoscript::Data::String(s) => (k, s),
            other => (k, format!("{other:?}")),
        })
        .collect()
}

#[test]
fn storage_is_a_line_of_the_prompt() {
    let plugin = keeper(&["storage"]);
    let rt = window(&plugin, false, true);
    let words = view::prompt_words(&ui(&rt).asking[0]);
    assert_eq!(
        words[3..],
        [
            "It also asks to:",
            "Keep up to 64 KB of its own data in the app's preferences"
        ]
    );
}

#[test]
fn storage_needs_its_grant() {
    let plugin = keeper(&[]);
    let rt = window_with_store(&plugin, Store::with(Prefs::memory()));
    let results = tried(&rt);
    assert!(
        results["granted"].contains("Storage is not granted"),
        "{results:?}"
    );
}

#[test]
fn storage_holds_its_caps() {
    let plugin = keeper(&["storage"]);
    let rt = window_with_store(&plugin, Store::with(Prefs::memory()));
    let r = tried(&rt);
    assert_eq!(r["granted"], "ok", "{r:?}");
    assert!(r["long_key"].contains("1 to 128 bytes"), "{r:?}");
    assert!(r["big_value"].contains("at most 16 KiB"), "{r:?}");
    assert!(r["bytes"].starts_with("refused"), "{r:?}");
    assert!(r["nan"].contains("finite"), "{r:?}");
    assert_eq!(r["nested"], "ok", "{r:?}");
    assert_eq!(
        r["read_back"], r#"{"a":[1,2.5,"three",true,null]}"#,
        "{r:?}"
    );
    assert_eq!(r["keys"], r#"["nested"]"#, "{r:?}");
    assert_eq!(r["delete"], "true", "{r:?}");
    assert!(r["too_many"].contains("at most 256 keys"), "{r:?}");
    assert!(r["too_much"].contains("at most 64 KiB"), "{r:?}");
    assert_eq!(MAX_TOTAL, 64 << 10);
}

#[test]
fn two_plugins_never_see_each_others_store() {
    let mut store = Store::with(Prefs::memory());
    store
        .set("other.plugin", "count", serde_json::json!(41))
        .expect("set");
    let plugin = keeper(&["storage"]);
    let mut rt = window_with_store(&plugin, store);
    assert!(drawn(&rt, "kept-0").is_some(), "{}", log(&rt));
    run(&mut rt, "test.board", "bump");
    assert!(drawn(&rt, "kept-1").is_some(), "{}", log(&rt));
    let store = ui(&rt).store.clone().expect("store");
    let mut store = store.borrow_mut();
    assert_eq!(
        store.get("other.plugin", "count"),
        Some(serde_json::json!(41))
    );
    assert_eq!(store.get("test.board", "count"), Some(serde_json::json!(1)));
    assert_eq!(store.keys("other.plugin"), ["count"]);
}

#[test]
fn storage_survives_a_reload_and_a_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("storage.json");
    let plugin = keeper(&["storage"]);
    {
        let mut rt = window_with_store(&plugin, Store::with(Prefs::at(&file)));
        run(&mut rt, "test.board", "bump");
        run(&mut rt, "test.board", "bump");
        // A save reloads the VM: the store is the window's, not the VM's.
        plugin.write("ui.js", &format!("{}\n// saved\n", SCRIPT.as_str()));
        let found = plugin.found();
        rt.update(|d, _| d.features.plugin_ui.install(found));
        poll(&mut rt, 1.0);
        assert_eq!(ui(&rt).running[0].script.metrics().reloads, 1);
        assert!(drawn(&rt, "kept-2").is_some(), "{}", log(&rt));
        // The window closes: what is kept is written.
    }
    let written = std::fs::read_to_string(&file).expect("written");
    assert!(written.contains("test.board"), "{written}");
    let rt = window_with_store(&plugin, Store::with(Prefs::at(&file)));
    assert!(drawn(&rt, "kept-2").is_some(), "kept across a restart");
}

/// [`KEEPER`] with its caps filled in.
static SCRIPT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    KEEPER
        .replace("MAX_KEY + 1", &(MAX_KEY + 1).to_string())
        .replace("MAX_VALUE + 1", &(MAX_VALUE + 1).to_string())
        .replace("MAX_VALUE - 64", &(MAX_VALUE - 64).to_string())
        .replace("MAX_KEYS + 1", &(MAX_KEYS + 1).to_string())
});
