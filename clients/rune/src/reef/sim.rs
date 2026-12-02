// style-literals: illustration
//! The reef in motion: the prototype's `step`, the camera, and keeping the
//! fish in step with the fleet.

use std::f32::consts::TAU;

use super::{Bubble, Fish, Mood, Pt, Reef, Ripple, Rng, Spark, band, hash, lerp};
use crate::creature::{self, TIERS};
use crate::playground::{Actor, Scene, Stage, Who, ease};

const MAX_BUBBLES: usize = 320;
/// The most trail motes the legendary creatures leave at once.
const MAX_SPARKS: usize = 240;

/// An agent as the reef needs it: who it is, and its school.
#[derive(Debug, Clone, PartialEq)]
pub struct Swimmer {
    pub who: Who,
    /// Fish with one school swim together: the galaxy's related agents.
    pub school: usize,
    /// Its school's preferred depth in the open water, 0 (top) to 1 ([`super::lane`]).
    pub lane: f32,
}

impl Actor for Fish {
    fn who(&self) -> &Who {
        &self.who
    }
}

impl Scene for Reef {
    type Cast = Swimmer;
    type Actor = Fish;

    fn stage(&self) -> &Stage {
        &self.stage
    }

    fn stage_mut(&mut self) -> &mut Stage {
        &mut self.stage
    }

    fn actors(&self) -> &[Fish] {
        &self.fish
    }

    fn build(&mut self, old: [f32; 2]) {
        self.lay_out(old);
    }

    /// Its form and work, when its machine publishes agent stats.
    fn card(&self, who: &Who) -> Option<String> {
        let w = who.work?;
        let form = creature::form_name(who.tier, super::species(who.species).form);
        Some(format!("Form: {form} · Work: {}", creature::work_line(&w)))
    }

    /// Fish for exactly `swimmers`, keeping each one's place and motion.
    fn cast(&mut self, swimmers: Vec<Swimmer>) {
        let mut old: Vec<Fish> = std::mem::take(&mut self.fish);
        let mut fresh = Vec::new();
        for Swimmer { who, school, lane } in swimmers {
            if let Some(at) = old.iter().position(|f| f.who.id == who.id) {
                let mut f = old.swap_remove(at);
                let mood = who.mood;
                let burst = f.who.mood != mood && mood == Mood::Waiting;
                let grew = creature::levels_up(f.who.work.as_ref(), who.work.as_ref());
                (f.school, f.lane) = (school, lane);
                f.who = who;
                if burst {
                    self.burst(f.x, f.y, 10, 20.0, 40.0);
                }
                if grew {
                    // A gold ring, a glow and bubbles.
                    f.level_up = 1.0;
                    self.burst(f.x, f.y, 14, 30.0, 50.0);
                }
                self.fish.push(f);
            } else {
                fresh.push(self.fish.len());
                self.fish.push(hatch(who, school, lane));
            }
        }
        self.assign_slots();
        for i in fresh {
            self.place(i);
        }
    }

    /// The prototype's `step`, less its demo's random state changes.
    fn act(&mut self, dt: f32) {
        if self.zones.is_empty() {
            return;
        }
        self.swim(dt);
        self.vents(dt);
        self.drift(dt);
    }

    /// The camera closes in on the selected fish.
    fn follow(&mut self, dt: f32) {
        let focus = self.picked().map(|f| [f.x, f.y]);
        self.cam.follow(&self.stage, focus, dt);
    }
}

impl Reef {
    /// `n` bubbles across `wide` points, rising from `vy`: ten as a fish
    /// turns to need you, fourteen as it levels up.
    fn burst(&mut self, x: f32, y: f32, n: usize, wide: f32, vy: f32) {
        let s = self.s;
        for _ in 0..n {
            let (a, b, c) = (self.rng.next(), self.rng.next(), self.rng.next());
            self.bubble(
                x + (a - 0.5) * wide * s,
                y,
                (1.5 + b * 3.0) * s,
                (vy + c * 40.0) * s,
            );
        }
    }

    fn bubble(&mut self, x: f32, y: f32, r: f32, vy: f32) {
        if self.bubbles.len() < MAX_BUBBLES {
            let s = self.rng.next() * TAU;
            self.bubbles.push(Bubble { x, y, r, vy, s });
        }
    }

    /// Each fish swims: working ones school in the open water, the rest
    /// head for their spots; bubbles, ripples and trail motes as they go.
    fn swim(&mut self, dt: f32) {
        for i in 0..self.fish.len() {
            self.swim_one(i, dt);
        }
    }

    fn swim_one(&mut self, i: usize, dt: f32) {
        let s = self.s;
        let f = &self.fish[i];
        let l = f.len(s);
        let zone = self.zone_of(f);
        let z = (zone.l, zone.r);
        let [top, bot] = band(zone, self.surface_y, s);
        let mut acc = self.apart(i, l);
        let max_sp = if f.who.mood == Mood::Working {
            let max_sp = (60.0 + f.cruise * 28.0) * s;
            if let Some([ax, ay]) = self.cohere(i) {
                acc[0] += ax;
                acc[1] += ay;
            }
            let wander = (self.rng.next() - 0.5) * 3.0 * dt;
            self.cruise(i, wander, [top, bot], z, max_sp, &mut acc);
            max_sp
        } else {
            self.home_in(i, &mut acc)
        };
        self.glide(i, acc, max_sp, dt);
        self.trail_spark(i, l, dt);
        self.breathe(i, l, dt);
    }

    /// Fish `i` pushed away from any fish closer than its length and a half.
    fn apart(&self, i: usize, l: f32) -> [f32; 2] {
        let s = self.s;
        let f = &self.fish[i];
        let (mut ax, mut ay) = (0.0, 0.0);
        for (j, g) in self.fish.iter().enumerate() {
            if j == i {
                continue;
            }
            let (dx, dy) = (f.x - g.x, f.y - g.y);
            let (d2, rr) = (dx * dx + dy * dy, l * 1.6);
            if d2 < rr * rr && d2 > 0.01 {
                let d = d2.sqrt();
                let k = (rr - d) / rr;
                ax += dx / d * k * 260.0 * s;
                ay += dy / d * k * 260.0 * s;
            }
        }
        [ax, ay]
    }

    /// Fish `i` pulled to its working schoolmates' middle and heading;
    /// `None` with none in sight.
    fn cohere(&self, i: usize) -> Option<[f32; 2]> {
        let s = self.s;
        let f = &self.fish[i];
        let (mut m, mut cx, mut cy, mut vx, mut vy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (j, g) in self.fish.iter().enumerate() {
            if j == i || g.who.mood != Mood::Working || g.school != f.school {
                continue;
            }
            if (g.x - f.x).hypot(g.y - f.y) < 220.0 * s {
                m += 1.0;
                cx += g.x;
                cy += g.y;
                vx += g.vx;
                vy += g.vy;
            }
        }
        (m > 0.0).then(|| {
            [
                (cx / m - f.x) * 0.8 + (vx / m - f.vx) * 1.3,
                (cy / m - f.y) * 0.8 + (vy / m - f.vy) * 1.3,
            ]
        })
    }

    /// A working fish wanders the open water at its school's depth, kept
    /// inside its zone and moving.
    fn cruise(
        &mut self,
        i: usize,
        wander: f32,
        [top, bot]: [f32; 2],
        z: (f32, f32),
        max_sp: f32,
        acc: &mut [f32; 2],
    ) {
        let s = self.s;
        let f = &mut self.fish[i];
        f.wa += wander;
        acc[0] += f.wa.cos() * 42.0 * s;
        acc[1] += f.wa.sin() * 22.0 * s;
        // Open water only; each school prefers its own depth, so
        // schools stack rather than clump.
        let m = 34.0 * s;
        acc[1] += (lerp(top, bot, 0.15 + 0.7 * f.lane) - f.y) * 0.5;
        if f.x < z.0 + m {
            acc[0] += (z.0 + m - f.x) * 4.0;
        }
        if f.x > z.1 - m {
            acc[0] -= (f.x - (z.1 - m)) * 4.0;
        }
        if f.y < top {
            acc[1] += (top - f.y) * 4.0;
        }
        if f.y > bot {
            acc[1] -= (f.y - bot) * 4.0;
        }
        let sp = f.vx.hypot(f.vy);
        let sp = if sp == 0.0 { 1.0 } else { sp };
        if sp < max_sp * 0.6 {
            acc[0] += f.vx / sp * 50.0 * s;
            acc[1] += f.vy / sp * 50.0 * s;
        }
    }

    /// Any other fish heads for its spot, quicker the more it needs you;
    /// its top speed.
    fn home_in(&self, i: usize, acc: &mut [f32; 2]) -> f32 {
        let s = self.s;
        let f = &self.fish[i];
        let at = self.target_for(f);
        let max_sp = match f.who.mood {
            Mood::Waiting => 125.0,
            Mood::Done => 62.0,
            _ => 42.0,
        } * s;
        let (dx, dy) = (at[0] - f.x, at[1] - f.y);
        let d = dx.hypot(dy);
        let d = if d == 0.0 { 1.0 } else { d };
        let want = max_sp * (d / (90.0 * s)).min(1.0);
        acc[0] += (dx / d * want - f.vx) * 2.6;
        acc[1] += (dy / d * want - f.vy) * 2.6;
        max_sp
    }

    /// Fish `i` moves under `[ax, ay]` up to its tier's top speed, and
    /// turns, tilts and pulses as it goes.
    fn glide(&mut self, i: usize, [ax, ay]: [f32; 2], max_sp: f32, dt: f32) {
        let s = self.s;
        let f = &mut self.fish[i];
        let max_sp = max_sp * TIERS[f.who.tier].speed;
        f.vx += ax * dt;
        f.vy += ay * dt;
        let sp = f.vx.hypot(f.vy);
        if sp > max_sp {
            f.vx *= max_sp / sp;
            f.vy *= max_sp / sp;
        }
        f.x += f.vx * dt;
        f.y += f.vy * dt;
        f.phase += dt * (3.0 + sp / s * 0.1);
        if f.vx.abs() > 5.0 * s {
            f.face = f.vx.signum();
        }
        f.face_s += (f.face - f.face_s) * ease(dt, 7.0);
        let tilt = f.vy.atan2(f.vx.abs().max(10.0 * s)).clamp(-0.55, 0.55);
        f.tilt += (tilt - f.tilt) * ease(dt, 5.0);
        f.pulse = (f.pulse + dt * 0.75) % 1.0;
        f.level_up = (f.level_up - dt * 0.45).max(0.0);
    }

    /// A legendary fish leaves trail motes behind it.
    fn trail_spark(&mut self, i: usize, l: f32, dt: f32) {
        let f = &mut self.fish[i];
        if f.who.tier != 4 {
            return;
        }
        f.mt -= dt;
        if f.mt <= 0.0 && self.sparks.len() < MAX_SPARKS {
            f.mt = 0.07;
            let (x, y, c) = (f.x - f.face * l * 0.45, f.y, f.species.fin);
            let y = y + (self.rng.next() - 0.5) * l * 0.2;
            self.sparks.push(Spark { x, y, a: 1.0, c });
        }
    }

    /// Fish `i` blows bubbles by its mood, and one that needs you near the
    /// surface sends up ripples.
    fn breathe(&mut self, i: usize, l: f32, dt: f32) {
        let s = self.s;
        let f = &mut self.fish[i];
        f.bt -= dt;
        let (mood, fx, fy, face) = (f.who.mood, f.x, f.y, f.face);
        if f.bt <= 0.0 {
            let (nx, ny) = (fx + face * l * 0.48, fy - l * 0.05);
            let a = self.rng.next();
            let b = self.rng.next();
            let gap = match mood {
                Mood::Working => {
                    self.bubble(nx, ny, (1.0 + a * 1.6) * s, (34.0 + b * 20.0) * s);
                    0.45 + self.rng.next() * 0.9
                }
                Mood::Idle => {
                    self.bubble(nx, ny, (2.4 + a * 1.4) * s, 18.0 * s);
                    2.5 + self.rng.next() * 3.0
                }
                _ => 1.0,
            };
            self.fish[i].bt = gap;
        }
        if mood == Mood::Waiting && fy < self.surface_y + 70.0 * s {
            let f = &mut self.fish[i];
            f.rt -= dt;
            if f.rt <= 0.0 {
                f.rt = 1.6;
                self.ripples.push(Ripple {
                    x: fx,
                    a: 0.0,
                    amber: true,
                });
            }
        }
    }

    /// Each reef's vent puffs a run of bubbles now and then.
    fn vents(&mut self, dt: f32) {
        let s = self.s;
        for zi in 0..self.zones.len() {
            let z = &mut self.zones[zi];
            z.vent_next -= dt;
            if z.vent_next <= 0.0 {
                z.vent_left = 6;
                z.vent_gap = 0.0;
                z.vent_next = 4.0 + self.rng.next() * 5.0;
            }
            let z = &mut self.zones[zi];
            if z.vent_left > 0 {
                z.vent_gap -= dt;
                if z.vent_gap <= 0.0 {
                    z.vent_left -= 1;
                    z.vent_gap = 0.14;
                    let x = z.vent_x;
                    let (a, b, c) = (self.rng.next(), self.rng.next(), self.rng.next());
                    let y = self.sand_y(x) - 4.0 * s;
                    self.bubble(
                        x + (a - 0.5) * 6.0 * s,
                        y,
                        (1.5 + b * 2.5) * s,
                        (45.0 + c * 30.0) * s,
                    );
                }
            }
        }
    }

    /// Bubbles rise and pop, ripples spread, motes fade, snow falls, the
    /// background school and the jellies drift.
    fn drift(&mut self, dt: f32) {
        let (s, t) = (self.s, self.stage.t);
        let mut popped = Vec::new();
        let mut bubbles = std::mem::take(&mut self.bubbles);
        bubbles.retain_mut(|b| {
            b.vy += 6.0 * s * dt;
            b.y -= b.vy * dt;
            b.x += (t * 3.0 + b.s).sin() * 12.0 * s * dt;
            let up = b.y < self.wave_y(b.x) + b.r;
            if up && b.r > 2.6 * s {
                popped.push(b.x);
            }
            !up
        });
        self.bubbles = bubbles;
        self.ripples.extend(popped.into_iter().map(|x| Ripple {
            x,
            a: 0.6,
            amber: false,
        }));
        self.ripples.retain_mut(|r| {
            r.a += dt;
            r.a <= 1.8
        });
        self.sparks.retain_mut(|m| {
            m.y -= 6.0 * s * dt;
            m.a -= dt * 0.6;
            m.a > 0.0
        });
        let (w, sy, fy, nt) = (self.stage.w, self.surface_y, self.floor_y, self.stage.nt);
        for p in &mut self.snow {
            p.y += (3.0 + p.r * 3.0) * s * dt;
            p.x += (t * 0.3 + p.s).sin() * 4.0 * s * dt;
            if p.y > fy + 30.0 * s {
                p.y = sy + 4.0;
                p.x = self.rng.next() * w;
            }
            if nt > 0.05
                && self
                    .fish
                    .iter()
                    .any(|f| (f.x - p.x).abs() < 46.0 * s && (f.y - p.y).abs() < 46.0 * s)
            {
                p.g = 1.0;
            }
            p.g *= (-dt * 1.4).exp();
        }
        // The background school: plain boids round a drifting Lissajous goal.
        let gx = w * (0.5 + 0.42 * (t * 0.045).sin());
        let gy = sy + (fy - sy) * (0.42 + 0.16 * (t * 0.083).sin());
        let k = self.amb.len().max(1) as f32;
        let mvx = self.amb.iter().map(|a| a.vx).sum::<f32>() / k;
        let mvy = self.amb.iter().map(|a| a.vy).sum::<f32>() / k;
        for i in 0..self.amb.len() {
            let a = &self.amb[i];
            let mut ax = (gx - a.x) * 0.12 + (mvx - a.vx) * 0.6;
            let mut ay = (gy - a.y) * 0.12 + (mvy - a.vy) * 0.6;
            for (j, b) in self.amb.iter().enumerate() {
                let (dx, dy) = (a.x - b.x, a.y - b.y);
                let d2 = dx * dx + dy * dy;
                if j != i && d2 < 140.0 * s * s && d2 > 0.01 {
                    ax += dx / d2 * 900.0 * s;
                    ay += dy / d2 * 900.0 * s;
                }
            }
            let a = &mut self.amb[i];
            a.vx += ax * dt;
            a.vy += ay * dt;
            let (sp, mx) = (a.vx.hypot(a.vy), 46.0 * s);
            if sp > mx {
                a.vx *= mx / sp;
                a.vy *= mx / sp;
            }
            a.x += a.vx * dt;
            a.y += a.vy * dt;
        }
        for j in &mut self.jellies {
            j.x += j.vx * s * dt;
            if j.x < -60.0 {
                j.x = w + 60.0;
            }
            if j.x > w + 60.0 {
                j.x = -60.0;
            }
        }
    }

    /// World to screen for a layer with parallax `p` (1 is the scene itself).
    pub fn to_screen(&self, p: f32) -> impl Fn(Pt) -> Pt + Copy {
        let z = 1.0 + (self.cam.z - 1.0) * p;
        let cx = self.stage.w / 2.0 + (self.cam.x - self.stage.w / 2.0) * p;
        let cy = self.stage.h / 2.0 + (self.cam.y - self.stage.h / 2.0) * p;
        let (ox, oy) = (self.stage.w / 2.0 - cx * z, self.stage.h / 2.0 - cy * z);
        move |q: Pt| [q[0] * z + ox, q[1] * z + oy]
    }
}

/// A new fish, its looks and rhythm seeded from who it is, already at its tier.
fn hatch(who: Who, school: usize, lane: f32) -> Fish {
    let mut r = Rng::new(hash(&format!("{}{:?}", who.name, who.id)));
    let vx = (r.next() - 0.5) * 40.0;
    let vy = (r.next() - 0.5) * 10.0;
    let phase = r.next() * TAU;
    let lb = 30.0 + r.next() * 12.0;
    let cruise = r.next();
    let face = if r.next() < 0.5 { -1.0 } else { 1.0 };
    Fish {
        species: super::species(who.species),
        who,
        school,
        lane,
        x: 0.0,
        y: 0.0,
        vx,
        vy,
        phase,
        lb,
        cruise,
        face,
        face_s: face,
        tilt: 0.0,
        wa: r.next() * TAU,
        bt: r.next() * 2.0,
        rt: r.next() * 1.6,
        seed: r.next() * TAU,
        pulse: r.next(),
        slot: 0,
        slots: 1,
        k: 1.0,
        level_up: 0.0,
        mt: 0.0,
    }
}
