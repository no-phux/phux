//! Phone-only spatial canvas and its transient pane map. No
//! transforms scale terminal glyphs; Rune springs layout boxes and offsets.

use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::PHONE;
use phux_client_core::layout::Direction;
use phux_protocol::ids::ResourceId;
use rune::{El, Key, col, el, row, text};

use super::phone::{Look, touchable};
use super::tokens::{Paint, Tier};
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
    let key = desk.page_key();
    // The pane map floats above the viewport without changing the PTY size.
    let viewport = el()
        .key("phone-spatial-stage")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .min_w(0.0)
        .clip_rounded(0.0)
        .on_layout(|d: &mut Desk, r| d.phone_stage_laid_out([r[2], r[3]]))
        .children(peek(desk, phone, &page))
        .child(pager(phone, &key, content, &page))
        .children(
            (phone.navigating() && !desk.pane_swipe_blocked())
                .then(|| minimap(&all, &shown.resource, &page)),
        );
    area.key("phone-spatial-shell")
        .on_layout(|d: &mut Desk, r| d.phone_shell_laid_out(r))
        .child(viewport)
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
        .offset(phone.travel[0], phone.travel[1])
        .offset_motion(if phone.navigating() {
            rune::Spring::NONE
        } else {
            page_spring(p)
        })
        .motion(page_spring(p));
    // A pinch scales the text live about the fingers, inside the canvas a
    // drag carries; the viewport clips.
    let mut zoom = el()
        .key("phone-canvas-zoom")
        .absolute(0.0, 0.0)
        .size(cw, ch)
        .live_scale(phone.pinch.scale.smooth(p.motion.settle.enter))
        .live_offset(phone.pinch.shift.smooth(p.motion.settle.enter));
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
/// carries it; lifted, it springs home, or slides off as the next tab or
/// session slides in from the other side, parked off the stage until that
/// one shows.
fn pager(phone: &Phone, key: &str, content: El, p: &Look) -> El {
    let swipe = &phone.swipe;
    let leaving = (swipe.leaving.as_ref()).is_some_and(|(name, _)| name == key);
    let x = if leaving {
        swipe.arrival.unwrap_or(0.0) * phone.stage[0]
    } else if swipe.paging {
        swipe.page
    } else {
        0.0
    };
    let page = el()
        .key(format!("phone-page-{key}"))
        .cover()
        .offset(x, 0.0)
        .offset_motion(if swipe.paging {
            rune::Spring::NONE
        } else {
            page_spring(p)
        })
        .child(content);
    let way = if swipe.paging {
        (swipe.page != 0.0).then(|| swipe.page.signum())
    } else {
        swipe.arrival
    };
    let Some(way) = way else { return page };
    page.transition(super::motion::page(way, p))
}

/// Under the sliding page, in the strip it uncovers: quietly, where a
/// lift goes, in the page's own type rather than a button. A tab is named
/// as the strip names it; another session carries its name over a "Next"
/// or "Previous session" line, lit once lifting commits. Nothing at
/// either end, where the page only gives.
fn peek(desk: &Desk, phone: &Phone, p: &Look) -> Option<El> {
    use crate::desk::phone::swipe::Beside;
    let swipe = &phone.swipe;
    if !swipe.paging {
        return None;
    }
    let next = desk.page_target(swipe.page)?;
    let w = phone.stage[0];
    let forward = swipe.page < 0.0;
    let (name, over, commit) = match &next {
        Beside::Tab(at) => {
            let tab = desk.connection.tabs.list.get(*at)?;
            let commit = crate::desk::phone::swipe::PAGE_COMMIT;
            (desk.tab_label(tab), None, commit)
        }
        Beside::Session(name) => {
            let over = if forward {
                "Next session"
            } else {
                "Previous session"
            };
            let commit = crate::desk::phone::swipe::SESSION_COMMIT;
            (name.clone(), Some(over), commit)
        }
    };
    // The page shows less than the finger travels into another session, so
    // the cue reads the finger's own share of the way to committing.
    let travel = match next {
        Beside::Tab(_) => swipe.page.abs(),
        Beside::Session(_) => swipe.page.abs() / crate::desk::phone::swipe::SESSION_GIVE,
    };
    let lit = travel >= w * commit;
    let ink = if lit {
        p.roles.text.text.paint()
    } else {
        p.roles.text.dim.paint()
    };
    let gap = swipe.page.abs().min(w);
    let words = if forward {
        format!("{name} ›")
    } else {
        format!("‹ {name}")
    };
    let cue = col()
        .key("phone-page-peek")
        .max_w((gap - 2.0 * p.space.s3).max(0.0))
        .gap(p.space.s1)
        .items_center()
        .opacity((travel / (w * commit).max(1.0)).min(1.0))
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
    // The uncovered strip reads as the layer under the page.
    let lane = row()
        .absolute(if forward { w - gap } else { 0.0 }, 0.0)
        .w(gap)
        .h_full()
        .center()
        .fill(p.roles.layer.sidebar.paint())
        .inert()
        .a11y_hidden();
    Some(lane.child(cue))
}

fn minimap(all: &[(ResourceId, Rect)], focus: &ResourceId, p: &Look) -> El {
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
    for (id, r) in all {
        let ink = if id == focus {
            p.roles.accent.accent
        } else {
            p.roles.border.control
        };
        map = map.child(
            el().key(format!("phone-map-pane-{id}"))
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
            "Terminal actions",
            "Terminal actions…",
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
        .radius(p.radius.md)
        .continuous_corners()
        .clip_rounded(p.radius.md)
        .fill(p.roles.layer.overlay.paint())
        .child(list)
        .children(foot.map(|controls| {
            col()
                .w_full()
                .child(rune::rule(s.hairline, p.roles.border.muted.paint()).w_full())
                .child(el().w_full().padding(s.s2).child(controls))
        }));
    let panel = p.elevate(panel, Tier::Floating);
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
    for (label, dir) in [
        ("←", Direction::Left),
        ("↑", Direction::Up),
        ("↓", Direction::Down),
        ("→", Direction::Right),
    ] {
        directions = directions.child(
            picker_button(
                &format!("phone-direction-{dir:?}"),
                &format!("Focus pane {dir:?}"),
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
    let name = pane_name(desk, id);
    let status = if current { " · current" } else { "" };
    let label = format!("{name} · {id}{status}");
    // Keep identity visible even when a long name needs an ellipsis.
    let words = format!("{id} · {name}{status}");
    let pick = picker_button(&format!("phone-pick-{id}"), &label, &words, p, move |d| {
        d.phone_pick(&target);
    })
    .w_full();
    if current {
        super::lifted(pick, p)
    } else {
        pick
    }
}

fn pane_name(desk: &Desk, id: &ResourceId) -> String {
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
        .unwrap_or_else(|| id.to_string())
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
            .color(p.roles.text.text.paint())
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
