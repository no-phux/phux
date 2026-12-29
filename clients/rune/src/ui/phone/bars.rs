//! The phone's top bar (back, where you are, more) and its
//! tab pills: 44-point touch targets, on opaque surfaces or the native
//! host's Liquid Glass for the floating round buttons.

use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::PHONE;
use phux_design::State;
use rune::{Color, El, col, el, row, text};

use super::{Look, floating_round, glyph, hosted, icons, news, surface, touchable};
use crate::desk::Desk;
use crate::ui::item::Item;
use crate::ui::state_marks::face;
use crate::ui::tokens::Paint;

mod companion;
mod words;
pub(super) use words::pane_title;
use words::words;

pub(super) fn top_bar(desk: &Desk, p: &Look) -> El {
    let s = &p.space;
    let (title, detail, session) = words(desk);
    let place = place(desk, title, detail, session, p);
    // What's new lives behind ⋯ (Pane actions); its unread dot rides
    // on ⋯.
    let unread = desk.news.unread.then(|| news::unread_tone(p));
    let trailing = floating_round(
        desk,
        "phone-more",
        if unread.is_some() {
            "Pane actions, What's new has updates"
        } else {
            "Pane actions"
        },
        &icons::MORE,
        "ellipsis",
        unread,
        p,
    )
    .on_press(Desk::open_phone_actions);
    row()
        .key("phone-top")
        .on_layout(|d: &mut Desk, r| {
            if let Some(phone) = d.phone.as_mut() {
                phone.top_bar_h = r[3];
            }
        })
        .w_full()
        .px(s.s3)
        .pb(s.s1)
        .gap(s.s1)
        // The round buttons keep the bar's first 44 points: a place whose
        // two lines outgrow it at the largest text sizes grows the bar
        // downward, so ⋯ stays where every page's close stands
        // (`navigation::page_header`).
        .items_start()
        .window_drag()
        .child(back(desk, p))
        .child(place)
        .children(crate::features::titlebar(desk, p))
        .children(companion::button(desk, p))
        .children(leave_demo(desk, p))
        .child(trailing)
}

/// The demo host's way out, which also says that it is one: back to
/// pairing, as Connections goes there with no computer open.
fn leave_demo(desk: &Desk, p: &Look) -> Option<El> {
    desk.demo().then(|| {
        crate::ui::button(
            "phone-demo-exit",
            "Exit demo",
            rune_kit::ButtonVariant::Outline,
            crate::ui::Size::SMALL.touch(true),
            p,
        )
        .label("Demo. Exit and pair a computer")
        .on_press(|d: &mut Desk, _: &mut rune::Tx| d.toggle_machines())
    })
}

/// Back to Sessions, carrying the needs-you dot while a pane off screen
/// asks: the way to it is one tap from the terminal, whatever it shows.
fn back(desk: &Desk, p: &Look) -> El {
    let waiting = waiting_elsewhere(desk);
    let label = match waiting {
        0 => "Sessions".to_owned(),
        n => format!(
            "Sessions, {}",
            phux_design::plural("count.needs_you", n as u64).unwrap_or_default()
        ),
    };
    let dot = (waiting > 0).then(|| p.status.state(State::NeedsYou).tone.ink);
    floating_round(
        desk,
        "phone-back",
        &label,
        &icons::CHEVRON_LEFT,
        "chevron.left",
        dot,
        p,
    )
    .on_press(Desk::open_phone_sessions)
}

/// Panes that need you other than the one on screen, whose own state the
/// title's subtitle already says.
fn waiting_elsewhere(desk: &Desk) -> usize {
    let shown = desk.shown_resource();
    desk.addressable()
        .iter()
        .filter(|r| Some(&r.id) != shown && desk.activities.waits_on_you(&r.id))
        .count()
}

/// Where you are, as an iOS navigation title: the pane over its session,
/// state and computer, plain on the terminal's ground rather than boxed.
/// One touch target tall; a tap opens the session switcher (Connections
/// with no pane on screen).
fn place(desk: &Desk, title: String, detail: Option<String>, session: bool, p: &Look) -> El {
    let s = &p.space;
    // A session to switch from: until one exists the place opens
    // Connections, as it does with nothing on screen.
    let switches = session && desk.connection.shown.is_some();
    let name = if switches {
        "Switch session"
    } else {
        "Connections"
    };
    let tone = focused_tone(desk, p);
    // A pane with no title of its own leads with the line below it.
    let (title, detail) = match detail {
        Some(detail) if title.trim().is_empty() => (detail, None),
        detail => (title, detail),
    };
    // A focus or a state moving on crosses each line over: the one
    // arriving fades in as the one leaving fades out, so the bar is never
    // empty between them. Under Reduce Motion they change at once.
    let lines = crate::ui::motion::turns(col())
        .min_w(0.0)
        .shrink()
        .child(
            row()
                .w_full()
                .gap(s.s1)
                .items_center()
                .min_w(0.0)
                .child(
                    text(title.clone())
                        .key(format!("phone-place-title-{title}"))
                        .min_w(0.0)
                        .shrink()
                        .font(p.phone.lead.semibold())
                        .color(p.roles.text.text.paint())
                        .truncate()
                        .transition(crate::ui::motion::fade_on(p.motion.select, p)),
                )
                .children(detail.is_none().then(|| chevron(p))),
        )
        .children(detail.map(|detail| {
            row()
                .w_full()
                .gap(s.s1)
                .items_center()
                .min_w(0.0)
                .child(
                    text(detail.clone())
                        .key(format!("phone-place-detail-{detail}"))
                        .min_w(0.0)
                        .shrink()
                        .font(p.phone.caption)
                        .color(tone)
                        .truncate()
                        .transition(crate::ui::motion::fade_on(p.motion.select, p)),
                )
                .child(chevron(p))
        }));
    let place = row()
        .key("phone-place")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .min_h(p.round())
        .px(s.s2)
        .radius(p.radius.md)
        .continuous_corners()
        .items_center()
        .label(name)
        .on_press(move |d: &mut Desk| {
            if switches {
                d.open_phone_switcher();
            } else {
                d.toggle_machines();
            }
        })
        .child(lines);
    touchable(place, p)
}

/// The place's menu below: the disclosure every list draws, open.
fn chevron(p: &Look) -> El {
    crate::ui::rows::disclosure(false, p.icon.size.sm, p)
}

/// The computer's pill, shown in the session switcher: tapping it opens
/// Connections. The terminal screen spends no row on it; the top bar's
/// subtitle names the computer instead.
pub(super) fn computer(desk: &Desk, p: &Look) -> El {
    let machine = desk.machines.label();
    let s = &p.space;
    let dot = s.s2;
    let pill = row()
        .max_w(PHONE.tab_max_w)
        .min_h(s.s8)
        .px(s.s3)
        .gap(s.s2)
        .items_center()
        .radius(p.radius.full)
        .child(
            el().size(dot, dot)
                .radius(dot / 2.0)
                .fill(p.status.state(desk.link_state()).tone.ink),
        )
        .child(
            text(machine.to_owned())
                .min_w(0.0)
                .shrink()
                .font(p.phone.label.medium())
                .color(p.roles.text.text.paint())
                .truncate(),
        )
        .child(chevron(p));
    let label = format!("Connections · {machine} · {}", desk.link_word());
    let key = "phone-switcher-computer";
    let hit = el()
        .key(key)
        .min_h(p.round())
        .min_w(p.round())
        .center()
        .label(&label)
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.phone_connections(tx))
        .child(surface(pill, p));
    row().w_full().center().child(hosted(
        desk,
        touchable(hit, p),
        crate::mobile::Control::painted(key, &label, true),
    ))
}

/// The computer a native host is attached to, once a terminal is on screen.
/// The desktop-hosted phone is the computer it runs on.
fn native_machine(desk: &Desk) -> Option<&str> {
    (desk.native.is_some() && desk.connection.shown.is_some()).then(|| desk.machines.label())
}

/// The shown pane's state ink, as every mark of it draws; quiet ink for
/// a plain shell.
fn focused_tone(desk: &Desk, p: &Look) -> Color {
    let mark = desk
        .connection
        .shown
        .as_ref()
        .map(|shown| desk.activities.mark(&shown.resource));
    match mark {
        Some(mark) if mark != crate::activity::Mark::None && !desk.offline() => face(mark, p).ink,
        _ => p.roles.text.dim.paint(),
    }
}

/// Keep the row name and action in place while the choices scroll.
fn choices(key: &'static str, p: &Look) -> El {
    row()
        .key(key)
        .w(0.0)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .scroll_x()
        .scroll_edge_fade(p.space.s5)
        .scroll_margin(p.space.s5)
}

fn row_name(name: &'static str, p: &Look) -> El {
    text(name)
        .font(p.phone.caption.semibold())
        .color(p.roles.text.dim.paint())
        .min_w(p.space.touch_min)
        .a11y_hidden()
}

/// Raise the terminal's keyboard from under the thumb, for a pane that takes
/// typing while its keyboard is down.
fn keyboard_button(desk: &Desk, p: &Look) -> Option<El> {
    let down = desk.phone.as_ref().is_some_and(|phone| !phone.keyboard);
    let terminal = desk
        .shown_resource()
        .is_some_and(|id| crate::features::draws(desk, id).is_none() && !desk.is_document(id));
    let live = desk.keyboard().is_some_and(|(_, view)| view.is_some());
    if !down || !terminal || !live {
        return None;
    }
    let (key, label) = ("phone-keyboard-show", "Show keyboard");
    let button = touchable(
        el().key(key)
            .size(p.space.touch_min, p.space.touch_min)
            .radius(p.radius.full)
            .center()
            .label(label)
            .on_press(Desk::show_phone_keyboard)
            .child(glyph(
                &icons::KEYBOARD_SHOW,
                p.icon.size.md,
                p.roles.accent.accent_text.paint(),
            )),
        p,
    );
    let control = crate::mobile::Control::painted(key, label, !desk.offline());
    Some(hosted(desk, button, control))
}

/// A compact tab switcher and add action under the thumb. While typing,
/// those rows go to the terminal.
pub(super) fn tab_pills(desk: &Desk, p: &Look) -> Option<El> {
    let several = desk.connection.tabs.list.len() > 1;
    // A lone + creates a terminal pane, not a conversation. Multiple
    // tabs still need their navigation strip on either surface.
    let terminal = desk
        .shown_resource()
        .is_some_and(|id| crate::features::draws(desk, id).is_none());
    if desk.phone_tabs_tucked() || (!several && !terminal) {
        return None;
    }
    let s = &p.space;
    let mut pills = choices("phone-tabs", p);
    let resources = desk.addressable();
    let all = resources.iter().map(|r| (&r.id, r)).collect();
    for (index, tab) in desk.connection.tabs.list.iter().enumerate() {
        pills = pills.child(tab_pill(desk, index, tab, &all, p));
    }
    let (key, label) = if several {
        ("phone-tab-new", "New tab")
    } else {
        ("phone-add", "New pane")
    };
    let new = touchable(
        el().key(key)
            .size(s.touch_min, s.touch_min)
            .radius(p.radius.full)
            .center()
            .label(label)
            .on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
                if several {
                    d.new_tab();
                } else {
                    d.phone_action(crate::keys::Shortcut::NewTerminal, tx);
                }
            })
            .child(glyph(
                &icons::PLUS,
                p.icon.size.md,
                p.roles.accent.accent_text.paint(),
            )),
        p,
    );
    let control = crate::mobile::Control::painted(key, label, !desk.offline());
    let new = hosted(desk, new, control);
    // One touch target tall: the strip spends no rows the terminal could.
    let strip = row()
        .key("phone-tab-strip")
        .w_full()
        .px(s.s3)
        .gap(s.s1)
        .center()
        .children(several.then(|| row_name("Tabs", p)))
        .children(several.then_some(pills))
        .child(new)
        .children(keyboard_button(desk, p));
    // A modal owns the current group until it closes; with the link down
    // nothing here can reach the server.
    Some(if desk.offline() || desk.modal().is_some() {
        strip.inert()
    } else {
        strip
    })
}

/// A split tab's panes, one chip each, and a split action beside the one
/// shown: the phone shows one pane at a time and this is how to change it.
pub(super) fn pane_pills(desk: &Desk, p: &Look) -> Option<El> {
    let panes = desk.phone_split_panes();
    if panes.is_empty() || desk.phone_panes_tucked() {
        return None;
    }
    Some(pane_strip(desk, panes, p))
}

// Remount only this invisible marker on selection or keyboard dismissal.
// The label keeps its identity throughout the change, and scrolling by
// hand doesn't trigger another reveal.
fn reveal_selection(strip: &'static str, key: String) -> El {
    el().key(format!("{key}-reveal"))
        .pin(Some(0.0), Some(0.0), None, None)
        .a11y_hidden()
        .on_mount(move |_: &mut Desk, tx: &mut rune::Tx| {
            tx.scroll_into_view_in(strip, key.clone());
        })
}

fn pane_strip(desk: &Desk, panes: Vec<phux_protocol::ids::ResourceId>, p: &Look) -> El {
    let s = &p.space;
    let shown = desk.shown_resource();
    let count = panes.len();
    let mut pills = choices("phone-panes", p);
    for (index, id) in panes.into_iter().enumerate() {
        let active = Some(&id) == shown;
        let name = desk.addressable_of(&id).map_or_default(|r| r.label);
        let mut label = format!("Pane {} of {count}", index + 1);
        if !name.trim().is_empty() {
            label.push_str(", ");
            label.push_str(&name);
        }
        let (ink, font) = if active {
            (p.roles.accent.on_accent, p.phone.label.semibold())
        } else {
            (p.roles.text.dim, p.phone.label.medium())
        };
        let chip = row()
            .h(s.s8)
            .min_w(s.s8)
            .px(s.s1)
            .radius(p.radius.md)
            .continuous_corners()
            .center()
            .child(text((index + 1).to_string()).font(font).color(ink.paint()));
        let chip = if active {
            chip.fill(p.roles.accent.accent.paint())
        } else {
            surface(chip, p)
        };
        let pill = el()
            .key(crate::ui::element_keys::phone_pane_chip(index))
            .h(s.touch_min)
            .min_w(s.touch_min)
            .radius(p.radius.md)
            .center()
            .role("tab")
            .focus_selected(active)
            .label(label)
            .on_press(move |d: &mut Desk| d.phone_pick(&id))
            .child(chip)
            .children(active.then(|| {
                reveal_selection(
                    "phone-panes",
                    crate::ui::element_keys::phone_pane_chip(index),
                )
            }));
        pills = pills.child(touchable(pill, p));
    }
    let (key, label) = ("phone-pane-new", "Split pane");
    let new = touchable(
        el().key(key)
            .size(s.touch_min, s.touch_min)
            .radius(p.radius.full)
            .center()
            .label(label)
            .on_press(|d: &mut Desk, tx: &mut rune::Tx| {
                d.phone_action(crate::keys::Shortcut::SplitRight, tx);
            })
            .child(glyph(
                &icons::SPLIT_RIGHT,
                p.icon.size.md,
                p.roles.accent.accent_text.paint(),
            )),
        p,
    );
    let strip = row()
        .key("phone-pane-strip")
        .w_full()
        .px(s.s3)
        .gap(s.s1)
        .items_center()
        .child(row_name("Panes", p))
        .child(pills)
        .child(hosted(
            desk,
            new,
            crate::mobile::Control::painted(key, label, !desk.offline()),
        ))
        // With one tab this is the only strip; else the tabs' holds it.
        .children(
            (desk.connection.tabs.list.len() < 2)
                .then(|| keyboard_button(desk, p))
                .flatten(),
        );
    if desk.offline() || desk.modal().is_some() {
        strip.inert()
    } else {
        strip
    }
}

/// One tab: a 44-point pill, selected the one way, named and marked as
/// the desktop's strip names and marks it: its loudest state's mark, and
/// that state's word spoken after its name.
fn tab_pill(
    desk: &Desk,
    index: usize,
    tab: &crate::desk::Tab,
    all: &std::collections::HashMap<
        &phux_protocol::ids::ResourceId,
        &crate::addressable::Addressable,
    >,
    p: &Look,
) -> El {
    let s = &p.space;
    let loud = Item::of_tab(tab, all).and_then(|item| item.loudest(&desk.activities));
    let face = loud.map(|mark| face(mark, p));
    let label = crate::ui::tabs::navigation_label(desk, tab, all);
    let (ink, title) = if tab.active {
        (p.roles.text.text, p.phone.label.semibold())
    } else {
        (p.roles.text.dim, p.phone.label.medium())
    };
    // The chip is the size iOS draws a segment; the touch target around it
    // stays 44 points, so the strip reads light without shrinking a tap.
    let chip = row()
        .h(s.s8)
        .min_w(0.0)
        // Two of the grid's largest steps: a long name truncates.
        .max_w(PHONE.tab_max_w)
        .px(s.s3)
        .gap(s.icon_gap)
        .radius(p.radius.full)
        .items_center()
        .motion(p.motion.select.enter)
        .children(face.as_ref().map(|f| {
            rune::icon(f.icon, p.icon.size.sm)
                .color(f.ink)
                .a11y_hidden()
        }))
        .child(
            text(label.clone())
                .min_w(0.0)
                .shrink()
                .font(title)
                .color(ink.paint())
                .truncate(),
        );
    let chip = match (tab.active, p.increased_contrast || p.forced) {
        (true, true) => crate::ui::lifted(surface(chip, p), p),
        (true, false) => surface(chip, p),
        (false, _) => chip,
    };
    let pill =
        el().key(crate::ui::element_keys::phone_tab(index))
            .h(s.touch_min)
            .min_w(s.touch_min)
            .radius(p.radius.full)
            .center()
            .role("tab")
            .focus_selected(tab.active)
            .label(label)
            .description(face.and_then(|f| f.word).unwrap_or_default())
            .on_press(move |d: &mut Desk| d.select_tab(index))
            .child(chip)
            .children(tab.active.then(|| {
                reveal_selection("phone-tabs", crate::ui::element_keys::phone_tab(index))
            }));
    // Rename, a move and Close in VoiceOver's rotor, as the desktop strip
    // offers them.
    let count = desk.connection.tabs.list.len();
    let pill = crate::ui::tabs::actions(pill, index, count, tab);
    touchable(pill, p)
}

#[cfg(test)]
mod tests;
