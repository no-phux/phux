//! Phone-only spatial canvas and its transient pane map. No
//! transforms scale terminal glyphs; Rune springs layout boxes and offsets.

use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::PHONE;
use phux_client_core::layout::Direction;
use phux_protocol::ids::ResourceId;
use rune::{El, Key, col, el, row, text};

use super::controls::Surface;
use super::phone::{Look, touchable};
use super::tokens::Paint;
use super::{Tokens, panes};
use crate::desk::Desk;
use crate::desk::phone::{
    Phone,
    spatial::{self, Rect},
};
use crate::ui::Cover;

pub(super) fn view(desk: &Desk, phone: &Phone, ink: &Tokens, area: El) -> El {
    let Some(shown) = desk.connection.shown.as_ref() else {
        return area;
    };
    let fallback = phux_client_core::layout::LayoutNode::Leaf(shown.resource.clone());
    let tree = phone.tree.as_ref().unwrap_or(&fallback);
    let all = spatial::rects(tree);
    let Some((_, focus)) = all.iter().find(|(id, _)| id == &shown.resource) else {
        return area;
    };
    let page = super::phone::page_look(desk);
    let content = canvas(desk, phone, &all, *focus, ink, &page);
    let content = if desk.phone_content_blocked() {
        content.inert()
    } else {
        content
    };
    // Offline, the stage dims it with every other picture
    // (`link::stage`), never twice.
    let key = desk.page_key();
    // The pane map floats above the viewport without changing the PTY size.
    let viewport = paged(desk, phone, &key, content, &page)
        .key("phone-spatial-stage")
        .on_layout(|d: &mut Desk, r| d.phone_stage_laid_out([r[2], r[3]]))
        .children(
            (phone.navigating() && !desk.pane_swipe_blocked())
                .then(|| minimap(&all, &shown.resource, &page)),
        );
    area.key("phone-spatial-shell")
        .on_layout(|d: &mut Desk, r| d.phone_shell_laid_out(r))
        .child(viewport)
}

/// The stage with one page on it, called `key`, which a sideways finger
/// carries to the next.
pub(super) fn paged(desk: &Desk, phone: &Phone, key: &str, content: El, p: &Look) -> El {
    el().grow(1.0)
        .w_full()
        .min_h(0.0)
        .min_w(0.0)
        .clip_rounded(0.0)
        .children(peek(desk, phone, p))
        .child(pages(desk, phone, pager(phone, key, content, p), p))
}

/// The pane picker, while it shows, in `page`'s look: the scrim and the
/// panel of panes. Its modal is the frame the phone stands it in
/// (`phone::picker_frame`).
pub(super) fn picker_panel(desk: &Desk, page: &Look) -> Option<El> {
    if !desk.phone_picker_visible() {
        return None;
    }
    let phone = desk.phone.as_ref()?;
    let shown = desk.connection.shown.as_ref()?;
    let fallback = phux_client_core::layout::LayoutNode::Leaf(shown.resource.clone());
    let tree = phone.tree.as_ref().unwrap_or(&fallback);
    let all = spatial::rects(tree);
    all.iter().find(|(id, _)| id == &shown.resource)?;
    Some(picker(desk, &all, &shown.resource, page))
}

/// The spring the camera and the pane boxes move on: a page move on the
/// phone.
fn page_spring(p: &Look) -> rune::Spring {
    p.motion.page.enter
}

/// What a pinch scales, about the fingers, inside the canvas.
pub(in crate::ui) fn pinched(phone: &Phone, p: &Look) -> El {
    el().key("phone-canvas-zoom")
        .live_scale(phone.pinch.scale.smooth(p.motion.settle.enter))
        .live_offset(phone.pinch.shift.smooth(p.motion.settle.enter))
}

fn canvas(
    desk: &Desk,
    phone: &Phone,
    all: &[(ResourceId, Rect)],
    focus: Rect,
    ink: &Tokens,
    p: &Look,
) -> El {
    let fallback = spatial::camera_fallback(focus, phone.stage);
    let [cw, ch, x, y] = spatial::camera(focus, phone.stage);
    let canvas = el()
        .key("phone-canvas")
        .absolute(x, y)
        .size(cw, ch)
        // A finger swiping toward a split carries it without a rebuild.
        .live_offset(phone.follow.travel.smooth(page_spring(p)))
        .motion(page_spring(p));
    // A pinch scales the text live about the fingers, inside the canvas a
    // drag carries; the viewport clips.
    let mut zoom = pinched(phone, p).absolute(0.0, 0.0).size(cw, ch);
    for (id, rect) in all {
        let focused = desk
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| &s.resource == id);
        if fallback && !focused {
            continue;
        }
        // Collapsed or precision-unsafe focus fills the stage without
        // inventing an area in the literal minimap or losing sibling views.
        let r = if focused && fallback {
            Rect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            }
        } else {
            *rect
        };
        let pane = panes::pane(desk, id, false, ink);
        let pane = if focused { pane } else { pane.inert() };
        zoom = zoom.child(
            el().key(format!("phone-spatial-pane-{id}"))
                .absolute(r.x * cw, r.y * ch)
                .size(r.w * cw, r.h * ch)
                .motion(page_spring(p))
                .clip_rounded(0.0)
                .child(pane),
        );
    }
    canvas.child(zoom)
}

/// One tab's page of the stage ([`Desk::page_key`]). A sideways finger
/// carries it through a live value, so a move runs no view; lifted, it
/// springs home from the finger's speed, or slides off at it as the next
/// tab comes in beside it (another session, waiting on the server, parks
/// it off the stage until that one shows, then slides in from the other
/// side).
fn pager(phone: &Phone, key: &str, content: El, p: &Look) -> El {
    let swipe = &phone.swipe;
    let leaving = (swipe.leaving.as_ref()).is_some_and(|(name, _)| name == key);
    let page = el()
        .key(format!("phone-page-{key}"))
        .cover()
        .live_offset(phone.follow.page.smooth(page_spring(p)))
        .child(content);
    // Under a finger, parked or arriving beside the page it left, its live
    // offset moves it: removed, it adds no move of its own.
    if swipe.paging || leaving || phone.follow.arriving() {
        return page.transition(super::phone::motion::carried(page_transition(p)));
    }
    match swipe.arrival {
        Some(way) => page.transition(super::motion::page(way, p)),
        // Another terminal shown where this one was (a pick, a switch
        // whose page waited): it fades in over the one going.
        None => page.transition(super::motion::fade_on(p.motion.select, p)),
    }
}

/// The stage's page and, while a switch is on its way with the old
/// terminal kept off the stage or its terminal not yet at its size, what
/// stands in its place: the session it
/// goes to, on the terminal's ground, and after a while a quiet word that
/// it is coming. The page that lands fades in over it, the two one
/// picture as they cross ([`super::motion::turns`]).
fn pages(desk: &Desk, phone: &Phone, page: El, p: &Look) -> El {
    // Up until the terminal shows at its size: its clockwork
    // (`settle_switch`) takes it down.
    let pending = phone.swipe.switch.covered.as_ref().map(|covered| {
        // Under a page paged away, which uncovers it as it slides
        // off, as the strip under a page shows where it goes; over
        // one still there (a pick), which it replaces.
        let over = phone.swipe.leaving.is_none();
        let s = &p.space;
        let cue = covered.cue.then(|| {
            text("Opening…")
                .key("phone-switch-cue")
                .font(p.phone.caption)
                .color(p.roles.text.faint.paint())
                .transition(super::motion::fade_on(p.motion.select, p))
                .role("status")
        });
        col()
            .key(format!("phone-switch-{}", covered.name))
            .cover()
            .fill(super::panes::bare_ground(desk, p))
            .center()
            .gap(s.s1)
            .px(s.s4)
            .paint_order(i16::from(over))
            .transition(super::motion::fade_on(p.motion.select, p))
            .inert()
            .child(
                text(covered.name.clone())
                    .font(p.phone.lead.semibold())
                    .color(p.roles.text.dim.paint())
                    .truncate(),
            )
            .children(cue)
    });
    // Stood in for in place (a pick, or a page landed short of its size),
    // the page fades out as the stand-in fades in over it, so the old
    // terminal is gone by the time the stand-in fades off, and the page
    // that lands comes up as it does.
    let hidden = pending.is_some() && phone.swipe.leaving.is_none();
    let page = page
        .opacity(if hidden { 0.0 } else { 1.0 })
        .opacity_motion(p.motion.select.enter);
    super::motion::turns(
        el().key("phone-stage-pages")
            .cover()
            .children(pending)
            .child(page),
    )
}

/// A page's own coming and going, whose springs a carried one keeps.
fn page_transition(p: &Look) -> rune::Transition {
    super::motion::page(1.0, p)
}

/// Under the sliding page, in the strip it uncovers: quietly, where a
/// lift goes, in the page's own type rather than a button. A tab is named
/// as the strip names it; another session carries its name over a "Next"
/// or "Previous session" line, lit once lifting commits. Nothing at
/// either end, where the page only gives. The strip and the cue's fade
/// follow the finger through live values; the cue rides the page's edge.
fn peek(desk: &Desk, phone: &Phone, p: &Look) -> Option<El> {
    use crate::desk::phone::swipe::{Beside, PAGE_COMMIT, SESSION_COMMIT, SESSION_GIVE};
    let swipe = &phone.swipe;
    if !swipe.paging {
        return None;
    }
    let next = swipe.beside.as_ref()?;
    let w = phone.stage[0];
    let forward = swipe.page < 0.0;
    let name = desk.beside_name(next)?;
    let (over, room) = match next {
        Beside::Tab(_) => (None, PAGE_COMMIT),
        Beside::Session(_) => {
            let over = if forward {
                "Next session"
            } else {
                "Previous session"
            };
            (Some(over), SESSION_COMMIT * SESSION_GIVE)
        }
    };
    let ink = if swipe.lit {
        p.roles.text.text.paint()
    } else {
        p.roles.text.dim.paint()
    };
    let words = if forward {
        format!("{name} ›")
    } else {
        format!("‹ {name}")
    };
    // The strip the page uncovers where a lift commits: the cue sits in
    // it, against the page's edge, and comes out with it.
    let gap = w * room;
    let cue = col()
        .key("phone-page-peek")
        .absolute(if forward { 0.0 } else { w - gap }, 0.0)
        .w(gap)
        .h_full()
        .px(p.space.s3)
        .gap(p.space.s1)
        .center()
        .live_opacity(&phone.follow.cue)
        .children(over.map(|over| {
            text(over)
                .font(p.phone.caption.medium())
                .color(p.roles.text.dim.paint())
                .truncate()
        }))
        .child(
            text(words)
                .font(p.phone.label.semibold())
                .color(ink)
                .truncate(),
        );
    // The uncovered strip reads as the layer under the page: a lane the
    // stage's width, shifted so only that strip shows.
    let lane = row()
        .key("phone-page-lane")
        .absolute(0.0, 0.0)
        .w(w)
        .h_full()
        .fill(p.roles.layer.sidebar.paint())
        .live_offset(&phone.follow.lane)
        // Committed, the cue is spent: it is gone before the page coming
        // in can cross it.
        .transition(super::motion::fade_on(p.motion.press, p))
        .inert()
        .a11y_hidden();
    Some(lane.child(cue))
}
fn minimap(all: &[(ResourceId, Rect)], focus: &ResourceId, p: &Look) -> El {
    let spots = all.iter().map(|(id, r)| (id.to_string(), *r, id == focus));
    map(spots, p)
}

/// Where things lie in a tab, each with its key and whether it is the one.
pub(super) fn map(spots: impl Iterator<Item = (String, Rect, bool)>, p: &Look) -> El {
    let (w, h) = PHONE.minimap;
    let hairline = p.space.hairline;
    let ground = p.roles.layer.ground.paint();
    let mut map = el()
        .key("phone-minimap")
        .pin(None, Some(p.space.s2), Some(p.space.s3), None)
        .size(w, h)
        .fill(ground)
        .clip_rounded(p.radius.sm)
        .continuous_corners()
        .paint_order(1)
        .transition(super::motion::fade_on(p.motion.press, p))
        .inert()
        .a11y_hidden();
    for (key, r, is_it) in spots {
        let ink = if is_it {
            p.roles.accent.accent
        } else {
            p.roles.border.control
        };
        map = map.child(
            el().key(format!("phone-map-pane-{key}"))
                .absolute(r.x * w, r.y * h)
                .size(r.w * w, r.h * h)
                .fill(ink.paint())
                .border(hairline, ground),
        );
    }
    map
}

fn picker(desk: &Desk, all: &[(ResourceId, Rect)], focus: &ResourceId, p: &Look) -> El {
    let s = &p.space;
    let mut list = col()
        .key("phone-pane-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(s.s2)
        .gap(s.s1)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .scroll_margin(s.s2);
    // Done and the arrows stay under the thumb below the list, however long
    // it scrolls, in one row that takes no more height than the arrows did
    // at the list's top, so the list keeps its room above a keyboard. At
    // the accessibility sizes they could not share a row, and a pinned
    // footer would leave too little room for one whole row on the smallest
    // phone: there the arrows open the list and Done ends it, as Sessions'
    // New session does.
    let pinned = !p.large_text();
    let mut directions = directions(pinned, p);
    if !pinned {
        list = list.child(directions);
        directions = row();
    }
    for (id, _) in all {
        list = list.child(pane_choice(desk, id, id == focus, p));
    }
    list = list.child(
        picker_button(
            "phone-picker-actions",
            "Pane actions",
            "Pane actions…",
            p,
            |d| {
                d.close_phone_picker();
                d.open_phone_actions();
            },
        )
        .w_full(),
    );
    let done = picker_button(
        "phone-picker-close",
        "Close pane picker",
        "Done",
        p,
        Desk::close_phone_picker,
    );
    let (done, foot) = if pinned {
        (None, Some(directions.child(done.grow(1.5).px(0.0))))
    } else {
        (Some(done.w_full()), None)
    };
    // A real scroll tail lets the last focus ring clear the viewport too.
    let list = list.children(done).child(el().w_full().h(s.s2));
    let panel = col()
        .key("phone-pane-panel")
        .pin(Some(s.s3), Some(s.s3), Some(s.s3), Some(s.s3))
        .clip_rounded(p.radius.xl)
        .child(list)
        .children(foot.map(|controls| {
            col()
                .w_full()
                .child(rune::rule(s.hairline, p.roles.border.muted.paint()).w_full())
                .child(el().w_full().padding(s.s2).child(controls))
        }));
    let panel = Surface::menu(p, true).dress(panel, p);
    // Its modal is the frame it stands in (`phone::picker_frame`).
    el().key("phone-picker-scrim")
        .cover()
        .fill(p.roles.layer.scrim.paint())
        .child(panel)
}

/// The four arrows that move focus to the next pane that way.
fn directions(pinned: bool, p: &Look) -> El {
    let s = &p.space;
    let mut directions = row().w_full().gap(if pinned { s.s1 } else { 0.0 });
    for (label, dir, words) in [
        ("←", Direction::Left, "Focus pane left"),
        ("↑", Direction::Up, "Focus pane up"),
        ("↓", Direction::Down, "Focus pane down"),
        ("→", Direction::Right, "Focus pane right"),
    ] {
        directions = directions.child(
            picker_button(
                &format!("phone-direction-{dir:?}"),
                words,
                label,
                p,
                move |d| d.phone_toward(dir),
            )
            .grow(1.0)
            .px(0.0),
        );
    }
    directions
}

/// One pane to pick, lifted when it is the `current` one.
fn pane_choice(desk: &Desk, id: &ResourceId, current: bool, p: &Look) -> El {
    let target = id.clone();
    // Until its details load a pane is just that, said quietly: never
    // its raw id twice over.
    let named = pane_name(desk, id);
    let faint = named.is_none();
    let name = named.unwrap_or_else(|| "Pane".to_owned());
    let status = if current { " · current" } else { "" };
    let label = format!("{name} · {id}{status}");
    // Keep identity visible even when a long name needs an ellipsis.
    let words = format!("{id} · {name}{status}");
    let pick = picker_words(
        &format!("phone-pick-{id}"),
        &label,
        &words,
        faint,
        p,
        move |d| d.phone_pick(&target),
    )
    .w_full();
    if current {
        super::lifted(pick, p)
    } else {
        pick
    }
}

/// The pane's name, once its details are in.
fn pane_name(desk: &Desk, id: &ResourceId) -> Option<String> {
    desk.connection
        .topology
        .as_ref()
        .and_then(|t| t.pane(id))
        .map(crate::palette::pane_label)
        .or_else(|| {
            desk.connection
                .resources
                .entries
                .get(id)
                .and_then(|d| d.record.name.clone())
        })
}

/// Picker rows grow with their text, unlike the fixed-height toolbar.
/// At accessibility sizes a single line keeps each whole target revealable
/// even in the keyboard-reduced small phone. The full accessible name remains.
/// Focusability belongs only inside this modal: outside it Tab is terminal input.
fn picker_button(
    key: &str,
    label: &str,
    words: &str,
    p: &Look,
    action: impl Fn(&mut Desk) + Clone + 'static,
) -> El {
    picker_words(key, label, words, false, p, action)
}

/// [`picker_button`], its words in faint ink when `faint`.
fn picker_words(
    key: &str,
    label: &str,
    words: &str,
    faint: bool,
    p: &Look,
    action: impl Fn(&mut Desk) + Clone + 'static,
) -> El {
    let ink = if faint {
        p.roles.text.faint
    } else {
        p.roles.text.text
    };
    let pressed = action.clone();
    let lines = if p.large_text() { 1 } else { 2 };
    touchable(
        el().key(key.to_owned())
            .min_h(p.space.touch_min)
            .min_w(p.space.touch_min)
            .px(p.space.s3)
            .py(p.space.s2)
            .radius(p.radius.sm)
            .center(),
        p,
    )
    .label(label.to_owned())
    .child(
        text(words.to_owned())
            .key(format!("{key}-text"))
            .w_full()
            .min_w(0.0)
            .font(p.phone.label.medium())
            .color(ink.paint())
            .align(rune::Align::Center)
            .wrap_anywhere()
            .max_lines(lines)
            .a11y_hidden(),
    )
    .focusable(true)
    .on_press(move |d: &mut Desk| pressed(d))
    .on_key(move |d: &mut Desk, event, _| {
        if event.key == Key::Enter || event.key == Key::Text(" ".into()) {
            action(d);
            true
        } else {
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ResourceId;

    #[test]
    fn an_undescribed_pane_is_picked_by_a_name_not_its_raw_id() {
        let desk = crate::test_support::window();
        // No name yet: the picker says "Pane", faintly, never "@9".
        assert_eq!(super::pane_name(&desk, &ResourceId::local(9)), None);
    }
}
