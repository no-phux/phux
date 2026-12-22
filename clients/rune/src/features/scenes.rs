//! Scenes: WGSL fragment programs Rune runs over the whole window
//! (`El::shader`), built in or written by the person and dropped in the
//! `scenes` folder beside `config.toml`.
//!
//! A scene is given the window as a picture and one number, `cover`, and
//! decides every pixel: at 0 it shows the window untouched, at 1 only the
//! ground. Its first use is the cut into and out of the terminal UI
//! (`desk/bare.rs`): the scene covers the window, the window changes under
//! it, and the scene clears over what is there now. `SCENES.md` is what a
//! script is written to.

use std::cell::Cell;
use std::path::PathBuf;
use std::time::Duration;

use rune::{Cx, El, ElementShader, Live, ShaderSpec, Tx};

use crate::desk::Desk;
use crate::num;
use crate::palette::{Item, Target};
use crate::ui::tokens::{Paint, Tokens};

/// Seconds a scene takes to cover the window, and to clear it.
const COVER: f64 = 0.5;
const CLEAR: f64 = 0.55;
/// The least and the most a covered window waits for what comes next, once
/// the round trip it covers waits on nothing more (`Desk::bare_waiting`,
/// which its own deadlines bound): the terminal UI's pane drawn at the size
/// the window fitted it going in, the panes the window came from drawn at
/// theirs coming out (`Desk::bare_settled`). A terminal UI that never draws
/// still shows, late, as it would have.
const HOLD_MIN: f64 = 0.06;
const HOLD_MAX: f64 = 2.0;
/// One frame of a cover on the move, in seconds.
const FRAME: f64 = 0.008;
/// The least a wake is asked for, so a deadline a hair away is not a spin.
const SOON: f64 = 0.01;
/// A script longer than this is not a scene.
const MAX_SOURCE: u64 = 64 * 1024;
/// The palette rows' id prefix, and the row that turns the cut off.
const ROW: &str = "scene:";
const NONE: &str = "none";
/// The scene that plays until the person picks another.
const DEFAULT: &str = "pixels";

const BUILT_IN: [(&str, &str); 3] = [
    ("pixels", include_str!("scenes/pixels.wgsl")),
    ("crt", include_str!("scenes/crt.wgsl")),
    ("melt", include_str!("scenes/melt.wgsl")),
];

pub(crate) struct Hooks;

impl super::Feature for Hooks {
    fn before_poll(&self, desk: &mut Desk) -> bool {
        // A window with no connection has nothing to wait for under a
        // cover, and no terminal UI to stay in.
        if desk.connection.client.is_some() {
            return false;
        }
        desk.features.scenes.cut.take().is_some() | desk.drop_bare()
    }

    fn shutdown(&self, desk: &mut Desk) {
        // The window is closing: the session it made for the terminal UI
        // would otherwise outlive it, attached to the session it showed.
        desk.drop_bare();
    }

    fn poll(&self, desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
        tick(desk, clock, tx)
    }

    fn root(&self, desk: &Desk, root: El, cx: &Cx<Desk>) -> El {
        let scenes = &desk.features.scenes;
        if desk.phone.is_some() {
            return root;
        }
        let t = Tokens::for_window(desk, cx);
        scenes.still.set(t.motion.reduced);
        scenes.bare.measure_band(crate::ui::bare_band(desk, &t, cx));
        let Some(cut) = &scenes.cut else {
            return root;
        };
        let coming = matches!(cut.phase, Phase::Clearing { .. });
        root.shader(
            ElementShader::new(cut.scene.clone())
                .live_f32(&scenes.cover)
                .uniform_f32(if coming { 1.0 } else { 0.0 })
                .uniform_f32(cut.seed)
                .uniform_f32(0.0)
                .uniform_color(t.roles.layer.ground.paint())
                .uniform_color(t.roles.text.text.paint()),
        )
    }

    fn palette(&self, desk: &Desk) -> Vec<Item> {
        if desk.phone.is_some() {
            return Vec::new();
        }
        let chosen = desk.bare_scene().unwrap_or_else(|| DEFAULT.to_owned());
        let mut names: Vec<String> = BUILT_IN
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
        names.extend(scripts().into_iter().map(|(name, _)| name));
        names.push(NONE.to_owned());
        names.dedup();
        let row = |name: String| Item {
            title: format!("Terminal UI Scene: {}", title(&name)),
            detail: if name == chosen { "current" } else { "" }.to_owned(),
            kind: "action",
            target: Target::Feature(format!("{ROW}{name}")),
        };
        names.into_iter().map(row).collect()
    }

    fn palette_run(&self, desk: &mut Desk, id: &str, _: &mut Tx) -> bool {
        let Some(name) = id.strip_prefix(ROW) else {
            return false;
        };
        desk.choose_bare_scene(name);
        true
    }
}

/// A scene's name as a row says it: `crt` is CRT, `my-rain` is My rain.
fn title(name: &str) -> String {
    if name == "crt" {
        return "CRT".to_owned();
    }
    let spaced = name.replace(['-', '_'], " ");
    let mut letters = spaced.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// The scenes folder beside the config file.
fn dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let config = phux_config_core::loader::config_path();
    Some(config.parent()?.join("scenes"))
}

/// The person's scripts, by name: every `NAME.wgsl` in the folder, sorted.
fn scripts() -> Vec<(String, PathBuf)> {
    let Some(entries) = dir().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "wgsl"))
        .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
        .collect();
    found.sort();
    found
}

/// The scene `name` names: a script of the person's first, so a file called
/// `crt.wgsl` replaces the built-in, then a built-in. None for `none`, an
/// unknown name, or a file that can't be a scene.
fn find(name: &str) -> Option<ShaderSpec> {
    if name == NONE {
        return None;
    }
    let script = scripts().into_iter().find(|(known, _)| known == name);
    if let Some((_, path)) = script {
        let small = std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= MAX_SOURCE);
        let source = small
            .then(|| std::fs::read_to_string(&path).ok())
            .flatten()?;
        return Some(ShaderSpec::new(source));
    }
    BUILT_IN
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, source)| ShaderSpec::new(*source))
}

/// Where a cut has got to; each holds the app clock it began at.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Covering { since: f64 },
    Held { since: f64 },
    Clearing { since: f64 },
}

struct Cut {
    scene: ShaderSpec,
    phase: Phase,
    /// Into the terminal UI, not out of it.
    entering: bool,
    /// What the scene's randomness hangs on, so no two cuts fall alike.
    seed: f32,
}

/// The window's scene state: the cut in flight, if any.
pub(crate) struct Scenes {
    cut: Option<Cut>,
    /// 0 with the window clear, 1 with it covered; the scene reads it live.
    cover: Live<f32>,
    /// Reduced motion, as the last view build saw it: nothing plays.
    still: Cell<bool>,
    /// Whether the last poll saw the terminal UI on screen.
    was_up: bool,
    /// What a held cover last saw of what it waits for
    /// (`Desk::bare_cover_mark`).
    mark: u64,
    /// What the bare window keeps beside its round trip (`desk/bare.rs`).
    pub(crate) bare: crate::desk::bare::Aside,
}

impl Default for Scenes {
    fn default() -> Self {
        Self {
            cut: None,
            cover: Live::new(0.0),
            still: Cell::new(false),
            was_up: false,
            mark: 0,
            bare: crate::desk::bare::Aside::default(),
        }
    }
}

impl std::fmt::Debug for Scenes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scenes")
            .field("phase", &self.cut.as_ref().map(|cut| cut.phase))
            .finish_non_exhaustive()
    }
}

impl Scenes {
    /// Whether a cut is playing: the window is not to be changed twice.
    pub(crate) const fn cutting(&self) -> bool {
        self.cut.is_some()
    }

    /// Start covering the window with the scene `name` (the default when
    /// none was chosen), to switch when it is covered. False when nothing
    /// plays (no such scene, reduced motion): the caller switches now.
    pub(crate) fn cover(&mut self, name: Option<&str>, entering: bool, clock: f64) -> bool {
        self.begin(name, Phase::Covering { since: clock }, entering, clock)
    }

    fn begin(&mut self, name: Option<&str>, phase: Phase, entering: bool, clock: f64) -> bool {
        if self.still.get() {
            return false;
        }
        let Some(scene) = find(name.unwrap_or(DEFAULT)) else {
            return false;
        };
        let covered = !matches!(phase, Phase::Covering { .. });
        self.cover.set(if covered { 1.0 } else { 0.0 });
        self.cut = Some(Cut {
            scene,
            phase,
            entering,
            seed: num::narrow(clock.fract() * 1000.0),
        });
        true
    }
}

/// What a poll finds a cut ready to do.
enum Step {
    Wait,
    Cover(f32),
    Switch,
    Clear,
    Done,
}

/// An ease in and out over `t` in 0..=1.
fn ease(t: f64) -> f32 {
    let t = t.clamp(0.0, 1.0);
    num::narrow(t * t * (3.0 - 2.0 * t))
}

fn step(phase: Phase, settled: bool, clock: f64) -> Step {
    match phase {
        Phase::Covering { since } if clock - since >= COVER => Step::Switch,
        Phase::Covering { since } => Step::Cover(ease((clock - since) / COVER)),
        Phase::Held { since } => {
            let waited = clock - since;
            if waited >= HOLD_MAX || (settled && waited >= HOLD_MIN) {
                Step::Clear
            } else {
                Step::Wait
            }
        }
        Phase::Clearing { since } if clock - since >= CLEAR => Step::Done,
        Phase::Clearing { since } => Step::Cover(1.0 - ease((clock - since) / CLEAR)),
    }
}

/// When a held cover is next worth a poll, in seconds: at once after one
/// that saw something move, since the layout that follows measures the
/// panes and nothing else brings a poll after it; else when its hold is
/// over. A cover held over nothing new asks for no frame until then.
fn held_wake(since: f64, settled: bool, moved: bool, clock: f64) -> f64 {
    if moved {
        return FRAME;
    }
    let waited = clock - since;
    let limit = if settled { HOLD_MIN } else { HOLD_MAX };
    (limit - waited).max(SOON)
}

/// What one poll of the scenes asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tick {
    /// The view must be built again: the cut began, changed phase, or
    /// ended, or the chrome went or came back.
    rebuilt: bool,
    /// Seconds until the next poll, when one is needed though nothing
    /// arrives. None while the window waits on nothing: it draws nothing.
    wake: Option<f64>,
}

fn tick(desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
    let tick = advance(desk, clock);
    if let Some(wake) = tick.wake {
        tx.wake_after(Duration::from_secs_f64(wake.max(0.0)));
    }
    tick.rebuilt
}

/// The sooner of two waits.
fn sooner(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Play the cut on, and carry the round trip past a deadline no attached
/// poll acted on.
fn advance(desk: &mut Desk, clock: f64) -> Tick {
    desk.expire_bare();
    // After `open_wanted`: a pane shown this poll loses its chrome this poll.
    let landed = desk.bare_landed();
    // The round trip's deadlines pass though nothing arrives.
    let deadline = desk.bare_wake().map(|left| left.max(SOON));
    let up = desk.bare_shown();
    let was_up = std::mem::replace(&mut desk.features.scenes.was_up, up);
    // The chrome goes and comes back with the round trip's state.
    let chromeless = desk.bare_chromeless();
    let landed = landed | (desk.features.scenes.bare.drew(chromeless) != chromeless);
    // The terminal UI left the screen with no cut playing (a detach, or the
    // person went somewhere else): the window it left comes back the way
    // it would have had the chord taken it there.
    let left = was_up && !up && !desk.features.scenes.cutting();
    let begun = left && {
        let name = desk.bare_scene();
        let held = Phase::Held { since: clock };
        let scenes = &mut desk.features.scenes;
        scenes.begin(name.as_deref(), held, false, clock)
    };
    let waiting = desk.bare_waiting();
    let Some(cut) = &mut desk.features.scenes.cut else {
        return Tick {
            rebuilt: landed,
            wake: deadline,
        };
    };
    if let (Phase::Held { since }, true) = (&mut cut.phase, waiting) {
        // The hold's own clock starts when the round trip stops waiting:
        // the cover stays down for as long as its deadlines allow.
        *since = clock;
    }
    let (entering, phase) = (cut.entering, cut.phase);
    let settled = desk.bare_settled(entering);
    let (rebuilt, wake) = match step(phase, settled, clock) {
        Step::Wait => {
            let mark = desk.bare_cover_mark();
            let moved = std::mem::replace(&mut desk.features.scenes.mark, mark) != mark;
            let held = |since| held_wake(since, settled, moved, clock);
            // A round trip still waiting wakes for its own deadline.
            (false, held_since(phase).filter(|_| !waiting).map(held))
        }
        Step::Cover(by) => {
            desk.features.scenes.cover.set(by);
            (false, Some(FRAME))
        }
        Step::Switch => {
            desk.features.scenes.cover.set(1.0);
            set_phase(&mut desk.features.scenes, Phase::Held { since: clock });
            desk.cut_bare(entering);
            (true, Some(FRAME))
        }
        Step::Clear => {
            set_phase(&mut desk.features.scenes, Phase::Clearing { since: clock });
            (true, Some(FRAME))
        }
        Step::Done => {
            desk.features.scenes.cover.set(0.0);
            desk.features.scenes.cut = None;
            (true, None)
        }
    };
    Tick {
        rebuilt: rebuilt | landed | begun,
        // After a switch the round trip has a deadline it had not before.
        wake: sooner(wake, desk.bare_wake().map(|left| left.max(SOON))),
    }
}

const fn held_since(phase: Phase) -> Option<f64> {
    match phase {
        Phase::Held { since } => Some(since),
        Phase::Covering { .. } | Phase::Clearing { .. } => None,
    }
}

const fn set_phase(scenes: &mut Scenes, phase: Phase) {
    if let Some(cut) = &mut scenes.cut {
        cut.phase = phase;
    }
}

#[cfg(test)]
mod tests;
