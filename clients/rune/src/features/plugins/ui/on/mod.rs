//! The plugin UI tier while the build and the lab have it on.
//!
//! A loader thread finds the enabled plugins with `[ui]` and reads their
//! scripts (`load`, `files`). A plugin runs only once the person allowed
//! exactly what it asks for (`trust`, the prompt in `view`); until then no
//! line of it runs. Each allowed plugin is one VM (`host`) whose sidebar
//! sections, status items and commands the window draws under its own
//! chrome. A save reloads the VM in place, keeping its hot state.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash as _, Hasher as _};
use std::rc::Rc;

use phux_config_core::labs::PLUGIN_UI;
use rune::{El, KeyEvent, Tx, Waker};
use rune_psychoscript::{Script, Sources};

use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::{Item, Target};
use crate::ui::Tokens;

mod files;
mod host;
mod load;
mod panel;
mod services;
mod sheets;
mod stops;
mod storage;
mod trust;
mod view;

#[cfg(test)]
mod tests;

use host::{PaneFact, Reg};
use load::{Bundle, Found, Loader};
use stops::MAX_STOPS;
use storage::Store;
use trust::{Ask, Trust};

/// The palette ids this feature answers: `plugin-ui/<plugin>/<command>`,
/// `plugin-ui-log/<plugin>` to show one's log, and `plugin-ui-off/<plugin>`
/// to turn one off.
const COMMAND: &str = "plugin-ui/";
const LOG: &str = "plugin-ui-log/";
const OFF: &str = "plugin-ui-off/";

/// One allowed plugin, running.
pub(crate) struct Running {
    pub(crate) found: Found,
    pub(crate) hash: String,
    pub(crate) script: Script,
    pub(crate) reg: Rc<Reg>,
    /// Why the last reload failed; the card shows it until a save works.
    broken: Option<String>,
    /// Whether its current stop for time or memory was counted.
    counted: bool,
    /// Stopped [`MAX_STOPS`] times this run: a save doesn't start it.
    held: bool,
}

impl Running {
    fn start(
        found: Found,
        bundle: &Bundle,
        waker: Option<&Waker>,
        store: &Rc<RefCell<Store>>,
    ) -> Self {
        let reg = Reg::new(&found.id, &found.ui.capabilities, &found.actions, store);
        let script = Script::with_options(
            &format!("plugin-ui:{}", found.id),
            sources(&found, bundle),
            host::options(&reg),
        );
        if let Some(waker) = waker {
            script.set_waker(waker.clone());
        }
        Self {
            hash: bundle.hash.clone(),
            found,
            script,
            reg,
            broken: None,
            counted: false,
            held: false,
        }
    }

    /// Why the plugin isn't running: its scripts failed, or an entry ran
    /// past its limits and it was stopped until a reload.
    /// Stopped for time or memory.
    fn breached(&self) -> bool {
        self.reg.breach.borrow().is_some()
    }

    pub(crate) fn stopped(&self) -> Option<String> {
        if self.held {
            return Some(format!(
                "Stopped {MAX_STOPS} times this run, so it stays off until you reload it."
            ));
        }
        let failed = self.script.error().map(|error| error.message);
        (failed.or_else(|| self.broken.clone())).or_else(|| self.reg.breach.borrow().clone())
    }

    /// Swap in `bundle`'s scripts, carrying the hot state across.
    fn reload(&mut self, bundle: &Bundle) {
        *self.reg.breach.borrow_mut() = None;
        self.counted = false;
        self.broken = (self.script.reload(sources(&self.found, bundle)))
            .err()
            .map(|error| error.message);
        self.hash.clone_from(&bundle.hash);
    }
}

fn sources(found: &Found, bundle: &Bundle) -> Sources {
    let mut sources = Sources::new();
    for script in &bundle.scripts {
        sources.insert(&script.path, script.text.as_str());
    }
    sources.entry(&found.ui.entry)
}

/// A plugin waiting for the person's answer.
#[derive(Debug, Clone)]
pub(crate) struct Asking {
    pub(crate) found: Found,
    pub(crate) ask: Ask,
}

/// The window's plugin UI state (`desk.features.plugin_ui`).
#[derive(Default)]
pub(crate) struct PluginUi {
    waker: Option<Waker>,
    loader: Option<Loader>,
    trust: Option<Trust>,
    /// Every plugin's own store, opened the first time one starts.
    store: Option<Rc<RefCell<Store>>>,
    pub(crate) running: Vec<Running>,
    /// Plugins whose scripts didn't load, and why.
    pub(crate) failed: Vec<(Found, String)>,
    /// Plugins asking to be turned on, the first one shown.
    pub(crate) asking: Vec<Asking>,
    /// The plugin whose log is open.
    pub(crate) log: Option<String>,
    /// Each plugin's stops for time or memory this run.
    stops: BTreeMap<String, u8>,
    /// Plugins stopped [`MAX_STOPS`] times, kept off until reloaded from
    /// their card or turned on again.
    held: BTreeSet<String>,
    /// The facts last copied into the VMs.
    facts: u64,
}

impl std::fmt::Debug for PluginUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginUi")
            .field(
                "running",
                &self.running.iter().map(|r| &r.found.id).collect::<Vec<_>>(),
            )
            .field("failed", &self.failed.len())
            .field("asking", &self.asking.len())
            .finish_non_exhaustive()
    }
}

/// Whether the window runs plugin UI now: the lab is on, and this is the
/// desktop window, not the phone form or the embedded iOS host.
fn wanted(desk: &Desk) -> bool {
    desk.labs.enabled(PLUGIN_UI) && desk.phone.is_none() && desk.native.is_none()
}

impl PluginUi {
    fn trust(&mut self) -> &mut Trust {
        self.trust.get_or_insert_with(Trust::open)
    }

    fn store(&mut self) -> Rc<RefCell<Store>> {
        self.store
            .get_or_insert_with(|| Rc::new(RefCell::new(Store::open())))
            .clone()
    }

    /// Answers kept in `trust`, and stores in memory, instead of Rune's
    /// preferences.
    #[cfg(test)]
    pub(crate) fn with_trust(trust: Trust) -> Self {
        Self {
            trust: Some(trust),
            store: Some(Rc::new(RefCell::new(Store::with(
                rune::prefs::Prefs::memory(),
            )))),
            ..Self::default()
        }
    }

    /// Everything off: no thread, no VM, nothing asking. True when
    /// anything was drawn.
    fn stop(&mut self) -> bool {
        let drawn = !(self.running.is_empty() && self.failed.is_empty() && self.asking.is_empty());
        self.loader = None;
        self.running.clear();
        self.failed.clear();
        self.asking.clear();
        self.log = None;
        self.facts = 0;
        if let Some(store) = &self.store {
            store.borrow_mut().flush();
        }
        drawn
    }

    /// Take `found` as the enabled plugins now: start what is allowed,
    /// reload what changed, ask about what isn't allowed yet, and stop
    /// what is gone.
    pub(crate) fn install(&mut self, found: Vec<Found>) {
        // A stop not yet counted is counted before a reload clears it.
        self.count_stops();
        let mut before = std::mem::take(&mut self.running);
        self.failed.clear();
        self.asking.clear();
        for plugin in found {
            let bundle = match &plugin.bundle {
                Ok(bundle) => bundle.clone(),
                Err(why) => {
                    let why = why.clone();
                    self.failed.push((plugin, why));
                    continue;
                }
            };
            let ask = Ask {
                id: plugin.id.clone(),
                root: plugin.root.clone(),
                capabilities: plugin.ui.capabilities.clone(),
                hash: bundle.hash.clone(),
            };
            let trust = self.trust();
            if !trust.allows(&ask) {
                if !trust.declined(&plugin.id) {
                    self.asking.push(Asking { found: plugin, ask });
                }
                continue;
            }
            let old = (before.iter())
                .position(|r| r.found.id == plugin.id)
                .map(|at| before.swap_remove(at));
            let running = match old {
                // Held off: nothing of it runs until the person says so.
                Some(mut old) if self.held.contains(&plugin.id) => {
                    old.found = plugin;
                    old
                }
                // The same grants and actions: swap the scripts in place,
                // unless it was stopped for time or memory and its scripts
                // changed: that VM can't hand its hot state over, so a save
                // starts it fresh.
                Some(mut old)
                    if same_host(&old.found, &plugin)
                        && !(old.breached() && old.hash != bundle.hash) =>
                {
                    if old.hash != bundle.hash {
                        old.reload(&bundle);
                    }
                    old.found = plugin;
                    old
                }
                _ => {
                    let store = self.store();
                    Running::start(plugin, &bundle, self.waker.as_ref(), &store)
                }
            };
            self.running.push(running);
        }
        // What the facts were copied into is new: copy them again.
        self.facts = 0;
    }

    /// Start `id` again from its scripts as last read, in a fresh VM: the
    /// person asked, so its stops are forgotten.
    pub(crate) fn restart(&mut self, id: &str) {
        self.forgive(id);
        let waker = self.waker.clone();
        let store = self.store();
        let Some(running) = self.running.iter_mut().find(|r| r.found.id == id) else {
            return;
        };
        if let Ok(bundle) = running.found.bundle.clone() {
            *running = Running::start(running.found.clone(), &bundle, waker.as_ref(), &store);
            self.facts = 0;
        }
    }

    /// The person allowed the first plugin asking.
    pub(crate) fn allow(&mut self) {
        if self.asking.is_empty() {
            return;
        }
        let Asking { found, ask } = self.asking.remove(0);
        self.forgive(&found.id);
        self.trust().allow(&ask);
        if let Ok(bundle) = &found.bundle {
            let bundle = bundle.clone();
            let store = self.store();
            self.running
                .push(Running::start(found, &bundle, self.waker.as_ref(), &store));
            self.facts = 0;
        }
    }

    /// "Not now" to the first plugin asking: not asked again this run.
    pub(crate) fn not_now(&mut self) {
        if self.asking.is_empty() {
            return;
        }
        let asking = self.asking.remove(0);
        self.trust().not_now(&asking.ask.id);
    }

    /// Turn `id` off: its answer forgotten, so the next launch asks again.
    pub(crate) fn turn_off(&mut self, id: &str) {
        self.forgive(id);
        self.running.retain(|r| r.found.id != id);
        self.failed.retain(|(found, _)| found.id != id);
        let trust = self.trust();
        trust.forget(id);
        trust.not_now(id);
    }

    /// Copy this session's pane facts into every VM when they changed.
    /// True when they did.
    fn copy_facts(&mut self, desk_facts: &[PaneFact]) -> bool {
        let mut hasher = DefaultHasher::new();
        desk_facts.hash(&mut hasher);
        // Never 0, which means "not copied yet"; 32 bits, which the memo
        // version shares with the VM's own.
        let stamp = (hasher.finish() & 0xffff_ffff) | 1;
        if stamp == self.facts {
            return false;
        }
        self.facts = stamp;
        for running in &self.running {
            let mut panes = running.reg.panes.borrow_mut();
            panes.clear();
            panes.extend_from_slice(desk_facts);
            running.reg.facts.set(stamp);
        }
        true
    }
}

/// Whether `old`'s VM can take `new`'s scripts: the same folder, entry,
/// grants and actions, which its host bindings were made with.
fn same_host(old: &Found, new: &Found) -> bool {
    old.root == new.root && old.ui == new.ui && old.actions == new.actions
}

/// This session's terminals as `Panes.List()` gives them.
fn pane_facts(desk: &Desk) -> Vec<PaneFact> {
    let shown = desk.shown_resource().cloned();
    super::super::view::session_panes(desk, |session, panes| {
        (panes.iter())
            .filter_map(|pane| {
                let id = pane.terminal?.clone();
                Some(PaneFact {
                    focused: shown.as_ref() == Some(&id),
                    id,
                    session: session.to_owned(),
                    index: pane.index,
                    window: pane.window.clone(),
                    title: pane.title.map(str::to_owned),
                    cwd: pane.cwd.clone(),
                    exit: pane.exit,
                    agent: pane.agent.map(str::to_owned),
                    state: pane.state,
                })
            })
            .collect()
    })
}

/// Start the loader once the lab is on, take what it found, copy the facts
/// in and run the VMs' timers. True when anything drawn may have changed.
fn poll(desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
    if !wanted(desk) {
        return desk.features.plugin_ui.stop();
    }
    let mut changed = false;
    let ui = &mut desk.features.plugin_ui;
    // Tests install what they found themselves.
    if ui.loader.is_none() && !cfg!(test) {
        let config = phux_config_core::loader::config_path();
        match Loader::start(config, ui.waker.clone()) {
            Ok(loader) => ui.loader = Some(loader),
            Err(why) => {
                desk.say(crate::desk::NoticeKind::Error, why);
                return false;
            }
        }
    }
    if let Some(found) = ui.loader.as_ref().and_then(Loader::take) {
        ui.install(found);
        // A reload must draw again: the window's elements still hold the
        // old VM's handlers, and a press on them would go nowhere.
        changed = true;
    }
    let facts = pane_facts(desk);
    let ui = &mut desk.features.plugin_ui;
    changed |= ui.count_stops();
    changed |= ui.copy_facts(&facts);
    for running in ui.running.iter().filter(|r| r.stopped().is_none()) {
        changed |= running.script.poll(clock, tx);
        // A timer asks for nothing: what it asked was refused already.
        running.reg.forget_requests();
    }
    if let Some(store) = &ui.store {
        store.borrow_mut().flush_due();
    }
    changed
}

/// Run palette command `id`, which a pick is: a gesture. It runs as a
/// task, as a press does, so what it changed draws.
fn run_command(desk: &mut Desk, id: &str, tx: &mut Tx) -> bool {
    if let Some(plugin) = id.strip_prefix(LOG) {
        desk.features.plugin_ui.log = Some(plugin.to_owned());
        return true;
    }
    if let Some(plugin) = id.strip_prefix(OFF) {
        let name = desk
            .features
            .plugin_ui
            .running
            .iter()
            .find(|r| r.found.id == plugin)
            .map(|r| r.found.name.clone());
        desk.features.plugin_ui.turn_off(plugin);
        if let Some(name) = name {
            desk.say(
                crate::desk::NoticeKind::Info,
                format!("Turned off {name} in the window."),
            );
        }
        return true;
    }
    let Some((plugin, command)) = id
        .strip_prefix(COMMAND)
        .and_then(|rest| rest.split_once('/'))
    else {
        return false;
    };
    let ui = &desk.features.plugin_ui;
    let Some(running) = (ui.running.iter()).find(|r| r.found.id == plugin && r.stopped().is_none())
    else {
        return true;
    };
    let run = (running.reg.commands.borrow().iter())
        .find(|c| c.id == command)
        .map(|c| c.run.clone());
    let Some(run) = run else {
        return true;
    };
    let (reg, plugin) = (running.reg.clone(), running.found.id.clone());
    let (_, asked) = reg.during(true, || running.script.spawn_fn(&run, &[], Some(tx)));
    host::apply(desk, &plugin, asked);
    true
}

/// The palette's rows: each running plugin's commands, then one to show
/// each one's log and one to turn each off.
fn palette(desk: &Desk) -> Vec<Item> {
    if !wanted(desk) {
        return Vec::new();
    }
    let ui = &desk.features.plugin_ui;
    let live = ui.running.iter().filter(|r| r.stopped().is_none());
    let commands = live.flat_map(|running| {
        let name = running.found.name.clone();
        let id = running.found.id.clone();
        (running.reg.commands.borrow().iter())
            .map(|command| Item {
                title: command.title.clone(),
                detail: name.clone(),
                kind: "action",
                target: Target::Feature(format!("{COMMAND}{id}/{}", command.id)),
            })
            .collect::<Vec<_>>()
    });
    let logs = ui.running.iter().map(|running| Item {
        title: sheets::log_title(&running.found.name),
        detail: running.found.id.clone(),
        kind: "action",
        target: Target::Feature(format!("{LOG}{}", running.found.id)),
    });
    let off = ui.running.iter().map(|running| Item {
        title: format!("Turn Off {} in the Window", running.found.name),
        detail: running.found.id.clone(),
        kind: "action",
        target: Target::Feature(format!("{OFF}{}", running.found.id)),
    });
    commands.chain(logs).chain(off).collect()
}

/// The plugin UI's seams: the loader and timers each poll, sections in the
/// sidebar, items in the title bar, commands in the palette, and the
/// prompt that turns a plugin on.
pub(crate) struct Hooks;

impl crate::features::Feature for Hooks {
    fn listen(&self, desk: &mut Desk, waker: &Waker) {
        desk.features.plugin_ui.waker = Some(waker.clone());
    }

    fn poll(&self, desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
        poll(desk, clock, tx)
    }

    fn sheet_open(&self, desk: &Desk) -> bool {
        wanted(desk)
            && (!desk.features.plugin_ui.asking.is_empty()
                || sheets::log_open(desk)
                || panel::shown(desk).is_some())
    }

    /// The prompt first, then a log, then a panel.
    fn sheet(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        (view::prompt(desk, t))
            .or_else(|| sheets::log(desk, t))
            .or_else(|| panel::sheet(desk, t))
    }

    fn sheet_key(&self, desk: &mut Desk, event: &KeyEvent, _action: Option<Shortcut>, tx: &mut Tx) {
        if !desk.features.plugin_ui.asking.is_empty() {
            view::prompt_key(desk, event, tx);
        } else if sheets::log_open(desk) {
            sheets::log_key(desk, event);
        } else {
            panel::key(desk, event);
        }
    }

    fn sidebar(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        wanted(desk).then(|| view::sidebar(desk, t)).flatten()
    }

    fn titlebar(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        wanted(desk).then(|| view::status(desk, t)).flatten()
    }

    fn palette(&self, desk: &Desk) -> Vec<Item> {
        palette(desk)
    }

    fn palette_run(&self, desk: &mut Desk, id: &str, tx: &mut Tx) -> bool {
        run_command(desk, id, tx)
    }
}
