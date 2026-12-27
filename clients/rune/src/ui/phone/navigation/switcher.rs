//! A horizontal, read-only session preview, separate from the searchable list.
//!
//! The card is the session's terminal in miniature, drawn by the grid's own
//! renderer: the live grid for the session on screen, else its last picture
//! (`desk/phone/previews.rs`), which a fresh read replaces in place with a
//! crossfade only when it changed. A session never seen shows a quiet
//! raised card; only a read slower than a glance earns a
//! dim caption, which fades in. The card and its caption are one page,
//! keyed by session, that a finger or an arrow brings in from the side its
//! session lies on, while the one it replaces fades where it is.
use std::sync::Arc;

use rune::{El, col, el, memo, row, text};

use super::{Desk, Look, Paint, Voice, icons};
use crate::desk::phone::previews::{LOADING_DELAY, Picture, Preview};
use crate::desk::phone::switcher::Previewed;
use crate::grid;
use crate::ui::phone::{
    close_button, glyph, hosted, inline_button, round_target, sheet, surface, touchable,
};
use crate::ui::{Cover, motion};

fn browse(desk: &mut Desk) {
    desk.close_phone_navigation();
    desk.open_phone_sessions();
}

pub(super) fn view(desk: &Desk, top: f32, p: &Look) -> El {
    let s = &p.space;
    let r = &p.roles;
    // Where you are leads, as every sheet's title does; its close ends the
    // row, as every sheet's does, beside the way to the whole list.
    let all = inline_button(
        desk,
        "phone-switcher-list",
        "All sessions",
        &icons::SIDEBAR,
        true,
        p,
    )
    .on_press(browse);
    let close = close_button(desk, "phone-switcher-close", "Close switcher", p)
        .on_press(Desk::close_phone_navigation);
    let header = sheet::header(sheet::title("Switch session", p), [all, close], p);
    let body = match desk.previewed() {
        Some((session, index, count)) => col()
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .gap(s.s3)
            .child(motion::turns(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .child(card(desk, &session, p)),
            ))
            .children(tabs(desk, p))
            .child(pager(desk, &session, index, count, p)),
        None => col()
            .w_full()
            .grow(1.0)
            .center()
            .gap(s.s3)
            .child(
                text("Session no longer available")
                    .font(p.phone.body)
                    .role("status")
                    .align(rune::Align::Center)
                    .wrap_anywhere()
                    .color(r.text.text.paint()),
            )
            .child(
                super::button("phone-switcher-browse", "All sessions", p, |d, _| browse(d))
                    .fill(r.layer.raised.paint()),
            ),
    };
    col()
        .key("phone-session-switcher")
        .cover()
        .fill(r.layer.ground.paint())
        .items_center()
        .pt(top)
        .pb(s.s3)
        .gap(s.s3)
        .child(header.max_w(super::column_max()))
        .child(body.px(super::grid::margin()).max_w(super::column_max()))
}

/// The previewed session's page: its card and caption, keyed by session
/// and carried together by the slide.
fn card(desk: &Desk, session: &Previewed, p: &Look) -> El {
    let Some(page) = desk.phone.as_ref().and_then(|p| p.switcher.as_ref()) else {
        return el();
    };
    let s = &p.space;
    let r = &p.roles;
    let current = desk.switcher_on_current();
    let ink = desk.grid_ink(p);
    let picture = desk.switcher_picture();
    let ground = match &picture {
        Picture::Shown { preview, .. } => {
            phux_client_runtime::draw::default_colors(&preview.frame, &ink.theme()).1
        }
        // The terminal may be light inside a dark page or vice versa.
        // Pair placeholder ink with the page's own raised surface.
        Picture::Waiting | Picture::Missing => r.layer.raised.paint(),
    };
    let content = match picture {
        Picture::Shown { preview, live } => {
            let name = if live {
                "live".to_owned()
            } else {
                format!("{:x}", preview.revision)
            };
            let mini = mini(desk, &preview, inner_width(desk, p), ink);
            motion::turn(mini.key(format!("phone-switcher-preview-{name}")), p)
        }
        // Nothing until a read is slower than a glance, then a dim word
        // fading in where the terminal's words will be.
        Picture::Waiting => preview_status("Loading preview…", p)
            .key("phone-switcher-loading")
            .transition(motion::fade(p))
            .enter_delay(LOADING_DELAY),
        Picture::Missing => motion::turn(
            preview_status("No preview. Tap to open.", p).key("phone-switcher-missing"),
            p,
        ),
    };
    let radius = p.radius.xl;
    let card = col()
        .key("phone-switcher-card")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(s.s3)
        .radius(radius)
        .clip_rounded(radius)
        .continuous_corners()
        .label("Open previewed session")
        .on_press(Desk::confirm_phone_switcher)
        .on_drag(|d: &mut Desk, drag, tx| d.switcher_drag(drag, tx))
        .child(motion::turns(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .clip_rounded(0.0)
                .child(content),
        ));
    let card = if current {
        card.description("Current session")
    } else {
        card
    };
    let card = touchable(surface(card, p).fill(ground), p);
    let caption = row()
        .min_h(s.s5)
        .px(s.s2)
        .gap(s.s2)
        .items_center()
        .child(glyph(&icons::PROMPT, p.icon.size.md, r.text.dim.paint()))
        .child(
            text(page.caption.clone())
                .font(p.phone.caption)
                .truncate()
                .color(r.text.dim.paint())
                .grow(1.0)
                .min_w(0.0),
        )
        // Where you are belongs with the caption, not on a bright
        // outline around the whole terminal preview.
        .children(current.then(|| {
            glyph(&icons::CHECK, p.icon.size.md, r.accent.accent_text.paint()).a11y_hidden()
        }));
    let page_el = col()
        .key(format!("phone-switcher-page-{}", session.id))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(s.s2)
        // Follows a finger one to one, and settles on the page spring.
        .live_offset(page.slide.shift.smooth(p.motion.page.enter))
        .child(card)
        .child(caption);
    motion::turn(page_el, p)
}

/// The tabs of the session you are in, every one by name, when it has
/// more than one: the card shows the tab on screen, a tap here opens
/// another.
fn tabs(desk: &Desk, p: &Look) -> Option<El> {
    let list = &desk.connection.tabs.list;
    if list.len() < 2 || !desk.switcher_on_current() {
        return None;
    }
    let s = &p.space;
    let r = &p.roles;
    let resources = desk.addressable();
    let all = resources.iter().map(|r| (&r.id, r)).collect();
    let count = list.len();
    let chips = list.iter().enumerate().map(|(index, tab)| {
        let name = crate::ui::tabs::navigation_label(desk, tab, &all);
        let (ink, font) = if tab.active {
            (r.text.text, p.phone.caption.semibold())
        } else {
            (r.text.dim, p.phone.caption.medium())
        };
        let chip = row()
            .h(s.s6)
            .max_w(crate::ui::tokens::layout::PHONE.tab_max_w)
            .px(s.s3)
            .radius(p.radius.full)
            .items_center()
            .child(text(name.clone()).font(font).color(ink.paint()).truncate());
        let chip = if tab.active { surface(chip, p) } else { chip };
        let label = format!("{name}, tab {} of {count}", index + 1);
        let pill = el()
            .key(format!("phone-switcher-tab-{index}"))
            .h(s.touch_min)
            .min_w(s.touch_min)
            .center()
            .role("tab")
            .label(label)
            .on_press(move |d: &mut Desk| {
                d.select_tab(index);
                d.close_phone_navigation();
            })
            .child(chip);
        touchable(pill, p)
    });
    Some(
        row()
            .key("phone-switcher-tabs")
            .w_full()
            .gap(s.s1)
            .items_center()
            .scroll_x()
            .scroll_edge_fade(s.s5)
            .children(chips),
    )
}

fn preview_status(message: &'static str, p: &Look) -> El {
    col().w_full().grow(1.0).center().child(
        text(message)
            .role("status")
            .font(p.phone.label)
            .align(rune::Align::Center)
            .wrap_anywhere()
            .color(p.roles.text.dim.paint()),
    )
}

/// The card's room for the picture: the column less the page's margins,
/// the card's padding and its hairline.
fn inner_width(desk: &Desk, p: &Look) -> f32 {
    let page = desk.phone.as_ref().map_or(0.0, |phone| {
        if phone.page_size[0] > 1.0 {
            phone.page_size[0]
        } else {
            phone.stage[0]
        }
    });
    let column = page.min(super::column_max()) - 2.0 * super::grid::margin();
    column - 2.0 * (p.space.s3 + p.space.hairline)
}

/// `preview` as a terminal in miniature: the grid's own cells at the
/// terminal's metrics, scaled down to `width`, anchored on its cursor row
/// (its last rows when they don't all fit, its first when they do).
fn mini(desk: &Desk, preview: &Preview, width: f32, ink: grid::Ink) -> El {
    let frame = &preview.frame;
    let metrics = desk.metrics();
    let full = [
        f32::from(frame.cols) * metrics.cell_w,
        f32::from(frame.rows) * metrics.cell_h,
    ];
    let k = if width > 0.0 && full[0] > 0.0 {
        (width / full[0]).min(1.0)
    } else {
        1.0
    };
    let tall = f32::from(preview.anchor + 1) * metrics.cell_h * k;
    let version = (
        Arc::as_ptr(frame) as usize,
        (frame.generation, frame.last_seq),
        [
            metrics.font_size,
            metrics.cell_w,
            metrics.cell_h,
            metrics.scale,
        ]
        .map(f32::to_bits),
        ink.key(),
    );
    // Named apart from the stage's grid of the same terminal.
    let cells = memo("phone-switcher-grid", version, || {
        el().child(grid::paint(
            frame,
            (false, false),
            &metrics,
            ink,
            false,
            grid::Reader::Off,
        ))
    });
    let scaled = el()
        .absolute(0.0, 0.0)
        .size(full[0], full[1])
        .origin(0.0, 0.0)
        .scale(k)
        .child(cells);
    let picture = el()
        .w(full[0] * k)
        .h(tall)
        .clip_rounded(0.0)
        .a11y_hidden()
        .child(scaled);
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .justify_end()
        .child(picture)
        .child(el().grow(1.0))
}

fn pager(desk: &Desk, session: &Previewed, index: usize, count: usize, p: &Look) -> El {
    let r = &p.roles;
    let s = &p.space;
    let name = session.name.as_str();
    let dots = if count <= 7 {
        row().gap(s.s2).center().children((0..count).map(|at| {
            let fill = if at == index {
                r.text.text
            } else {
                r.border.base
            };
            el().size(s.s2, s.s2).radius(s.s1).fill(fill.paint())
        }))
    } else {
        text(format!("{} / {count}", index + 1))
            .font(p.phone.caption.figures())
            .color(r.text.dim.paint())
    };
    let label = format!("Open {name}, session {} of {count}", index + 1);
    // The name is the session's own, crossfading with the card it names
    // rather than changing under it.
    let title = text(name.to_owned())
        .key(format!("phone-switcher-name-{}", session.id))
        .font(p.phone.body.semibold())
        .truncate()
        .min_w(0.0)
        .color(r.text.text.paint());
    let open = row()
        .key("phone-switcher-open")
        .grow(1.0)
        .min_w(0.0)
        .min_h(p.round())
        .center()
        .radius(p.radius.full)
        .px(s.s2)
        .label(&label)
        .on_press(Desk::confirm_phone_switcher)
        .child(motion::turn(title, p));
    let open = hosted(
        desk,
        touchable(motion::turns(open), p),
        crate::mobile::Control::painted("phone-switcher-open", &label, true),
    );
    let previous = step(
        desk,
        "phone-switcher-prev",
        "Previous session",
        &icons::CHEVRON_LEFT,
        -1,
        index > 0,
        p,
    );
    let next = step(
        desk,
        "phone-switcher-next",
        "Next session",
        &icons::CHEVRON_RIGHT,
        1,
        index + 1 < count,
        p,
    );
    // Over protocol 2 the list of sessions has the computers.
    let computer = (!desk.shows_two()).then(|| super::super::bars::computer(desk, p));
    col()
        .w_full()
        .gap(s.s2)
        .items_center()
        .children(computer)
        .child(surface(
            row()
                .w_full()
                .gap(s.s2)
                .items_center()
                .radius(p.radius.full)
                .child(previous)
                .child(open)
                .child(next),
            p,
        ))
        .child(dots.a11y_hidden())
}

fn step(
    desk: &Desk,
    key: &'static str,
    label: &'static str,
    icon: &'static rune::Icon,
    direction: isize,
    enabled: bool,
    p: &Look,
) -> El {
    let ink = if enabled {
        p.roles.text.text
    } else {
        p.roles.text.faint
    };
    let button = round_target(key, label, p)
        .child(glyph(icon, p.icon.grid, ink.paint()))
        .disabled(!enabled)
        .on_press(move |d: &mut Desk, tx: &mut rune::Tx| d.step_phone_switcher(direction, tx));
    hosted(
        desk,
        button,
        crate::mobile::Control::painted(key, label, enabled),
    )
}
