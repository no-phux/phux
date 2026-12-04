// style-literals: illustration
//! The galaxy command center: the fleet as a core inside a ticked bezel with
//! a radar sweep, each machine a wireframe planet on one orbit, and the
//! connected machine's agents as state nodes on rings round it. Beams carry
//! pulses outward; related agents (one session, or one project) are joined by
//! a bowed beam. Drag pans, the wheel pans (zooms with ⌘ or Ctrl), a pinch
//! zooms, a double click or [ FIT ] fits it all again. A press on an agent
//! shows its terminal; one on a planet flies to it.

mod sky;
#[cfg(test)]
mod tests;

use crate::ui::Paint;
use rune::{Color, Cx, El, LineCap, Shape, TextStyle, canvas, col, el, row, text};

use self::sky::{Grown, Sky, State};
use super::playground as hud;
use super::state_marks::mark_color;
use super::{Tokens, pressable};

const TITLEBAR_H: f32 = phux_design::tokens::SPACE.titlebar_h;
/// How far under a star its name starts, past the star's own drawing:
/// illustration geometry, as the star's size is.
const NAME_DROP: f32 = 40.0;
use crate::activity::Mark;
use crate::creature;
use crate::desk::Desk;
use crate::desk::galaxy::{Agent, Machine};
use crate::galaxy::{self, Camera, Detail, Kin, Plan, Pt};
use crate::ui::Cover;

const NAME: TextStyle = TextStyle::new(11.0, 500.0).mono();
const WORD: TextStyle = TextStyle::new(9.5, 600.0).mono().tracking(1.5);
const HOST: TextStyle = TextStyle::new(11.0, 650.0).mono().tracking(1.5);
const META: TextStyle = TextStyle::new(9.0, 500.0).mono().tracking(1.2);
const EYEBROW: TextStyle = TextStyle::new(10.0, 650.0).mono().tracking(2.0);
const STATS: TextStyle = TextStyle::new(11.0, 500.0).mono().tracking(1.0);
const BUTTON: TextStyle = TextStyle::new(11.0, 650.0).mono().tracking(1.5);

pub(super) fn view(desk: &Desk, p: &Tokens, cx: &Cx<Desk>) -> El {
    desk.galaxy.still.set(cx.is_reduced_motion());
    let planets = desk.fleet_machines();
    let plan = Desk::galaxy_plan(&planets);
    let camera = desk.galaxy.camera;
    let time = desk.galaxy_time();
    let waiting = planets
        .iter()
        .flat_map(|planet| &planet.agents)
        .filter(|star| star.mark.needs_you())
        .count();
    // Needs-you's tone: the galaxy's one status colour of its own.
    let needs = p.status.tone(phux_design::Tone::NeedsYou).ink;
    let light = if waiting > 0 {
        needs
    } else {
        p.roles.accent.accent_text.paint()
    };
    let placed = place(&planets, &plan, time);
    let scene = Scene {
        desk,
        p,
        planets: &planets,
        plan: &plan,
        placed: &placed,
        camera,
        time,
        light,
        needs,
        waiting,
    };
    let shape = scene.sky();
    // Labels stack by what matters: calm agents, then planet names on their
    // own ground (a busy machine always has agents near its name), then the
    // agents that need you, which nothing covers.
    let names = scene.planet_names();
    let (labels, urgent) = scene.star_labels(Detail::at(camera.scale));
    frame(shape, p)
        .children(labels)
        .children(names)
        .children(urgent)
        .child(scene.stats())
        .child(scene.actions())
}

/// Where every agent is this frame: its machine, its index there, its point.
fn place(planets: &[Machine], plan: &Plan, time: f32) -> Vec<(usize, usize, Pt)> {
    planets
        .iter()
        .zip(&plan.systems)
        .enumerate()
        .flat_map(|(at, (planet, system))| {
            planet
                .agents
                .iter()
                .enumerate()
                .map(move |(i, star)| (at, i, system.point(i, time, star.mark == Mark::Working)))
        })
        .collect()
}

/// One frame of the galaxy: the fleet, its layout and the colours it shows.
struct Scene<'a> {
    desk: &'a Desk,
    p: &'a Tokens,
    planets: &'a [Machine],
    plan: &'a Plan,
    placed: &'a [(usize, usize, Pt)],
    camera: Camera,
    time: f32,
    light: Color,
    needs: Color,
    waiting: usize,
}

impl Scene<'_> {
    fn star(&self, at: usize, i: usize) -> &Agent {
        &self.planets[at].agents[i]
    }

    /// The whole sky, back to front, with the view's corner brackets.
    fn sky(&self) -> Shape {
        let (p, plan, time) = (self.p, self.plan, self.time);
        let ground_light = crate::theme::on_fill(p.roles.layer.ground.paint()) != Color::WHITE;
        let mut sky = Sky {
            camera: self.camera,
            shape: Shape::new(),
            light: ground_light,
        };
        let rim = plan.bezel();
        sky = sky
            .dust(plan.core, rim, time, p.roles.text.dim.paint())
            .bezel(
                plan.core,
                rim,
                time,
                self.light,
                (self.waiting > 0).then_some(self.needs),
            );
        sky = sky.orbits(plan, p.roles.border.base.paint());
        let tints = self.tints();
        for ((planet, system), tint) in self.planets.iter().zip(&plan.systems).zip(&tints) {
            sky = sky.beam(plan.core, system.centre, time, *tint, planet.online);
        }
        sky = self.kin_beams(sky);
        let (mut sky, picked_at) = self.agent_beams(sky);
        for ((planet, system), tint) in self.planets.iter().zip(&plan.systems).zip(&tints) {
            sky = sky.planet(system.centre, time, *tint, planet.online);
        }
        sky = self.nodes(sky);
        if let Some(point) = picked_at {
            sky = sky.reticle(plan.core, point, time, p.roles.text.text.paint());
        }
        sky = sky.core(plan.core, time, self.light);
        let [w, h] = self.desk.galaxy.viewport;
        corners(sky.shape, w, h, self.light.alpha(0.5))
    }

    /// Each machine in its own colour; amber while it needs you, dim offline.
    fn tints(&self) -> Vec<Color> {
        let p = self.p;
        self.planets
            .iter()
            .map(|planet| match planet {
                _ if !planet.online => p.roles.text.dim.paint(),
                _ if planet.agents.iter().any(|star| star.mark.needs_you()) => self.needs,
                _ => crate::host_color::on(&planet.name, p.roles.layer.ground.paint()),
            })
            .collect()
    }

    /// Bowed beams between related agents: one session, or one project.
    fn kin_beams(&self, mut sky: Sky) -> Sky {
        let kin: Vec<Kin<'_>> = self
            .placed
            .iter()
            .map(|&(at, i, _)| {
                let star = self.star(at, i);
                Kin {
                    host: &self.planets[at].name,
                    session: &star.session,
                    project: star.project.as_deref(),
                }
            })
            .collect();
        for (a, b) in galaxy::related(&kin) {
            sky = sky.kin(
                self.placed[a].2,
                self.placed[b].2,
                self.plan.core,
                self.time,
                self.p.roles.accent.accent_text.paint(),
            );
        }
        sky
    }

    /// A beam from each machine to each of its agents, and where the picked
    /// agent is.
    fn agent_beams(&self, mut sky: Sky) -> (Sky, Option<Pt>) {
        let mut picked_at = None;
        for &(at, i, point) in self.placed {
            let star = self.star(at, i);
            let color = mark_color(star.mark, self.p);
            sky = sky.beam(
                self.plan.systems[at].centre,
                point,
                self.time,
                color,
                self.planets[at].online,
            );
            if self.desk.galaxy.picked.as_ref() == Some(&star.id) {
                picked_at = Some(point);
            }
        }
        (sky, picked_at)
    }

    /// Every agent's node, a grown one trailing its harness colour.
    fn nodes(&self, mut sky: Sky) -> Sky {
        for &(at, i, point) in self.placed {
            let star = self.star(at, i);
            let species = crate::playground::species(star.kind.as_deref(), &star.name);
            let grown = Grown {
                tier: creature::tier(star.work.as_ref()),
                harness: rgba(species.body),
                level_up: self.desk.level_up(&star.id),
            };
            if grown.tier == 4 {
                sky = sky.trail(self.plan.systems[at].centre, point, grown.harness);
            }
            let state = (
                State::of(star.mark),
                mark_color(star.mark, self.p),
                self.needs,
            );
            sky = sky.node(point, state, self.time, &grown);
        }
        sky
    }

    /// Each machine's name plate under its planet; a press flies to it.
    fn planet_names(&self) -> Vec<El> {
        self.planets
            .iter()
            .zip(&self.plan.systems)
            .map(|(planet, system)| {
                let centre = system.centre;
                planet_name(planet, centre, self.camera.screen(centre), self.p)
            })
            .collect()
    }

    /// Each agent's label, calm ones first and those that need you apart.
    fn star_labels(&self, detail: Detail) -> (Vec<El>, Vec<El>) {
        let mut labels: Vec<El> = Vec::new();
        let mut urgent: Vec<El> = Vec::new();
        for &(at, i, point) in self.placed {
            let star = self.star(at, i);
            let label = self.star_label(star, point, detail);
            if star.mark.needs_you() {
                urgent.push(label);
            } else {
                labels.push(label);
            }
        }
        (labels, urgent)
    }

    fn star_label(&self, star: &Agent, point: Pt, detail: Detail) -> El {
        let p = self.p;
        let s = self.camera.screen(point);
        let id = star.id.clone();
        let word = word(star.mark);
        let shown = match detail {
            Detail::Urgent => star.mark.needs_you(),
            _ => true,
        };
        let worded = detail == Detail::Full || (shown && detail == Detail::Urgent);
        // Its form and work, when its machine publishes agent stats.
        let card = star.work.map(|w| {
            let species = crate::playground::species(star.kind.as_deref(), &star.name);
            let tier = creature::tier(Some(&w));
            (
                creature::form_name(tier, creature::Form::of(species.harness)),
                creature::work_line(&w),
            )
        });
        // Names sit clear of a grown node's moons.
        let tier = creature::tier(star.work.as_ref());
        let r = 7.0 * creature::TIERS[tier].size;
        let reach = r * [1.0, 1.0, 1.6, 2.5, 2.5][tier];
        let below = (reach - 14.0).max(0.0) * self.camera.scale;
        let said = card
            .as_ref()
            .map_or(String::new(), |(form, work)| format!(", {form}, {work}"));
        pressable(format!("galaxy-star-{:?}", star.id), p)
            .absolute(s[0] - 60.0, s[1] - 22.0)
            .w(120.0)
            .radius(p.radius.md)
            .pt(NAME_DROP + below)
            .label(format!("{}, {word}{said}", star.name))
            .on_press(move |desk: &mut Desk| desk.open_star(&id))
            .children(shown.then(|| {
                col()
                    .w_full()
                    .items_center()
                    .child(
                        text(truncate(&star.name, 14))
                            .font(NAME)
                            .color(p.roles.text.text.paint()),
                    )
                    .children(worded.then(|| {
                        text(word.to_uppercase())
                            .font(WORD)
                            .color(mark_color(star.mark, p))
                    }))
                    .children(card.filter(|_| detail == Detail::Full).map(|(form, _)| {
                        text(form.to_uppercase())
                            .font(META)
                            .color(p.roles.text.dim.paint())
                    }))
            }))
    }

    /// The fleet's eyebrow and counts, top left.
    fn stats(&self) -> El {
        let hosts = self.planets.len();
        let agents = self.placed.len();
        let working = self
            .planets
            .iter()
            .flat_map(|planet| &planet.agents)
            .filter(|star| star.mark == Mark::Working)
            .count();
        col()
            .absolute(30.0, TITLEBAR_H + 16.0)
            .gap(4.0)
            .child(text("PHUX // FLEET").font(EYEBROW).color(self.light))
            .child(
                text(format!(
                    "{hosts} MACHINES  ·  {agents} AGENTS  ·  {working} WORKING"
                ))
                .font(STATS)
                .color(self.p.roles.text.dim.paint()),
            )
    }

    /// Fit, the next agent that needs you, and close, top right.
    fn actions(&self) -> El {
        let (p, waiting, needs) = (self.p, self.waiting, self.needs);
        let [w, _] = self.desk.galaxy.viewport;
        row()
            .absolute((w - 336.0).max(0.0), TITLEBAR_H + 12.0)
            .w(306.0)
            .gap(6.0)
            .items_center()
            .justify_end()
            .child(
                pressable("galaxy-fit", p)
                    .px(p.space.s2)
                    .py(p.space.s1)
                    .radius(p.radius.sm)
                    .label("Fit the whole galaxy")
                    .on_press(Desk::fit_galaxy)
                    .child(
                        text("[ FIT ]")
                            .font(BUTTON)
                            .color(p.roles.text.text.paint()),
                    ),
            )
            .children((waiting > 0).then(|| {
                pressable("galaxy-next-waiting", p)
                    .px(p.space.s2)
                    .py(p.space.s1)
                    .radius(p.radius.sm)
                    .label("Show the next agent that needs you")
                    .on_press(Desk::next_waiting)
                    .child(
                        text(format!("[ {waiting} NEED YOU ]"))
                            .font(BUTTON)
                            .color(needs),
                    )
            }))
            .child(hud::close(p, "galaxy", Desk::close_galaxy))
    }
}

/// A machine's name and what its session listing says, at `at` on screen;
/// a press flies to its `centre`.
fn planet_name(planet: &Machine, centre: Pt, at: Pt, p: &Tokens) -> El {
    // A machine whose agents aren't known (not watched yet, or not
    // dialable) says what its session listing says, or nothing.
    let note = if planet.known {
        Some(format!("{} agents", planet.agents.len()))
    } else if !planet.online {
        Some("offline".to_owned())
    } else {
        planet.note.clone()
    };
    pressable(format!("galaxy-planet-{}", planet.name), p)
        .absolute(at[0] - 70.0, at[1] + 14.0)
        .w(140.0)
        .radius(p.radius.md)
        .label(planet.name.clone())
        .on_press(move |desk: &mut Desk| desk.fly_to(centre))
        .child(
            col().w_full().items_center().child(
                col()
                    .items_center()
                    .px(p.space.s2)
                    .py(p.space.s0_5)
                    .radius(p.radius.sm)
                    .fill(p.roles.layer.ground.paint().alpha(0.88))
                    .child(
                        text(planet.name.to_uppercase())
                            .font(HOST)
                            .color(p.roles.text.text.paint()),
                    )
                    .children(note.map(|n| {
                        text(n.to_uppercase())
                            .font(META)
                            .color(p.roles.text.dim.paint())
                    })),
            ),
        )
}

/// The galaxy's ground: the sky canvas that pans and zooms.
fn frame(shape: Shape, p: &Tokens) -> El {
    el().key("galaxy")
        .cover()
        .fill(p.roles.layer.ground.paint())
        .modal(false, Desk::close_galaxy)
        .label("Galaxy")
        .on_layout(|desk: &mut Desk, r| desk.galaxy_laid_out(r[2], r[3]))
        .child(
            canvas(shape)
                .key("galaxy-sky")
                .cover()
                .on_drag(|desk: &mut Desk, drag, _| desk.galaxy_drag(drag))
                .on_double_press(Desk::fit_galaxy)
                .on_wheel(|desk: &mut Desk, e, _| {
                    let camera = &mut desk.galaxy.camera;
                    if e.mods.cmd || e.mods.ctrl {
                        camera.zoom((1.0 + e.dy * 0.01).max(0.1), [e.x, e.y]);
                    } else {
                        camera.offset = [camera.offset[0] + e.dx, camera.offset[1] + e.dy];
                    }
                    true
                })
                .on_magnify(|desk: &mut Desk, e, _| {
                    desk.galaxy.camera.zoom(1.0 + e.delta, [e.x, e.y]);
                    true
                }),
        )
}

/// Brackets in the view's four corners, in screen points.
fn corners(mut shape: Shape, w: f32, h: f32, color: Color) -> Shape {
    let (inset, leg) = (10.0, 18.0);
    let top = TITLEBAR_H.min(h);
    for (x, y, dx, dy) in [
        (inset, top + inset, 1.0, 1.0),
        (w - inset, top + inset, -1.0, 1.0),
        (inset, h - inset, 1.0, -1.0),
        (w - inset, h - inset, -1.0, -1.0),
    ] {
        let points = vec![[x, y + dy * leg], [x, y], [x + dx * leg, y]];
        shape = shape.stroke_with(points, false, 1.5, LineCap::Butt, color);
    }
    shape
}

fn truncate(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        return name.to_owned();
    }
    let mut cut: String = name.chars().take(max - 1).collect();
    cut.push('…');
    cut
}

/// What a person reads for the mark: the status vocabulary's word, an
/// agent with no mark yet idle.
fn word(mark: Mark) -> &'static str {
    match mark {
        Mark::None => Mark::Idle.word(),
        mark => mark.word(),
    }
}

/// A species' sRGB 0–255 colour, opaque.
fn rgba(c: crate::playground::Rgb) -> Color {
    let ch = |v: f32| rune::color::srgb_decode((v / 255.0).clamp(0.0, 1.0));
    Color {
        r: ch(c[0]),
        g: ch(c[1]),
        b: ch(c[2]),
        a: 1.0,
    }
}
