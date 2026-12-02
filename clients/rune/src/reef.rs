// style-literals: illustration
//! The reef: the fleet as an aquarium. Each machine is a reef across an even
//! share of the width, each agent a fish of its harness's species that acts
//! out its state: working fish school, one that needs you rises to the
//! surface, a finished one glides home and an idle one rests on the reef.
//! A port of the reference prototype (`phux-reef.html`): its constants, rng
//! and draw order. Pure, in world points (the view's size), so the painter,
//! the camera and the tests read one source.

use crate::num;
use std::f32::consts::TAU;

use crate::creature::{Form, TIERS};
use crate::playground::{
    self, FollowCam, Harness, Mood, Pt, Rgb, Rng, STEP, Scene, Stage, hash, lerp, mix,
};

mod colors;
mod coral;
mod sim;
pub(crate) use colors::Pal;
pub(crate) use coral::{TILE, Zone, caustic_tile, sand_y, zone};
pub(crate) use sim::Swimmer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    Bands,
    Mask,
    Lines,
    Spots,
    Plain,
}

#[derive(Debug, PartialEq)]
pub struct Species {
    pub body: Rgb,
    pub belly: Rgb,
    pub fin: Rgb,
    pub pattern: Pattern,
    pub fat: f32,
    pub tall: f32,
    /// What it becomes at tier 3.
    pub form: Form,
}

pub(crate) const CLAUDE: Species = Species {
    body: playground::CLAUDE.body,
    belly: playground::CLAUDE.belly,
    fin: playground::CLAUDE.fin,
    pattern: Pattern::Bands,
    fat: 1.0,
    tall: 0.9,
    form: Form::of(playground::CLAUDE.harness),
};
pub(crate) const CODEX: Species = Species {
    body: playground::CODEX.body,
    belly: playground::CODEX.belly,
    fin: playground::CODEX.fin,
    pattern: Pattern::Mask,
    fat: 1.05,
    tall: 0.8,
    form: Form::of(playground::CODEX.harness),
};
pub(crate) const OPENCODE: Species = Species {
    body: playground::OPENCODE.body,
    belly: playground::OPENCODE.belly,
    fin: playground::OPENCODE.fin,
    pattern: Pattern::Lines,
    fat: 1.3,
    tall: 1.7,
    form: Form::of(playground::OPENCODE.harness),
};
pub(crate) const GEMINI: Species = Species {
    body: playground::GEMINI.body,
    belly: playground::GEMINI.belly,
    fin: playground::GEMINI.fin,
    pattern: Pattern::Spots,
    fat: 0.88,
    tall: 0.7,
    form: Form::of(playground::GEMINI.harness),
};
/// Every other harness, and an agent that never said which it is.
pub(crate) const OTHER: Species = Species {
    body: playground::OTHER.body,
    belly: playground::OTHER.belly,
    fin: playground::OTHER.fin,
    pattern: Pattern::Plain,
    fat: 0.95,
    tall: 0.8,
    form: Form::of(playground::OTHER.harness),
};

/// The fish of a harness's species.
pub(crate) const fn species(of: &playground::Species) -> &'static Species {
    match of.harness {
        Harness::Claude => &CLAUDE,
        Harness::Codex => &CODEX,
        Harness::OpenCode => &OPENCODE,
        Harness::Gemini => &GEMINI,
        Harness::Other => &OTHER,
    }
}

/// How much smaller fish are drawn in a reef of `n`, so a crowd stays readable.
pub(crate) fn fish_scale(n: usize) -> f32 {
    if n > 8 {
        (8.0 / n as f32).sqrt().max(0.55)
    } else {
        1.0
    }
}

/// A school's lane, 0 to 1, from its key: schools prefer their own depths.
/// The rng's first draw, as raw FNV-1a clusters keys that end alike.
pub(crate) fn lane(key: &str) -> f32 {
    Rng::new(hash(key)).next()
}

#[derive(Debug, Clone)]
pub struct Ray {
    pub x: f32,
    pub w: f32,
    pub skew: f32,
    pub ph: f32,
    pub sp: f32,
}

#[derive(Debug, Clone)]
pub struct Kelp {
    pub x: f32,
    pub h: f32,
    pub seed: f32,
    pub w: f32,
    /// At the outer edges, over everything.
    pub front: bool,
    pub back: bool,
}

#[derive(Debug, Clone)]
pub struct Pebble {
    pub x: f32,
    pub dy: f32,
    pub rx: f32,
    pub sh: f32,
}

#[derive(Debug, Clone)]
pub struct Star {
    pub at: Pt,
    pub r: f32,
    pub tw: f32,
}

/// Where a fish swims to in its reef: the mood's target, prototype `targetFor`.
/// Slot `slot` of `slots` spreads fish of one mood in one reef; `t` is scene time.
pub(crate) fn target(
    mood: Mood,
    z: &Zone,
    [slot, slots]: [usize; 2],
    seed: f32,
    t: f32,
    s: f32,
    surface_y: f32,
) -> Pt {
    if mood == Mood::Waiting {
        // Across the whole reef; tags closer than 96 pt stagger in two rows.
        let gap = z.w * 0.84 / slots as f32;
        let row = if gap < 96.0 * s { slot % 2 } else { 0 };
        return [
            z.l + z.w * 0.08 + gap * (slot as f32 + 0.5),
            surface_y + (30.0 + row as f32 * 50.0) * s + (t * 1.6 + seed).sin() * 3.0 * s,
        ];
    }
    // Done and idle spread evenly across the reef's width, above the coral.
    let x = z.l + z.w * (0.12 + 0.76 * (slot as f32 + 0.5) / slots as f32);
    if mood == Mood::Done {
        let open = z.canopy - surface_y;
        return [
            x + (t * 0.35 + seed).sin() * 10.0 * s,
            z.canopy - (56.0 * s).max(open * 0.2) + (t * 0.7 + seed).sin() * 5.0 * s,
        ];
    }
    [
        x + (t * 0.25 + seed).sin() * 6.0 * s,
        z.canopy - 16.0 * s + (t * 0.5 + seed).sin() * 2.0 * s,
    ]
}

/// The open water working fish keep to in `z`, top and bottom: under the
/// surface and well above the coral.
pub(crate) fn band(z: &Zone, surface_y: f32, s: f32) -> [f32; 2] {
    let open = z.canopy - surface_y;
    [surface_y + 70.0 * s, z.canopy - (70.0 * s).max(open * 0.28)]
}

/// An agent as a fish: who it is, and how it moves.
#[derive(Debug, Clone)]
pub struct Fish {
    pub who: playground::Who,
    pub species: &'static Species,
    /// Fish with one school swim together: the galaxy's related agents.
    pub school: usize,
    /// Its school's preferred depth in the open water, 0 (top) to 1 ([`lane`]).
    pub lane: f32,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub phase: f32,
    /// Base length, before the scene scale and the reef's crowd scale.
    pub lb: f32,
    pub cruise: f32,
    pub face: f32,
    pub face_s: f32,
    pub tilt: f32,
    pub wa: f32,
    pub bt: f32,
    pub rt: f32,
    pub seed: f32,
    pub pulse: f32,
    pub slot: usize,
    pub slots: usize,
    /// The crowd scale of its reef ([`fish_scale`]).
    pub k: f32,
    /// The burst left of its last level-up (1 to 0), and the time to its
    /// next trail mote.
    pub level_up: f32,
    pub mt: f32,
}

impl Fish {
    /// Its drawn length at scene scale `s`.
    pub fn len(&self, s: f32) -> f32 {
        self.lb * s * self.k * TIERS[self.who.tier].size
    }
}

/// A glowing mote a legendary creature leaves behind, rising as it fades.
#[derive(Debug, Clone)]
pub struct Spark {
    pub x: f32,
    pub y: f32,
    pub a: f32,
    pub c: Rgb,
}

#[derive(Debug, Clone)]
pub struct Bubble {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub vy: f32,
    pub s: f32,
}

#[derive(Debug, Clone)]
pub struct Ripple {
    pub x: f32,
    pub a: f32,
    pub amber: bool,
}

#[derive(Debug, Clone)]
pub struct Snow {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub s: f32,
    /// Lit by a passing fish at night, fading.
    pub g: f32,
}

/// One of the background school.
#[derive(Debug, Clone)]
pub struct Mote {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
}

#[derive(Debug, Clone)]
pub struct Jelly {
    pub x: f32,
    pub by: f32,
    pub s: f32,
    pub ph: f32,
    pub vx: f32,
}

/// The whole aquarium: layout, creatures and camera.
#[derive(Debug, Clone)]
pub struct Reef {
    pub stage: Stage,
    /// Scene scale.
    pub s: f32,
    pub surface_y: f32,
    pub floor_y: f32,
    pub zones: Vec<Zone>,
    pub rays: Vec<Ray>,
    pub kelp: Vec<Kelp>,
    pub far_a: Vec<Pt>,
    pub far_b: Vec<Pt>,
    pub pebbles: Vec<Pebble>,
    pub stars: Vec<Star>,
    pub fish: Vec<Fish>,
    pub bubbles: Vec<Bubble>,
    pub ripples: Vec<Ripple>,
    pub snow: Vec<Snow>,
    pub amb: Vec<Mote>,
    pub jellies: Vec<Jelly>,
    pub sparks: Vec<Spark>,
    pub cam: FollowCam,
    pub(crate) rng: Rng,
}

impl Default for Reef {
    fn default() -> Self {
        Self {
            stage: Stage::default(),
            s: 1.0,
            surface_y: 0.0,
            floor_y: 0.0,
            zones: Vec::new(),
            rays: Vec::new(),
            kelp: Vec::new(),
            far_a: Vec::new(),
            far_b: Vec::new(),
            pebbles: Vec::new(),
            stars: Vec::new(),
            fish: Vec::new(),
            bubbles: Vec::new(),
            ripples: Vec::new(),
            snow: Vec::new(),
            amb: Vec::new(),
            jellies: Vec::new(),
            sparks: Vec::new(),
            cam: FollowCam::default(),
            rng: Rng::new(0x5EEF),
        }
    }
}

/// A far ridge of the sea floor `amp` tall over `base`, every 18 points
/// from just off the left edge to just off the right.
fn ridge(r: &mut Rng, [w, floor_y, s]: [f32; 3], amp: f32, base: f32) -> Vec<Pt> {
    let p = [r.next() * 6.0, r.next() * 6.0, r.next() * 6.0];
    // More than enough points; `take_while` stops at the edge.
    let cap = num::sat_usize((w + 120.0) / 18.0) + 1;
    (0..=cap)
        .map(|k| -60.0 + 18.0 * k as f32)
        .take_while(|x| *x <= w + 60.0)
        .map(|x| {
            let wob = (x * 0.013 + p[0]).sin() * 0.5
                + (x * 0.031 + p[1]).sin() * 0.32
                + (x * 0.071 + p[2]).sin() * 0.18;
            [x, floor_y - s * (base + amp * wob)]
        })
        .collect()
}

impl Reef {
    /// The surface at `x`, waving.
    pub fn wave_y(&self, x: f32) -> f32 {
        let (t, s) = (self.stage.t, self.s);
        self.surface_y
            + (x * 0.011 + t * 1.1).sin() * 3.0 * s
            + (x * 0.027 - t * 0.8).sin() * 1.6 * s
    }

    /// The sand at `x`.
    pub fn sand_y(&self, x: f32) -> f32 {
        sand_y(x, self.floor_y, self.s)
    }

    pub fn pal(&self) -> Pal {
        Pal::at(self.stage.nt)
    }

    pub fn zone_of(&self, f: &Fish) -> &Zone {
        &self.zones[self.stage.host_at(f.who.host)]
    }

    /// The fish's target, prototype `targetFor`.
    pub fn target_for(&self, f: &Fish) -> Pt {
        let z = self.zone_of(f);
        target(
            f.who.mood,
            z,
            [f.slot, f.slots],
            f.seed,
            self.stage.t,
            self.s,
            self.surface_y,
        )
    }

    /// Lay the scene out at the stage's size for its machines, the
    /// prototype's `layout`: zones split the width evenly in order.
    pub(crate) fn lay_out(&mut self, [old_w, old_h]: [f32; 2]) {
        let (w, h) = (self.stage.w, self.stage.h);
        let hosts = self.stage.hosts.clone();
        let s = ((w / 1200.0).min(h / 780.0) * 1.1).clamp(0.55, 1.25);
        self.s = s;
        self.surface_y = if w < 640.0 {
            (h * 0.19).max(150.0)
        } else {
            (h * 0.12).max(64.0)
        };
        self.floor_y = h * 0.83;
        let n = hosts.len();
        let zw = w / n as f32;
        self.zones = hosts
            .iter()
            .enumerate()
            .map(|(i, (host, known))| zone(host, *known, i, zw, s, self.floor_y))
            .collect();
        let r = &mut Rng::new(99);
        self.rays = (0..8)
            .map(|k| Ray {
                x: (k as f32 + 0.5) / 8.0 * w + (r.next() - 0.5) * w * 0.08,
                w: (36.0 + r.next() * 70.0) * s,
                skew: (50.0 + r.next() * 90.0) * s,
                ph: r.next() * TAU,
                sp: 0.2 + r.next() * 0.3,
            })
            .collect();
        self.kelp.clear();
        for i in 0..=n {
            for k in 0..3 {
                self.kelp.push(Kelp {
                    x: zw * i as f32 + (r.next() - 0.5) * 70.0 * s,
                    h: (self.floor_y - self.surface_y) * (0.42 + r.next() * 0.42),
                    seed: r.next() * TAU,
                    w: (2.2 + r.next() * 1.6) * s,
                    front: (i == 0 || i == n) && k == 0,
                    back: k == 2,
                });
            }
        }
        let ground = [w, self.floor_y, s];
        self.far_b = ridge(r, ground, 70.0, 120.0);
        self.far_a = ridge(r, ground, 50.0, 60.0);
        self.pebbles = (0..num::sat_usize((w / 22.0).round()))
            .map(|_| Pebble {
                x: r.next() * w,
                dy: r.next(),
                rx: (1.5 + r.next() * 3.0) * s,
                sh: r.next(),
            })
            .collect();
        let sy = self.surface_y;
        self.stars = (0..70)
            .map(|_| Star {
                at: [r.next() * w, r.next() * sy * 0.85],
                r: 0.4 + r.next() * 1.1,
                tw: r.next() * TAU,
            })
            .collect();
        self.seed_creatures();
        if old_w > 0.0 {
            let (kx, ky) = (w / old_w, h / old_h);
            for f in &mut self.fish {
                f.x *= kx;
                f.y *= ky;
            }
            for p in &mut self.snow {
                p.x *= kx;
                p.y *= ky;
            }
            for a in &mut self.amb {
                a.x *= kx;
                a.y *= ky;
            }
            for b in &mut self.bubbles {
                b.x *= kx;
                b.y *= ky;
            }
        } else {
            self.cam = FollowCam::whole(w, h);
            for i in 0..self.fish.len() {
                self.place(i);
            }
            // The prototype's warm-up: the scene opens already alive.
            for _ in 0..150 {
                self.step(STEP);
            }
        }
        self.assign_slots();
    }

    /// Snow, the background school and the jellies, once.
    fn seed_creatures(&mut self) {
        let (w, h, sy, fy) = (self.stage.w, self.stage.h, self.surface_y, self.floor_y);
        let r = &mut self.rng;
        if self.snow.is_empty() {
            self.snow = (0..150)
                .map(|_| Snow {
                    x: r.next() * w,
                    y: sy + r.next() * (h - sy),
                    r: 0.4 + r.next() * 1.6,
                    s: r.next() * TAU,
                    g: 0.0,
                })
                .collect();
        }
        if self.amb.is_empty() {
            self.amb = (0..34)
                .map(|_| Mote {
                    x: w * 0.3 + r.next() * 120.0,
                    y: h * 0.45 + r.next() * 60.0,
                    vx: 20.0,
                    vy: 0.0,
                })
                .collect();
        }
        if self.jellies.is_empty() {
            self.jellies = (0..3)
                .map(|i| Jelly {
                    x: (i as f32 + 0.3) / 3.0 * w,
                    by: sy + (fy - sy) * (0.3 + r.next() * 0.25),
                    s: 0.7 + r.next() * 0.5,
                    ph: r.next() * TAU,
                    vx: if r.next() < 0.5 { -1.0 } else { 1.0 } * (4.0 + r.next() * 4.0),
                })
                .collect();
        }
    }

    /// Put fish `i` where its mood keeps it: a working one anywhere in its
    /// reef's water, the rest at their targets.
    pub(crate) fn place(&mut self, i: usize) {
        if self.zones.is_empty() {
            return;
        }
        let s = self.s;
        let (l, r, canopy) = {
            let z = self.zone_of(&self.fish[i]);
            (z.l + 50.0 * s, z.r - 50.0 * s, z.canopy)
        };
        if self.fish[i].who.mood == Mood::Working {
            let (a, b) = (self.rng.next(), self.rng.next());
            let (top, bot) = (self.surface_y + 100.0 * s, canopy - 120.0 * s);
            self.fish[i].x = lerp(l, r, a);
            self.fish[i].y = lerp(top, bot, b);
        } else {
            let at = self.target_for(&self.fish[i]);
            self.fish[i].x = at[0];
            self.fish[i].y = at[1];
        }
    }

    /// Spread fish of one mood in one reef over their slots, and scale each
    /// reef's fish by its crowd.
    pub fn assign_slots(&mut self) {
        let mut groups: std::collections::HashMap<(usize, Mood), usize> =
            std::collections::HashMap::new();
        let mut per_reef: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::new();
        for f in &mut self.fish {
            let n = groups.entry((f.who.host, f.who.mood)).or_default();
            f.slot = *n;
            *n += 1;
            *per_reef.entry(f.who.host).or_default() += 1;
        }
        for f in &mut self.fish {
            f.slots = groups[&(f.who.host, f.who.mood)];
            f.k = fish_scale(per_reef[&f.who.host]);
        }
    }
}

#[cfg(test)]
mod tests;
