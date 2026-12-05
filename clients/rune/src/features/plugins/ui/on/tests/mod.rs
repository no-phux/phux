//! The plugin UI tier end to end in a real window: reading a plugin's
//! folder, the prompt that turns it on, what its VM can and can't reach,
//! reloads, commands, status items and actions.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use phux_config_core::labs::PLUGIN_UI;
use phux_protocol::ids::ResourceId;
use rune::prefs::Prefs;
use rune::{Key, KeyEvent, Mods, Runtime};

use super::super::super::tests::window as plugins_window;
use super::files::{self, MAX_FILE, MAX_FILES};
use super::load::{self, Found};
use super::trust::{Ask, Trust};
use super::{PluginUi, view};
use crate::desk::Desk;
use crate::test_support::drive::settle;
use crate::test_support::{GALLERY, SCALE};

mod breach;
mod example;
mod log;
mod panel;
mod prompt;
mod reload;
mod sandbox;
mod storage;
mod surfaces;
mod trust;

/// A plugin folder and a config.toml enabling it, in a temporary place.
struct Plugin {
    dir: tempfile::TempDir,
}

impl Plugin {
    fn new(capabilities: &[&str], script: &str) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let plugin = Self { dir };
        std::fs::create_dir(plugin.root()).expect("plugin dir");
        std::fs::write(
            plugin.dir.path().join("config.toml"),
            "[[plugins]]\nmanifest = 'p/phux-plugin.toml'\n",
        )
        .expect("config");
        plugin.manifest(capabilities, "");
        plugin.write("ui.js", script);
        plugin
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("p")
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("config.toml")
    }

    fn manifest(&self, capabilities: &[&str], rest: &str) {
        let capabilities: Vec<String> = capabilities.iter().map(|c| format!("{c:?}")).collect();
        std::fs::write(
            self.root().join("phux-plugin.toml"),
            format!(
                "id = \"test.board\"\nname = \"Agent board\"\nversion = \"0.3.0\"\n\
                 min_phux_version = \"0.0.2\"\n\n[ui]\nentry = \"ui.js\"\ncontract = \"0.1\"\n\
                 capabilities = [{}]\n{rest}",
                capabilities.join(", ")
            ),
        )
        .expect("manifest");
    }

    fn write(&self, rel: &str, text: &str) {
        let at = self.root().join(rel);
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent).expect("folder");
        }
        std::fs::write(at, text).expect("script");
    }

    fn found(&self) -> Vec<Found> {
        load::scan(&self.config())
    }
}

/// Trust kept in memory, with installed plugins under `installed`.
fn trust(installed: Option<&Path>) -> Trust {
    Trust::with(Prefs::memory(), installed.map(Path::to_path_buf))
}

/// The plugins window with the lab on and `plugin`'s answer `allowed`.
fn window(plugin: &Plugin, allowed: bool, dark: bool) -> Runtime<Desk> {
    let mut rt = plugins_window(dark, GALLERY);
    rt.on_key = Some(Desk::key);
    let found = plugin.found();
    rt.update(|d, _| {
        d.labs.flags.insert(PLUGIN_UI.to_owned(), true);
        let mut ui = PluginUi::with_trust(trust(None));
        ui.install(found);
        if allowed {
            ui.allow();
        }
        d.features.plugin_ui = ui;
        crate::features::before_poll(d);
    });
    settle(&mut rt);
    rt
}

/// Install through the same public palette refresh and native owner pump as a
/// desktop window. A VM installed by a gallery fixture alone is not admission
/// evidence for configured actions.
fn admit_native_source(rt: &mut Runtime<Desk>, config: &Path) {
    rt.state.plugins.actions.config = config.to_owned();
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::Palette, tx));
    key(rt, Key::Escape, Mods::default());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let now = rt.clock + 0.016;
        rt.update(|d, tx| {
            d.poll(now, tx);
        });
        rt.frame(0.016);
        let native = rt.state.plugins.actions.snapshot.as_ref();
        let scripts = &rt.state.features.plugin_ui;
        let ready = native
            .is_some_and(|snapshot| snapshot.generation == scripts.catalog_generation)
            && (!scripts.running.is_empty()
                || !scripts.asking.is_empty()
                || !scripts.failed.is_empty());
        if ready {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "native catalog/script admission stalled: {:?}",
            rt.state.notice
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(rt.state.plugins.actions.snapshot.is_some());
}

/// The terminal the window shows, or is on its way to.
fn going(rt: &Runtime<Desk>) -> Option<ResourceId> {
    let wanted = rt
        .state
        .connection
        .wanted
        .as_ref()
        .map(|(id, _)| id.clone());
    wanted.or_else(|| rt.state.shown_resource().cloned())
}

fn ui(rt: &Runtime<Desk>) -> &PluginUi {
    &rt.state.features.plugin_ui
}

/// Every log line the plugin wrote.
fn log(rt: &Runtime<Desk>) -> String {
    let running = &ui(rt).running;
    let lines = running
        .first()
        .map(|r| r.reg.log.borrow().clone())
        .unwrap_or_default();
    lines
        .into_iter()
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The key of the drawn element whose key ends with `suffix`.
fn drawn(rt: &Runtime<Desk>, suffix: &str) -> Option<String> {
    (rt.elements().into_iter())
        .filter_map(|e| e.key)
        .find(|key| key.ends_with(suffix))
}

fn click(rt: &mut Runtime<Desk>, suffix: &str) {
    let key = drawn(rt, suffix).unwrap_or_else(|| panic!("no {suffix}"));
    let (x, y) = rt.find(&key).unwrap_or_else(|| panic!("no {key}"));
    rt.pointer_move(x, y);
    rt.frame(1.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn hover(rt: &mut Runtime<Desk>, suffix: &str) {
    let key = drawn(rt, suffix).unwrap_or_else(|| panic!("no {suffix}"));
    let (x, y) = rt.find(&key).unwrap_or_else(|| panic!("no {key}"));
    rt.pointer_move(x, y);
    settle(rt);
}

fn key(rt: &mut Runtime<Desk>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle(rt);
}

/// ⌘ on a Mac, Ctrl elsewhere.
fn chord() -> Mods {
    Mods {
        cmd: cfg!(target_os = "macos"),
        ctrl: !cfg!(target_os = "macos"),
        ..Mods::default()
    }
}

fn poll(rt: &mut Runtime<Desk>, clock: f64) {
    rt.update(|d, tx| {
        crate::features::poll(d, clock, tx);
    });
    settle(rt);
}

/// A section of the session's panes: a press shows one and counts, a hover
/// tries to and is refused, a command shows the third, and a timer tries.
const BOARD: &str = r#"
const plugin = require("@phux/plugin");
const ui = require("@phux/ui");
const fmt = require("./fmt");

module.exports = plugin.define((ctx) => {
  const Panes = ctx.GetService("Panes");
  let presses = 0;
  ctx.BindHotState(() => ({ presses }), (state) => { presses = state.presses; });
  ctx.AddSidebarSection({
    id: "agents",
    title: "Agents",
    render() {
      const rows = Panes.List().map((p, i) =>
        ui.row({
          key: `pane-${i}`, w: "full", h: 24, px: 8, gap: 8,
          onPress() { presses += 1; Panes.Focus(p.id); },
          onHover(on) {
            if (!on) return;
            try { Panes.Focus(p.id); } catch (e) { console.warn(`hover: ${e.message}`); }
          },
        }, [ui.text(fmt.label(p), { size: 12, color: "text", grow: 1, truncate: true })]));
      rows.push(ui.text(`${presses} presses`, { key: `presses-${presses}`, size: 11, color: "text-secondary" }));
      return ui.col({ w: "full", gap: 2 }, rows);
    },
  });
  ctx.AddStatusItem({
    id: "count",
    render() {
      return ui.text(`${Panes.List().length} panes`, { key: "status-count", size: 12, color: "text-secondary" });
    },
  });
  ctx.AddCommand({
    id: "third",
    title: "Show the Third Pane",
    run() { Panes.Focus(Panes.List()[2].id); },
  });
  task.delay(0.05, () => {
    try { Panes.Focus(Panes.List()[1].id); } catch (e) { console.warn(`timer: ${e.message}`); }
  });
});
"#;

const FMT: &str = r#"
exports.label = (p) => `${p.title || "untitled"}${p.state ? " · " + p.state : ""}`;
"#;

fn board(capabilities: &[&str]) -> Plugin {
    let plugin = Plugin::new(capabilities, BOARD);
    plugin.write("fmt.js", FMT);
    plugin
}
