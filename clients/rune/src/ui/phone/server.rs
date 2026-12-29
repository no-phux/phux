//! A computer over protocol 2 in the phone's own chrome: what stands in the
//! stage, the bars around it and the Inbox. The list of sessions is a page of
//! `navigation/server.rs`.
//!
//! A block whose picture is here is drawn as the 1.x view draws a terminal.
//! Any other has its card, whatever it is.

use phux_client::blocks::State as Link;
use phux_client_core::blocks::{Action, Activity, Area, Card, Measure, Request, State, card};
use phux_client_runtime::publication::GridFrame;
use phux_core::block::{CloseTarget, Open, Outcome};
use rune::{Color, El, col, el, row, text};
use rune_kit::ButtonVariant;

use super::{Look, icons};
use crate::activity::Mark;
use crate::desk::Desk;
use crate::desk::phone::Phone;
use crate::desk::phone::server::OnPhone;
use crate::desk::phone::spatial::Rect;
use crate::desk::phone::swipe::{Beside, TabAt};
use crate::grid;
use crate::server::Server;
use crate::server::pane::{Lie, Pane};
use crate::ui::conversation;
use crate::ui::tokens::{Paint, Tokens, Voice};
use crate::ui::{Button, Size};

/// The units a tab is measured in for its map.
const WHOLE: u16 = 10_000;

mod bars;
pub(in crate::ui) mod inbox;
mod paper;
pub(super) use bars::{tabs, top_bar};

/// How a block is, as the marks of every list show it.
pub(super) const fn mark_of(state: &State, needs_you: bool, unseen: bool) -> Mark {
    match state {
        _ if needs_you => Mark::Blocked,
        State::Running(Open::Known(Activity::NeedsYou)) => Mark::Blocked,
        State::Running(Open::Known(Activity::Working)) => Mark::Working,
        State::Ended(Some(Outcome::Exited { code: 0 } | Outcome::Finished { ok: true }))
            if unseen =>
        {
            Mark::Succeeded
        }
        State::Ended(Some(
            Outcome::Exited { code: 1.. }
            | Outcome::Signaled { .. }
            | Outcome::Finished { ok: false }
            | Outcome::NotStarted { .. },
        )) => Mark::Failed,
        _ if unseen => Mark::Done,
        State::Running(Open::Known(Activity::Idle | Activity::Done)) => Mark::Idle,
        _ => Mark::None,
    }
}

/// The ground its picture stands on, once there is one.
pub(super) fn ground(desk: &Desk) -> Option<Color> {
    let frame = desk.server()?.pane.as_ref()?.frame.as_ref()?;
    Some(grid::background(frame))
}

/// The page between the bars, which a finger carries to the tab beside.
pub(super) fn stage(desk: &Desk, p: &Look) -> Option<El> {
    let [r, g, b] = desk.terminal_theme().background;
    // It comes anew with each other ground, and has the picture follow.
    let dresses = el()
        .key(format!("phone-two-dress-{r}-{g}-{b}"))
        .on_mount(|desk: &mut Desk, _| desk.dress_server_now());
    let page = col().w_full().h_full();
    let page = page.child(standing(desk, p)?).child(dresses);
    let key = desk.page_key();
    let phone = &desk.phone;
    let paged = crate::ui::spatial::paged(desk, phone, &key, page, p);
    Some(paged.children(map(desk, phone, p)))
}

/// While a finger goes from one block of a tab to another: where they lie,
/// and which one a lift goes to.
fn map(desk: &Desk, phone: &Phone, p: &Look) -> Option<El> {
    let swipe = &phone.swipe;
    let Some(Beside::Tab(TabAt::Block(next))) = swipe.beside.as_ref().filter(|_| swipe.paging)
    else {
        return None;
    };
    let screen = desk
        .server()?
        .look(|view, own| own.screen(view))
        .flatten()?;
    let it = if swipe.lit { *next } else { screen.focus };
    let whole = Area {
        width: WHOLE.into(),
        height: WHOLE.into(),
        ..Area::default()
    };
    let part = |units: u32| f32::from(u16::try_from(units).unwrap_or(WHOLE)) / f32::from(WHOLE);
    let spots = screen.tile(whole, Measure::pixels(0)).spots;
    let spots = spots.into_iter().map(|tile| {
        let (at, spot) = (tile.area, tile.spot);
        let rect = Rect {
            x: part(at.x),
            y: part(at.y),
            w: part(at.width),
            h: part(at.height),
        };
        let is_it = spot.strip.contains(&it) || spot.guests.contains(&it);
        (spot.member.to_string(), rect, is_it)
    });
    Some(crate::ui::spatial::map(spots, p))
}

/// What stands on it.
fn standing(desk: &Desk, p: &Look) -> Option<El> {
    let on = desk.on_server()?;
    let pad = crate::ui::PHONE_PAD;
    let room = el()
        .key("phone-two-room")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_layout(move |d: &mut Desk, [_, _, w, h]| {
            if let Some(on) = d.phone.server_mut() {
                on.room = [w - 2.0 * pad, h - 2.0 * pad];
            }
            d.phone_stage_laid_out([w, h]);
        });
    // What was on it stays readable above the refusal.
    if let (Some(pane), Link::Refused(why)) = (&on.server.pane, on.server.computer.state()) {
        let below = refused(desk, &on.server.name, &why, p)
            .w_full()
            .py(p.space.s4);
        let both = col().w_full().grow(1.0).min_h(0.0);
        return Some(both.child(shown(desk, on, pane, room, p)).child(below));
    }
    Some(match (&on.server.pane, on.server.session()) {
        (Some(pane), _) => shown(desk, on, pane, room, p),
        (None, Some(_)) => sideways(room.child(waits(empty(&on.server), None, p))),
        (None, None) => room.child(no_session(desk, &on.server, p)),
    })
}

/// A session without a block to show, or whose records are on their way.
fn empty(server: &Server) -> String {
    let name = server.look(|view, _| view.session().name.clone());
    name.map_or_else(
        || "Opening…".to_owned(),
        |name| format!("Nothing runs in {name}"),
    )
}

/// Before there is a session: how far the computer is, in its own words
/// where it has any.
fn no_session(desk: &Desk, server: &Server, p: &Look) -> El {
    let name = &server.name;
    match server.computer.state() {
        Link::Looking { .. } => {
            let title = format!("{} {name}…", server.looking());
            waits(title, server.why_away(), p)
        }
        Link::Refused(why) => middle(refused(desk, name, &why, p)),
        Link::Here(_) | Link::Old => waits(format!("Nothing runs on {name}"), None, p),
    }
}

/// A computer that takes this phone no more, and what helps.
fn refused(desk: &Desk, name: &str, why: &str, p: &Look) -> El {
    let title = format!("{name} refused");
    let words = crate::ui::empty_state(None, title, Some(why.to_owned()), p);
    // A linked one is let in by the computer that leads to it.
    let pair = (!desk.shows_linked()).then(|| {
        button("phone-two-pair", "Pair again", ButtonVariant::Submit, p)
            .on_press(Desk::toggle_machines)
    });
    let again = button("phone-two-look", "Try again", ButtonVariant::Outline, p)
        .on_press(|d: &mut Desk| look_again(d));
    let both = col().items_center().gap(p.space.s3);
    both.child(words.role("status")).children(pair).child(again)
}

fn look_again(desk: &Desk) {
    if let Some(server) = desk.server() {
        server.computer.look();
    }
}

fn waits(title: String, detail: Option<String>, p: &Look) -> El {
    let words = crate::ui::empty_state(None, title, detail, p).role("status");
    middle(words)
}

fn middle(what: El) -> El {
    el().w_full().h_full().center().child(what)
}

fn button(key: &str, label: &str, variant: ButtonVariant, t: &Tokens) -> El {
    Button::new(key, label, variant, Size::LARGE.touch(true)).build(t)
}

/// One block: its picture, and its card where that says more.
fn shown(desk: &Desk, on: &OnPhone, pane: &Pane, room: El, p: &Look) -> El {
    if let Some(entries) = on.server.chat().filter(|_| on.server.reads_chat()) {
        let key = format!("chat-{}", pane.block);
        return sideways(room.child(conversation::log(desk, &key, entries, p)));
    }
    let card = on.server.look(|view, _| card(view, pane.block));
    let wants = card.filter(|card| pane.wants_card(card));
    let text = paper_of(on, pane, p);
    let picture = text.or_else(|| picture(desk, on, pane, p));
    let has_picture = picture.is_some();
    let room = room.children(picture);
    match wants {
        // What it showed last stays readable under what became of it.
        Some(card) if has_picture => col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(room)
            .child(facts(&card, pane, false, p)),
        Some(card) => sideways(room.center().child(facts(&card, pane, true, p))),
        None if has_picture => room.children(fit_button(desk, on, pane, p)),
        None => sideways(room.child(waits("Opening…".to_owned(), None, p))),
    }
}

/// The text that a block shows. One that converses is read from its end.
fn paper_of(on: &OnPhone, pane: &Pane, p: &Look) -> Option<El> {
    let paper = pane.paper.as_ref()?;
    let key = format!("phone-two-paper-{}", pane.block);
    let view = paper::view(key, paper, on.server.converses(), on.room[0], p);
    Some(sideways(view))
}

/// A page without a picture, which a finger carries to the one beside as it
/// does a picture.
fn sideways(page: El) -> El {
    page.touch_drag_axis(true)
        .on_drag(|d: &mut Desk, drag, tx| d.touch_server([drag.x, drag.y], drag, tx))
}

/// The picture, where the person moved it to. A finger on it is
/// [`Desk::touch_server`]'s.
fn picture(desk: &Desk, on: &OnPhone, pane: &Pane, p: &Look) -> Option<El> {
    let frame = pane.frame.as_ref()?;
    let metrics = desk.metrics();
    let lie = pane.lie([metrics.cell_w, metrics.cell_h], on.room)?;
    let typing = desk.focused && desk.modal().is_none();
    let ink = desk.grid_ink(p);
    let pad = crate::ui::PHONE_PAD;
    let rise = pane.rise() / lie.scale;
    let cells = el().child(grid::paint(
        frame,
        (typing, desk.blink_on),
        &metrics,
        ink,
        rise > 0.0,
        desk.grid_reader(),
    ));
    let glide = grid::glide(desk.settings.terminal.cursor_smooth, p);
    let caret = grid::caret(frame, typing, &metrics, ink, desk.blink.glow(p), glide);
    let size = [
        f32::from(frame.cols) * metrics.cell_w,
        f32::from(frame.rows) * metrics.cell_h,
    ];
    let layer = el()
        .key(format!("phone-two-picture-{}", frame.terminal_id))
        .absolute(0.0, 0.0)
        .size(size[0], size[1])
        .origin(0.0, 0.0)
        .scale(lie.scale)
        .offset(-lie.at[0], -lie.at[1] - pane.rise())
        .offset_motion(rune::Anim::INSTANT)
        .child(cells.children(caret))
        .children(ime(desk, frame, typing, p));
    let stretched = el().w_full().h_full().child(layer);
    let pull = desk.phone.follow.overscroll.smooth(p.motion.page.enter);
    let zoom = crate::ui::spatial::pinched(&desk.phone, p)
        .w_full()
        .h_full();
    let stretched = zoom.child(stretched.live_offset(pull));
    let canvas = el().key("phone-canvas").w_full().h_full().child(stretched);
    Some(
        el().key("phone-two-stage")
            .w_full()
            .h_full()
            .padding(pad)
            .clip_rounded(0.0)
            .touch_drags_at_once()
            .on_drag(move |d: &mut Desk, drag, tx| {
                d.touch_server([drag.x - pad, drag.y - pad], drag, tx);
            })
            .child(canvas),
    )
}

/// Where the system's keyboard composes, which also is what brings it up
/// under Rune's own host.
fn ime(desk: &Desk, frame: &GridFrame, typing: bool, p: &Look) -> Option<El> {
    (typing && desk.terminal_holds_ime()).then(|| {
        grid::ime_layer(
            frame,
            desk.connection.preedit.as_deref(),
            &desk.metrics(),
            (p.roles.text.text.paint(), p.roles.layer.raised.paint()),
            desk.settings.option_as_meta,
        )
    })
}

/// Another screen has the size, and this phone draws the block smaller or in
/// part: one tap has it drawn for the phone, for everybody, until the person
/// goes elsewhere here.
fn fit_button(desk: &Desk, on: &OnPhone, pane: &Pane, p: &Look) -> Option<El> {
    let metrics = desk.metrics();
    let lie = pane.lie([metrics.cell_w, metrics.cell_h], on.room);
    let is_small = lie.is_some_and(|lie| lie.scale < 1.0 || Lie::is_wide(&lie));
    // Another screen may have taken the size since this phone did.
    let (label, take) = match (is_small, pane.claimed) {
        (true, _) => ("Fit to this phone", true),
        (false, true) => ("Give the size back", false),
        (false, false) => return None,
    };
    let press = button("phone-two-fit", label, ButtonVariant::Outline, p)
        .fill(p.roles.layer.raised.paint())
        .on_press(move |d: &mut Desk| {
            if let Some(on) = d.phone.server_mut() {
                on.server.claim_size(take);
            }
        });
    let s = &p.space;
    let place = row().pin(None, None, Some(s.s3), Some(s.s2));
    Some(place.child(press))
}

/// A block in words: whose it is, how it is, and what can be done.
fn facts(card: &Card, pane: &Pane, alone: bool, p: &Look) -> El {
    let s = &p.space;
    let say = |words: String, dim: bool| {
        let ink = if dim {
            p.roles.text.dim
        } else {
            p.roles.text.text
        };
        text(words).font(p.phone.label).color(ink.paint()).wrap()
    };
    let is_known = alone && card.started_by != "unknown";
    let by = is_known.then(|| format!("Started by {}", card.started_by));
    let body = col()
        .key("phone-two-card")
        .w_full()
        .px(s.s4)
        .py(s.s4)
        .gap(s.s2)
        .role("group")
        .label(format!("{}, {}", card.title, card.state.words()))
        .child(
            text(card.title.clone())
                .font(p.phone.lead.semibold())
                .color(p.roles.text.text.paint())
                .role("heading")
                .wrap(),
        )
        .child(say(card.state.words(), false))
        .children(pane.why().map(|why| say(why.to_owned(), false)))
        .children(card.note.clone().map(|note| say(note, false)))
        .children(by.map(|by| say(by, true)))
        .child(actions(card, p));
    let face = super::surface(body, p).radius(p.radius.lg);
    el().w_full().px(s.s3).py(s.s2).child(face)
}

/// What this phone can ask of a block, of all that can be asked.
fn actions(card: &Card, p: &Look) -> El {
    let block = card.block;
    let buttons = card.actions.iter().filter_map(|action| {
        let (label, variant) = match action {
            Action::UndoClose => ("Keep it", ButtonVariant::Submit),
            Action::Answer => ("Answer", ButtonVariant::Submit),
            Action::RunAgain => ("Run again", ButtonVariant::Submit),
            Action::Close => ("Close", ButtonVariant::Outline),
            Action::Type | Action::Reconnect | Action::Rename | Action::Move => return None,
        };
        let action = *action;
        let key = format!("phone-two-{action:?}");
        let press = button(&key, label, variant, p);
        Some(press.on_press(move |d: &mut Desk| d.act_on_server(action, block)))
    });
    row().w_full().flex_wrap().gap(p.space.s2).children(buttons)
}

impl Desk {
    /// Do what a card offers.
    fn act_on_server(&mut self, action: Action, block: phux_core::block::BlockKey) {
        if action == Action::Close {
            let session = self.server().and_then(Server::session);
            let close = session.map(|session| (session, CloseTarget::Block(block)));
            return close.map_or((), |(session, block)| self.close_on_server(session, block));
        }
        let request = self.server().and_then(|server| {
            server.look(|view, _| match action {
                Action::RunAgain => {
                    let seen = view.block(block)?.revision;
                    Some(Request::run_again(block, seen, None))
                }
                Action::UndoClose => {
                    let close = view.closing(block)?.close;
                    Some(Request::undo_close(Some(close)))
                }
                _ => None,
            })
        });
        match (request.flatten(), self.phone.server_mut()) {
            (Some(request), Some(on)) => on.server.change(request),
            _ if action == Action::Answer => self.toggle_inbox(),
            _ => {}
        }
    }
}
