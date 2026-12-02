//! The chrome every playground view shows over its scene, on the window's
//! tokens: the readout along the foot (the fleet's counts, the next agent
//! that needs you, the picked agent's card and the close button) and the
//! `esc` chip in the titlebar band. Each chip floats over illustration, so
//! it is opaque: the overlay layer at the floating tier (the glass
//! fallback), never a scene colour.

use crate::ui::tokens::Voice;
use phux_design::State;
use phux_protocol::ids::ResourceId;
use rune::{Cx, El, col, el, row, text};

use super::super::badge;
use super::super::tokens::{Paint, Tier, Tokens};
use super::super::{icon_press, icons, keycap, pressable};
use super::labels;
use crate::desk::Desk;
use crate::desk::scene_host::{FleetScene, SceneHost};
use crate::playground::{Mood, Pt};

/// A fleet view's accessibility summary and footer use the same counts.
pub(crate) struct FleetHud {
    key: &'static str,
    name: &'static str,
    hosts: usize,
    agents: usize,
    working: usize,
    waiting: usize,
    done: usize,
    idle: usize,
}

impl FleetHud {
    pub(crate) fn new(
        key: &'static str,
        name: &'static str,
        hosts: usize,
        moods: &(impl ExactSizeIterator<Item = Mood> + Clone),
    ) -> Self {
        let count = |mood| moods.clone().filter(|&current| current == mood).count();
        Self {
            key,
            name,
            hosts,
            agents: moods.len(),
            working: count(Mood::Working),
            waiting: count(Mood::Waiting),
            done: count(Mood::Done),
            idle: count(Mood::Idle),
        }
    }

    pub(crate) fn root<S: FleetScene + 'static>(
        &self,
        host: &SceneHost<S>,
        t: &Tokens,
        cx: &Cx<Desk>,
    ) -> El {
        let ground = t.roles.layer.ground.paint();
        host.night.set(ground.luminance() < 0.5);
        host.still.set(cx.is_reduced_motion());
        el().key(self.key)
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(ground)
            .modal(false, Desk::close_scene::<S>)
            .label(format!(
                "{} with {} agents on {} hosts: {} working, {} need you, {} done, {} idle",
                self.name,
                self.agents,
                self.hosts,
                self.working,
                self.waiting,
                self.done,
                self.idle,
            ))
            .on_layout(|desk: &mut Desk, rect| desk.scene_laid_out::<S>(rect[2], rect[3]))
    }

    /// The readout sits above the foot once laid out, under the titlebar before.
    pub(crate) fn readout<S: FleetScene>(&self, t: &Tokens, h: f32, pick: Option<Picked>) -> El {
        let s = t.space;
        let y = if h > 0.0 {
            h - s.s10 - s.s1
        } else {
            s.titlebar_h + s.s1
        };
        let stats = chip(
            t,
            el().px(s.s3)
                .py(s.s1)
                .min_h(s.pointer_min)
                .items_center()
                .radius(t.radius.full),
        )
        .child(
            text(format!(
                "{} · {} · {} {}",
                plural(self.hosts, "host", "hosts"),
                plural(self.agents, "agent", "agents"),
                self.working,
                State::Working.word().unwrap_or_default(),
            ))
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint()),
        );
        row()
            .absolute(s.s4, y)
            .gap(s.s2)
            .items_center()
            .child(stats)
            .children(
                (self.waiting > 0).then(|| {
                    next_waiting(t, self.key, self.waiting, Desk::scene_next_waiting::<S>)
                }),
            )
            .children(pick.map(|p| picked(t, self.key, p, Desk::open_scene_pick::<S>)))
            .child(close(t, self.key, Desk::close_scene::<S>))
    }
}

/// The picked agent's card: a press shows its terminal.
pub(crate) struct Picked {
    pub name: String,
    pub mood: Mood,
    pub host: String,
    /// Its rank or form and work, when its machine publishes agent stats.
    pub card: Option<String>,
}

/// An agent's circular pointer and accessibility target, in screen points.
pub(crate) fn hit_target<S: FleetScene>(
    id: &ResourceId,
    key: String,
    at: Pt,
    rad: f32,
    label: String,
) -> El {
    let (press, hover) = (id.clone(), id.clone());
    let diameter = 2.0 * rad;
    el().key(key)
        .absolute(at[0] - rad, at[1] - rad)
        .size(diameter, diameter)
        .radius(rad)
        .cursor(rune::Cursor::Pointer)
        .label(label)
        .on_press(move |desk: &mut Desk| desk.scene_press::<S>(press.clone()))
        .on_hover_change(move |desk: &mut Desk, on, _| desk.scene_hover::<S>(hover.clone(), on))
}

/// An opaque chip floating over the scene.
fn chip(t: &Tokens, e: El) -> El {
    let e = e
        .fill(t.roles.layer.overlay.paint())
        .border(t.space.hairline, t.roles.border.base.paint());
    t.elevate(e, Tier::Floating)
}

/// `n` and its noun: the readout's own counts, which the vocabulary has no
/// plural for.
fn plural(n: usize, one: &str, other: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { other })
}

/// Shows the next agent that needs you: needs-you's ink as the fill, its
/// mark and the vocabulary's plural ("1 needs you", "3 need you").
fn next_waiting(t: &Tokens, key: &str, waiting: usize, next: fn(&mut Desk)) -> El {
    let s = t.space;
    let (fill, ink) = labels::count_colors(t);
    let words = phux_design::plural("count.needs_you", waiting as u64)
        .unwrap_or_else(|| format!("{waiting}"));
    pressable(format!("{key}-next-waiting"), t)
        .px(s.s3)
        .py(s.s1)
        .min_h(s.pointer_min)
        .gap(s.s1)
        .items_center()
        .radius(t.radius.full)
        .fill(fill)
        .label("Show the next agent that needs you")
        .on_press(next)
        .child(
            rune::icon(t.status.state(State::NeedsYou).icon, t.icon.size.sm)
                .color(ink)
                .a11y_hidden(),
        )
        .child(text(words).font(t.ty.label.semibold()).color(ink))
}

/// The picked agent: its mark, name, word and machine, then its card; a
/// press (or Return) shows its terminal.
fn picked(t: &Tokens, key: &str, p: Picked, open: fn(&mut Desk)) -> El {
    let s = t.space;
    let line = format!("{} · {} · {}  ↩", p.name, p.mood.word(), p.host);
    chip(
        t,
        pressable(format!("{key}-open"), t)
            .px(s.s3)
            .py(s.s1)
            .gap(s.s2)
            .items_center()
            .radius(t.radius.lg),
    )
    .label(format!("Open {}", p.name))
    .on_press(open)
    .child(badge::mark(t, p.mood.state(), t.icon.size.sm).a11y_hidden())
    .child(
        col()
            .gap(s.s0_5)
            .child(
                text(line)
                    .font(t.ty.label.semibold())
                    .color(t.roles.text.text.paint()),
            )
            .children(
                p.card
                    .map(|c| text(c).font(t.ty.caption).color(t.roles.text.dim.paint())),
            ),
    )
}

/// The view's close button: the one icon button, on a chip so it reads
/// over any scene.
pub(crate) fn close(t: &Tokens, key: &str, close: fn(&mut Desk)) -> El {
    chip(t, el().radius(t.radius.full).center()).child(icon_press(
        &icons::CLOSE,
        "Close",
        format!("{key}-close"),
        t,
        close,
    ))
}

/// A key cap, top right in the titlebar band clear of every view's own
/// chrome: `esc` closes this. Escape lets go of a pick first; a press here
/// always closes.
pub(crate) fn esc_chip(t: &Tokens, close: fn(&mut Desk), right: f32) -> El {
    let s = t.space;
    let top = (s.titlebar_h - s.pointer_min) / 2.0;
    chip(
        t,
        pressable("playground-esc", t)
            .pin(None, Some(top), Some(s.s4 + right), None)
            .min_h(s.pointer_min)
            .pl(s.s1)
            .pr(s.s2)
            .gap(s.s1)
            .items_center()
            .radius(t.radius.sm)
            .continuous_corners(),
    )
    .label("Close, Escape")
    .on_press(close)
    .child(keycap("esc", t))
    .child(
        text("close")
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .a11y_hidden(),
    )
}
