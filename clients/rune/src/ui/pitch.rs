// style-literals: illustration
//! The pitch: the fleet as football training, each machine a squad in its
//! own share of the pitch, every agent a player in its harness's kit acting
//! out its state. A press on a player selects it; a press on the selected
//! one (or Return) shows its terminal, as the galaxy does. Escape lets go,
//! then closes. Night follows a dark theme.
//!
//! Drawn back to front as the prototype: the still ground (painted once per
//! layout), the stands' passing light, the squads' boards, then pigeons,
//! players and balls by depth, confetti, and the shell's overlays: shirt
//! numbers, the selection ring, name pills, press targets and the readout.

use rune::{Cx, El, TextStyle, canvas, el, row, text};

use super::Tokens;
use super::playground::fleet::{self, Body, day_night};
use super::playground::labels;
use super::playground::pen::{Pen, rgba};
use crate::desk::Desk;
use crate::pitch::{MINT, Mood, Pitch, Pt, mix};
use crate::playground::Scene;

mod players;

use players::Spot;

const BOARD: TextStyle = TextStyle::new(10.5, 600.0).mono();
const BENCH: TextStyle = TextStyle::new(9.5, 500.0).mono();

pub(super) fn view(desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) -> El {
    fleet::frame(&desk.pitch, t, cx, |root| {
        art(root, desk, &desk.pitch.scene, t)
    })
}

/// The ground, the stands' light and the boards, then pigeons, players and
/// balls by depth, confetti, shirt numbers and the dozing; and where each
/// player is.
fn art<'a>(root: El, desk: &Desk, r: &'a Pitch, t: &Tokens) -> (El, Vec<Body<'a>>) {
    // Players and balls by depth, as the prototype sorts its items.
    enum Item<'p> {
        Player(&'p crate::pitch::Player, Pt),
        Ball(&'p crate::pitch::Ball),
    }
    let full = |e: El| e.absolute(0.0, 0.0).w_full().h_full();
    let ground = day_night(r.stage.nt, |dark| {
        let i = usize::from(dark);
        full(el().key(format!("pitch-ground-{i}"))).pixels(&desk.pitch.backdrop.ground[i])
    });

    // The prototype's cloud shadows by day, each one image.
    let clouds = players::clouds(r)
        .filter(|_| r.stage.nt < 0.98)
        .map(|([x, y], rad)| {
            el().absolute(x - rad, y - rad)
                .size(2.0 * rad, 2.0 * rad)
                .pixels(&desk.pitch.backdrop.cloud)
                .opacity(0.09 * (1.0 - r.stage.nt))
        });
    let mut air = Pen::new();
    players::ambient(&mut air, r);

    let mut play = Pen::new();
    players::pigeons(&mut play, r);
    let mut items: Vec<(f32, Item<'_>)> = r
        .players
        .iter()
        .map(|q| {
            let at = r.to_s(q.l, q.s);
            (at[1], Item::Player(q, at))
        })
        .chain(
            r.zones
                .iter()
                .map(|z| (r.to_s(z.ball.l, z.ball.s)[1] + 0.5, Item::Ball(&z.ball))),
        )
        .collect();
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut spots: Vec<(&crate::pitch::Player, Spot)> = Vec::new();
    for (_, item) in items {
        match item {
            Item::Player(q, at) => spots.push((q, players::player(&mut play, r, q, at[0], at[1]))),
            Item::Ball(b) => players::ball(&mut play, r, b),
        }
    }
    players::confetti(&mut play, r);

    let numbers = spots.iter().map(|(q, s)| {
        let ([x, y], size, c) = s.number;
        // Keyed: depth order reshuffles every frame.
        row()
            .key(format!("pitch-number-{:?}", q.who.id))
            .absolute(x - 20.0, y - size)
            .size(40.0, size * 2.0)
            .justify_center()
            .items_center()
            .child(
                text(q.who.number.to_string())
                    .font(TextStyle::new(size, 700.0).mono())
                    .color(rgba(c, 1.0)),
            )
    });
    let bodies = spots
        .iter()
        .map(|&(q, ref s)| Body {
            who: &q.who,
            at: s.at,
            r: s.r,
        })
        .collect();

    let root = root
        .children(ground)
        .children(clouds)
        .child(full(canvas(air.into_shape()).key("pitch-air")))
        .children(r.zones.iter().enumerate().map(|(i, _)| board(r, i, t)))
        .children((0..r.zones.len()).filter_map(|i| bench(r, i)))
        .child(
            full(canvas(play.into_shape()).key("pitch-play"))
                .on_press(Desk::scene_deselect::<Pitch>),
        )
        .children(numbers)
        .children(dozing(r, &spots));
    (root, bodies)
}

/// A squad's board on the pitch: its machine, its players and how many need you.
fn board(r: &Pitch, i: usize, t: &Tokens) -> El {
    let z = &r.zones[i];
    let at = if r.portrait {
        r.to_s(z.z0 + 13.0 * r.k, r.sp / 2.0)
    } else {
        r.to_s(z.z0 + z.zw / 2.0, 13.0 * r.k)
    };
    let (players, waiting) = r.census(i);
    let name = z.host.to_uppercase();
    let label = if z.known {
        format!("{name}  {players}")
    } else {
        name
    };
    let ink = mix([210.0, 255.0, 236.0], MINT, r.stage.nt * 0.5);
    row()
        .key(format!("pitch-board-{i}"))
        .absolute(at[0] - 160.0, at[1] - 9.5)
        .w(320.0)
        .h(19.0)
        .justify_center()
        .child(
            row()
                .h(19.0)
                .pl(9.0)
                .pr(if waiting > 0 { 3.0 } else { 9.0 })
                .gap(7.0)
                .radius(4.0)
                .items_center()
                .fill(rgba([12.0, 18.0, 28.0], 0.9))
                .border(1.0, rgba(MINT, 0.35 + 0.3 * r.stage.nt))
                .child(crate::host_color::dot(
                    &z.host,
                    7.0,
                    rgba([12.0, 18.0, 28.0], 1.0),
                ))
                .child(text(label).font(BOARD).color(rgba(ink, 1.0)))
                .children((waiting > 0).then(|| labels::count(t, waiting, 15.0))),
        )
}

/// Over a squad's dugout, while any of its players sit there: they are
/// idle, waiting on nothing but a new task.
fn bench(r: &Pitch, i: usize) -> Option<El> {
    let z = &r.zones[i];
    if z.idle == 0 {
        return None;
    }
    let (l, t) = (z.z0 + z.zw * 0.3, r.strip);
    // Above the dugout's roof; standing up the side, on its middle.
    let [x, y] = if r.portrait {
        r.to_s(l, -t * 0.64)
    } else {
        // Clear of the heads of the players sat in it.
        let [x, y] = r.to_s(l, -t * 0.94);
        [x, y - 20.0]
    };
    let ink = mix([210.0, 255.0, 236.0], MINT, r.stage.nt * 0.5);
    Some(
        row()
            .key(format!("pitch-bench-{i}"))
            .absolute(x - 80.0, y - 7.5)
            .w(160.0)
            .h(15.0)
            .justify_center()
            .inert()
            .child(
                row()
                    .h(15.0)
                    .px(6.0)
                    .radius(3.0)
                    .items_center()
                    .fill(rgba([12.0, 18.0, 28.0], 0.62))
                    .border(1.0, rgba(MINT, 0.18 + 0.15 * r.stage.nt))
                    .child(
                        text(format!("bench · {} idle", z.idle))
                            .font(BENCH)
                            .color(rgba(ink, 0.8)),
                    ),
            ),
    )
}

/// A soft "z" drifting up from each player sat on the bench; held still
/// with reduced motion.
fn dozing<'a>(
    r: &'a Pitch,
    spots: &'a [(&crate::pitch::Player, Spot)],
) -> impl Iterator<Item = El> + 'a {
    spots
        .iter()
        .filter(|(q, _)| q.who.mood == Mood::Idle && q.sit > 0.5)
        .map(|(q, s)| {
            let k = if r.stage.reduce {
                0.35
            } else {
                (r.stage.t * 0.3 + q.who.number as f32 * 0.37).fract()
            };
            let alpha = 0.9 * (k * 6.0).min(1.0) * (1.0 - k);
            text("z")
                .key(format!("pitch-z-{:?}", q.who.id))
                .absolute(
                    s.at[0] + 0.4 * s.r + 5.0 * k,
                    s.at[1] - 0.9 * s.r - 10.0 * k,
                )
                .font(TextStyle::new(10.0 + 4.0 * k, 700.0).mono())
                .color(rgba(
                    mix([24.0, 40.0, 58.0], [236.0, 242.0, 248.0], r.stage.nt),
                    alpha,
                ))
                .inert()
        })
}
