// style-literals: illustration (the selection ring is the shell's own white)
//! What every fleet view (hive, kitchen, pitch, pit lane, reef) draws round
//! its scene's art, written once: the root and its empty case, the selection
//! ring, name pills, the agents' press targets and the readout. A view
//! paints its art and says where each agent is ([`Body`]); the rest follows
//! from [`FleetScene`], so no two views can treat an agent differently.

use rune::{Cx, El, el};

use super::super::Tokens;
use super::hud::{FleetHud, Picked, hit_target};
use super::labels;
use super::pen::rgba;
use crate::desk::Desk;
use crate::desk::scene_host::{FleetScene, SceneHost};
use crate::playground::{Actor, Mood, Pt, Scene, Who};

/// The least radius a press finds an agent by, before the slop round it.
const MIN_HIT: f32 = 10.0;
const HIT_SLOP: f32 = 8.0;
/// The selection ring's gap outside an agent's body.
const RING_GAP: f32 = 7.0;
/// A pill's gap above an agent's body.
const PILL_GAP: f32 = 14.0;
/// The most pills a pill moves past, each way, to keep clear of them.
const PILL_TRIES: usize = 6;

/// An agent where a view draws it, in screen points: its centre and its
/// body's radius.
pub(crate) struct Body<'a> {
    pub who: &'a Who,
    pub at: Pt,
    pub r: f32,
}

/// A fleet view: `art` paints the scene onto the root and says where each
/// agent is; the selection ring, pills, press targets and readout go over
/// it. Before the scene has a layout the view is the root and readout alone.
pub(crate) fn frame<'a, S: FleetScene + 'static>(
    host: &'a SceneHost<S>,
    t: &Tokens,
    cx: &Cx<Desk>,
    art: impl FnOnce(El) -> (El, Vec<Body<'a>>),
) -> El {
    let scene = &host.scene;
    let moods = scene.actors().iter().map(|a| a.who().mood);
    let hud = FleetHud::new(S::KEY, S::NAME, scene.stage().hosts.len(), &moods);
    let root = hud.root(host, t, cx);
    if !scene.stage().laid_out() {
        return root.child(foot(scene, &hud, t));
    }
    let (root, bodies) = art(root);
    let w = scene.stage().w;
    root.children(selection_ring::<S>(scene, &bodies))
        .children(pills::<S>(scene, &bodies, w, t))
        .children(bodies.iter().map(|b| target::<S>(scene, b)))
        .child(foot(scene, &hud, t))
}

/// The shell's selection ring round the picked agent: white dashes turning.
fn selection_ring<S: FleetScene>(scene: &S, bodies: &[Body<'_>]) -> Option<El> {
    let picked = scene.stage().selected.as_ref()?;
    let b = bodies.iter().find(|b| &b.who.id == picked)?;
    let rad = b.r + RING_GAP;
    Some(
        el().key(format!("{}-ring", S::KEY))
            .absolute(b.at[0] - rad, b.at[1] - rad)
            .size(2.0 * rad, 2.0 * rad)
            .radius(rad)
            .border(2.0, rgba([255.0; 3], 1.0))
            .border_dash(5.0, 4.0)
            .border_dash_phase(-scene.stage().t * 20.0)
            .inert(),
    )
}

/// An agent's press target: its body, at least [`MIN_HIT`] round, and slop.
fn target<S: FleetScene + 'static>(scene: &S, b: &Body<'_>) -> El {
    let who = b.who;
    let host = scene.stage().host_name(who.host);
    hit_target::<S>(
        &who.id,
        format!("{}-agent-{:?}", S::KEY, who.id),
        b.at,
        b.r.max(MIN_HIT) + HIT_SLOP,
        format!("{}, {}, {host}", who.name, who.mood.word()),
    )
}

/// Whether an agent shows its name: always when it needs you, else while
/// picked or under the pointer.
fn named(scene: &impl Scene, who: &Who) -> bool {
    let stage = scene.stage();
    who.mood == Mood::Waiting
        || stage.selected.as_ref() == Some(&who.id)
        || stage.hovered.as_ref() == Some(&who.id)
}

/// Name pills over the agents that show their names, the lowest first so
/// stacks grow up from them.
fn pills<S: FleetScene>(scene: &S, bodies: &[Body<'_>], w: f32, t: &Tokens) -> Vec<El> {
    let mut shown: Vec<&Body<'_>> = bodies.iter().filter(|b| named(scene, b.who)).collect();
    shown.sort_by(|a, b| b.at[1].total_cmp(&a.at[1]));
    let words: Vec<(String, bool)> = shown.iter().map(|b| words(b.who)).collect();
    let wants: Vec<(Pt, f32)> = (shown.iter().zip(&words))
        .map(|(b, (text, needs_you))| {
            let width = labels::tag_w(t, text.chars().count(), *needs_you);
            ([b.at[0], b.at[1] - b.r - PILL_GAP], width)
        })
        .collect();
    let h = labels::tag_h(t);
    (shown.iter().zip(words).zip(place_pills(&wants, w, h)))
        .map(|((b, (text, needs_you)), [x, y])| {
            labels::name_tag(t, text, needs_you)
                .key(format!("{}-pill-{:?}", S::KEY, b.who.id))
                .absolute(x, y - h / 2.0)
        })
        .collect()
}

/// A pill's words: the name, and needs-you's word when it needs you.
fn words(who: &Who) -> (String, bool) {
    if who.mood == Mood::Waiting {
        (format!("{} · {}", who.name, Mood::Waiting.word()), true)
    } else {
        (who.name.clone(), false)
    }
}

/// Left edges and centre heights for pills `h` tall, each `(at, width)`
/// wanted centred on `at`, lowest first: kept inside a view `view_w` wide,
/// each moved up past the pills already placed, as the prototype's `pill`;
/// where the view's top runs out, down instead.
pub(crate) fn place_pills(wants: &[(Pt, f32)], view_w: f32, h: f32) -> Vec<Pt> {
    let mut placed: Vec<[f32; 3]> = Vec::new();
    for &([cx, base], w) in wants {
        let x = (cx - w / 2.0).clamp(6.0, (view_w - w - 6.0).max(6.0));
        let free = |y: f32| {
            !placed
                .iter()
                .any(|p| (p[1] - y).abs() < h + 2.0 && x < p[0] + p[2] + 4.0 && p[0] < x + w + 4.0)
        };
        let row = |i: usize| i as f32 * (h + 3.0);
        let up = (0..=PILL_TRIES).map(|i| base - row(i));
        let down = (1..=PILL_TRIES).map(|i| base + row(i));
        let y = up
            .take_while(|y| *y >= h / 2.0 + 4.0)
            .chain(down)
            .find(|y| free(*y))
            .unwrap_or(base);
        placed.push([x, y, w]);
    }
    placed.into_iter().map(|[x, y, _]| [x, y]).collect()
}

/// The readout, with the picked agent's card.
fn foot<S: FleetScene>(scene: &S, hud: &FleetHud, t: &Tokens) -> El {
    let stage = scene.stage();
    let picked = scene.picked().map(|a| {
        let who = a.who();
        Picked {
            name: who.name.clone(),
            mood: who.mood,
            host: stage.host_name(who.host).to_owned(),
            card: scene.card(who),
        }
    });
    hud.readout::<S>(t, stage.h, picked)
}

/// Full day or full night is one layer; only the dusk between blends.
/// `paint(true)` is the night layer.
pub(crate) fn day_night(nt: f32, mut paint: impl FnMut(bool) -> El) -> Vec<El> {
    let mut layers = Vec::new();
    if nt < 0.99 {
        layers.push(paint(false));
    }
    if nt > 0.01 {
        let night = paint(true);
        layers.push(if nt < 0.99 { night.opacity(nt) } else { night });
    }
    layers
}

#[cfg(test)]
mod tests {
    #[test]
    fn close_pills_stack_upward_and_stay_in_view() {
        let spots = super::place_pills(
            &[
                ([100.0, 200.0], 80.0),
                ([110.0, 200.0], 80.0),
                ([400.0, 200.0], 80.0),
                ([2.0, 50.0], 80.0),
            ],
            500.0,
            19.0,
        );
        assert_eq!(spots[0], [60.0, 200.0]);
        assert_eq!(spots[1], [70.0, 178.0], "nudged up one pill");
        assert_eq!(spots[2], [360.0, 200.0], "clear of the others");
        assert_eq!(spots[3], [6.0, 50.0], "kept inside the view");
    }

    #[test]
    fn a_pill_at_the_top_stacks_downward() {
        let spots =
            super::place_pills(&[([100.0, 14.0], 80.0), ([100.0, 14.0], 80.0)], 500.0, 19.0);
        assert_eq!(spots[0], [60.0, 14.0]);
        assert_eq!(spots[1], [60.0, 36.0], "no room above: below instead");
    }
}
