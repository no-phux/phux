//! Touch-first session browsing and contextual actions, separate from search
//! commands. Ordinary chrome stays fixed; large text scrolls the whole body.
//!
//! Sessions share one grid: session names anchor inset pane groups.
//! Actions retain grouped cards. Both use touch-height rows.

use crate::ui::tokens::Voice;
use rune::{El, Key, Tx, col, el, row, text, text_input};

use super::{Desk, Look};
use crate::desk::phone::Phone;
use crate::desk::phone::navigation::Page;
use crate::ui::tokens::Paint;
use crate::ui::{icons, pressable};

mod actions;
mod connections;
mod dock;
mod grid;
mod inventory;
mod layer;
mod menu;
mod resource;
mod section;
mod states;
mod switcher;
#[cfg(feature = "line2")]
pub(in crate::ui) mod two;
use crate::ui::Cover;
use actions::actions;
use connections::view as connections;
use inventory::session_list;
#[cfg(test)]
use inventory::{matches, terms};
pub(in crate::ui) use layer::{OVER, frost, page_header};
use layer::{drawer, layer};
pub(crate) use menu::native as native_menu;
use resource::resource_row;
use states::empty_state;

pub(in crate::ui) fn view(desk: &Desk, top: f32) -> Option<El> {
    let phone = desk.phone.as_ref()?;
    // A finger pulling the drawer in from the left edge shows Sessions
    // before it is open: inert, following the finger, not yet a modal.
    let pull = phone.swipe.pull.filter(|_| desk.phone_page().is_none());
    let page = desk.phone_page().or_else(|| pull.map(|_| Page::Sessions))?;
    let p = &super::page_look(desk);
    if page == Page::Switcher {
        let switcher = layer(desk, switcher::view(desk, top, p), page, top, p);
        return Some(modal(switcher, page, "Switch session", true, p));
    }
    let title = match page {
        Page::Sessions => "Sessions",
        Page::Actions => "Pane actions",
        Page::Switcher => unreachable!(),
    };
    let header = header(desk, title, page != Page::Sessions, p);
    let body = match page {
        Page::Sessions => sessions(desk, phone, p),
        Page::Actions => actions(desk, p),
        Page::Switcher => unreachable!(),
    };
    let sheet = col()
        .key("phone-navigation-page")
        .cover()
        .items_center()
        .pt(top)
        .on_layout(|d: &mut Desk, rect| {
            if let Some(phone) = &mut d.phone {
                phone.page_size = [rect[2], rect[3]];
            }
        })
        .child(header)
        .child(body.max_w(column_max()))
        .children(menu::view(desk, p))
        .children(notices_over(desk, top, p));
    let sheet = drawer(desk, sheet, page, p);
    // Pulled or open, Sessions is the one element in the one frame, so a
    // lift that opens it springs on from where the finger left it rather
    // than swapping a pulled copy for an open one, the two crossfading.
    // Not yet open: nothing to own, and nothing it can be pressed for.
    let open = pull.is_none();
    let sheet = if open { sheet } else { sheet.inert() };
    Some(modal(
        layer(desk, sheet, page, top, p),
        page,
        title,
        open,
        p,
    ))
}

/// What is said of something done on the page of a computer over protocol 2,
/// where the page would cover it.
fn notices_over(desk: &Desk, top: f32, p: &Look) -> Option<El> {
    let room = || {
        el().key("phone-navigation-notices")
            .pin(
                Some(0.0),
                Some(top + super::top_bar_slot()),
                Some(0.0),
                Some(0.0),
            )
            .children(super::notices(desk, p))
    };
    desk.shows_two().then(room)
}

/// An open page's modal: the frame its layer comes and goes in, which owns
/// the dock its search is typed with. The page goes as its layer does.
/// While a finger still pulls Sessions in (not `open`), the same frame,
/// inert.
fn modal(layer: El, page: Page, title: &'static str, open: bool, p: &Look) -> El {
    let (key, leaving) = layer::modal_motion(page, p);
    let frame = super::frame(key, el().child(layer))
        .label(title)
        .transition(super::motion::holding(leaving))
        .paint_order(layer::frame_order(page));
    if !open {
        return frame.inert();
    }
    frame
        .modal(true, Desk::close_phone_navigation)
        .on_key(|d: &mut Desk, event, tx| d.phone_navigation_key(event, tx))
        .on_paste(|_: &mut Desk, _, _| {})
}

/// Sessions' and Pane actions' header, every page's ([`page_header`]): the
/// title on the page margin and the round close where the terminal's ⋯
/// stood. The title takes the bar's capped type, so at the largest text
/// sizes it keeps beside its close and leaves the room to the list.
fn header(desk: &Desk, title: &'static str, grabber: bool, p: &Look) -> El {
    // In the Tab order first, as Done was: opening Sessions focuses it,
    // never the search field, which would bring the keyboard up.
    let close = super::close_button(desk, "phone-navigation-close", "Close", p)
        .focusable(true)
        .on_press(Desk::close_phone_navigation);
    let title = crate::ui::Header::new(crate::ui::HeaderSize::Page, title)
        .build(p)
        .wrap_anywhere()
        .key("phone-navigation-heading");
    let title = if grabber {
        crate::ui::phone::sheet::below_grabber(title, p)
    } else {
        title
    };
    page_header(None, title, close, p).max_w(column_max())
}

/// The widest a phone column grows (an iPad's is centred).
const fn column_max() -> f32 {
    phux_design::tokens::LAYOUT.content_max.phone_column
}

/// A row nested in a padded panel: the panel's radius less its inset.
fn nested(p: &Look) -> f32 {
    p.nested(p.radius.xl, p.space.s1)
}

/// A floating panel of rows, such as the long-press menu: rows inset by
/// [`nested`] so each press keeps its own rounded shape.
fn panel(p: &Look) -> El {
    col()
        .w_full()
        .padding(p.space.s1)
        .radius(p.radius.xl)
        .continuous_corners()
        .fill(p.roles.layer.raised.paint())
}

/// A grouped surface: `rows` edge to edge on one card with inset hairlines.
/// The first and last rows take the card's corners, so a press fills the
/// row to the card's edge.
fn card(rows: impl IntoIterator<Item = El>, p: &Look) -> El {
    let rows: Vec<El> = rows.into_iter().collect();
    let last = rows.len().saturating_sub(1);
    let r = p.radius.lg;
    let mut surface = col()
        .w_full()
        .radius(r)
        .continuous_corners()
        .fill(grid::card_fill(p));
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            surface = surface.child(separator(p));
        }
        let top = if i == 0 { r } else { 0.0 };
        let bottom = if i == last { r } else { 0.0 };
        surface = surface.child(row.corners([top, top, bottom, bottom]).continuous_corners());
    }
    surface
}

fn control(
    key: &str,
    label: &str,
    p: &Look,
    action: impl Fn(&mut Desk, &mut Tx) + Clone + 'static,
) -> El {
    let target = pressable(key, p)
        .min_h(p.space.touch_min)
        .min_w(p.space.touch_min)
        .px(p.space.s3)
        .radius(p.radius.md)
        .continuous_corners()
        .items_center()
        .label(label.to_owned())
        .focusable(true);
    activate(target, action)
}

/// Inline controls and the dock share the same keyboard and touch actions.
fn activate(target: El, action: impl Fn(&mut Desk, &mut Tx) + Clone + 'static) -> El {
    let pressed = action.clone();
    target
        .on_press(move |d: &mut Desk, tx: &mut Tx| pressed(d, tx))
        .on_key(move |d: &mut Desk, event, tx| {
            if event.key == Key::Enter || event.key == Key::Text(" ".into()) {
                action(d, tx);
                true
            } else {
                false
            }
        })
}

fn button(
    key: &str,
    label: &str,
    p: &Look,
    action: impl Fn(&mut Desk, &mut Tx) + Clone + 'static,
) -> El {
    control(key, label, p, action).child(
        text(label.to_owned())
            .font(p.phone.label.medium())
            .color(p.roles.text.text.paint())
            .truncate()
            .a11y_hidden(),
    )
}

fn note(words: impl Into<String>, p: &Look) -> El {
    el().w_full()
        .px(p.space.s3)
        .py(p.space.s3)
        .child(crate::ui::note(crate::ui::Note::Body, words, p))
}

#[cfg(feature = "line2")]
use two::{footer as two_footer, other_version};

#[cfg(not(feature = "line2"))]
const fn other_version(_: &Desk, _: &Look) -> Option<El> {
    None
}

#[cfg(not(feature = "line2"))]
fn two_footer(_: &Desk, _: &str, _: &Look) -> El {
    el()
}

/// The sessions of the computer on the phone.
fn inventory_of(desk: &Desk, query: &str, p: &Look) -> El {
    #[cfg(feature = "line2")]
    if let Some(sessions) = two::sessions(desk, &inventory::terms(query), p) {
        return sessions;
    }
    #[cfg(not(feature = "line2"))]
    let _ = query;
    session_list(desk, p)
}

fn sessions(desk: &Desk, phone: &Phone, p: &Look) -> El {
    let s = &p.space;
    let search = search(phone, p);
    let query = phone.query.text.trim();
    let inventory = inventory_of(desk, query, p).key("phone-session-inventory");
    // Done dismisses the keyboard, not the filter. Keep matches (including
    // Show all) in place, with destinations still reachable below them.
    let destinations = (!phone.query.focused).then(|| {
        col()
            .key("phone-session-destinations")
            .w_full()
            .gap(grid::block_gap(p))
            .child(connections(desk, p))
            // Protocol 2 has Inbox in place of the Pane actions button.
            .children(desk.shows_two().then(|| {
                card([actions::action_row(desk, crate::keys::Shortcut::Settings, p)], p)
            }))
            .children(other_version(desk, p))
    });
    let list = col().w_full().gap(grid::block_gap(p));
    let large_text = p.large_text();
    let starter = crate::features::starter(desk);
    // A paired dock owns its launch feedback. Search keeps actions with
    // the results; at large text lead with the inventory before Connections.
    let list = if !query.is_empty() {
        list.children(crate::features::session_actions(desk, p))
            .child(inventory)
            .children(destinations)
    } else if starter.is_none() && !phone.query.focused {
        list.children(destinations)
            .children(crate::features::session_actions(desk, p))
            .child(inventory)
    } else if large_text {
        list.child(inventory).children(destinations)
    } else {
        list.children(destinations).child(inventory)
    };
    let footer = if desk.shows_two() {
        two_footer(desk, query, p)
    } else {
        dock::footer(desk, query, starter, p)
    };
    let margin = grid::margin();
    // The scroller spans the page and its content keeps the margin, so a
    // keyboard ring around a card-wide row is never cut by the viewport.
    // It keeps its place for the next visit, and opens where it was for a
    // kept search, else around the pane on screen.
    let scroller = col()
        .key("phone-session-list")
        .w_full()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(phone.sessions_scroll.follow())
        .on_layout_tx(move |d: &mut Desk, rect, tx| d.reveal_phone_sessions(large_text, rect, tx));
    // At large text sizes these controls can each be taller than the
    // ordinary list viewport. Let the whole body scroll, including search
    // and New session, rather than pinning oversized chrome over the list.
    if large_text {
        return col().w_full().grow(1.0).min_h(0.0).pb(s.s3).child(
            scroller.h_full().scroll_margin(s.s1).child(
                col()
                    .w_full()
                    .px(margin)
                    .pt(s.s1)
                    .gap(grid::block_gap(p))
                    .child(search)
                    .child(list)
                    .child(footer)
                    // A real tail protects the last outside focus ring
                    // where reveal margins cannot scroll farther.
                    .child(el().w_full().h(s.s1).inert().a11y_hidden()),
            ),
        );
    }
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pb(s.s3)
        // The list scrolls under a fade that starts clear of the search
        // field, so a card is never cut flush along the field's edge.
        .child(el().w_full().px(margin).pb(s.s2).child(search))
        .child(
            scroller
                .grow(1.0)
                .scroll_edge_fade(s.s4)
                .scroll_margin(s.s2)
                .child(list.px(margin).py(s.s2)),
        )
        .child(row().w_full().px(margin).pt(s.s1).center().child(footer))
}

/// The session search: the magnifier in the rows' leading column, the
/// field, and Clear once there is a query.
fn search(phone: &Phone, p: &Look) -> El {
    let s = &p.space;
    let dim = p.roles.text.dim.paint();
    let ink = p.roles.text.text.paint();
    // The lead role: an iOS field under 16 points zooms the page.
    // The line sits on the field's centre line, with the magnifier: equal
    // room above and below it at every text size.
    let line = p.phone.lead.line_px();
    let magnifier = grid::glyph(p);
    let search = text_input(&phone.query, p.phone.lead)
        .key("phone-session-query")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .min_h(s.touch_min)
        .py(((s.touch_min - line) / 2.0).max(s.s2))
        .label("Search sessions, panes, agents, and folders")
        .color(ink)
        // Past the grid's text cap the full hint is cut mid-word on a
        // phone; the page's title already says what is searched.
        .placeholder(
            if p.type_scale > crate::desk::accessibility::GRID_CAP {
                "Search"
            } else {
                "Search sessions"
            },
            dim,
        )
        .on_edit(phone_query)
        .on_input_change(Desk::phone_search_edited)
        .on_input_key(|d: &mut Desk, event, tx| d.phone_navigation_key(event, tx))
        .on_submit(|d: &mut Desk, tx| d.blur_phone_search(tx));
    let search = row()
        .key("phone-session-search")
        .w_full()
        .pl(grid::inset(p))
        .pr(grid::clear_inset(p))
        .gap(s.s2)
        .items_center()
        .radius(p.radius.lg)
        .continuous_corners()
        .fill(p.roles.layer.raised.paint())
        // The magnifier sits in the leading column the rows' marks use, at
        // their size, and the text starts where their titles do.
        .child(
            grid::lead_slot(rune::icon(&icons::SEARCH, magnifier).color(dim), line, p)
                .key("phone-session-search-mark")
                .a11y_hidden(),
        )
        .child(search)
        .children((!phone.query.text.is_empty()).then(|| {
            control(
                "phone-session-clear",
                "Clear search",
                p,
                Desk::clear_phone_search,
            )
            .px(0.0)
            .center()
            .preserve_focus_on_press(true)
            .child(
                rune::icon(&icons::CLOSE, p.icon.grid)
                    .color(dim)
                    .a11y_hidden(),
            )
        }));
    // Increased contrast keeps the field's edge; otherwise the fill alone
    // reads as a field, as a system search field does.
    if p.increased_contrast || p.forced {
        search.border(s.hairline, p.roles.border.control.paint())
    } else {
        search
    }
}

/// The session search's text, which exists while the phone page does.
#[expect(
    clippy::expect_used,
    reason = "the search is drawn only on the phone page"
)]
const fn phone_query(d: &mut Desk) -> &mut rune::TextEdit {
    &mut d.phone.as_mut().expect("phone").query
}

/// An inset hairline between touch rows, from the text column to the
/// trailing column, with clear space inside both card edges.
fn separator(p: &Look) -> El {
    separator_at(grid::text_x(p), p).pr(grid::inset(p))
}

fn separator_at(lead: f32, p: &Look) -> El {
    el().w_full()
        .pl(lead)
        .child(
            el().w_full()
                .h(p.space.hairline)
                .fill(p.roles.border.muted.paint()),
        )
        .a11y_hidden()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_search_matches_words_across_inventory_fields() {
        assert!(matches(
            &terms("API CLAUDE"),
            &["api", "Claude Code", "/src/server"]
        ));
        assert!(matches(&terms("日本"), &["日本語"]));
        assert!(!matches(&terms("api missing"), &["api", "Claude Code"]));
    }
}
