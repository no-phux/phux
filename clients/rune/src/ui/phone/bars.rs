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

pub(super) fn top_bar(desk: &Desk, p: &Look) -> El {
    let s = &p.space;
    let session = desk
        .selected_session_name()
        .unwrap_or_else(|| "phux".to_owned());
    // With no terminal on screen the window title is only the app's name:
    // the title names the computer instead.
    let title = if desk.connection.shown.is_some() {
        pane_title(desk)
    } else {
        desk.machines.label().to_owned()
    };
    let detail = place_detail(desk, &session);
    let detail = match native_machine(desk) {
        Some(machine) => format!("{detail} · {machine}"),
        None => detail,
    };
    let place = place(desk, title, detail, p);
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
        .w_full()
        .px(s.s3)
        .pb(s.s1)
        .gap(s.s1)
        .items_center()
        .window_drag()
        .child(back(desk, p))
        .child(place)
        .children(companion::button(desk, p))
        .child(trailing)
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
        .filter(|r| Some(&r.id) != shown && desk.activities.mark(&r.id).needs_you())
        .count()
}

/// Where you are, as an iOS navigation title: the pane over its session,
/// state and computer, plain on the terminal's ground rather than boxed.
/// One touch target tall; a tap opens the session switcher (Connections
/// with no pane on screen).
fn place(desk: &Desk, title: String, detail: String, p: &Look) -> El {
    let s = &p.space;
    let name = if desk.connection.shown.is_some() {
        "Switch session"
    } else {
        "Connections"
    };
    let tone = focused_tone(desk, p);
    // A pane with no title of its own leads with the line below it.
    let (title, detail) = if title.trim().is_empty() {
        (detail, None)
    } else {
        (title, Some(detail))
    };
    // A focus or a state moving on fades each line through, the one
    // leaving gone before the next shows, as a navigation title's.
    let lines = col()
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
                        .transition(crate::ui::motion::swap(p.motion.select, p))
                        .min_w(0.0)
                        .shrink()
                        .font(p.phone.lead.semibold())
                        .color(p.roles.text.text.paint())
                        .truncate(),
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
                        .transition(crate::ui::motion::swap(p.motion.select, p))
                        .min_w(0.0)
                        .shrink()
                        .font(p.phone.caption)
                        .color(tone)
                        .truncate(),
                )
                .child(chevron(p))
        }));
    let place = row()
        .key("phone-place")
        .grow(1.0)
        .min_w(0.0)
        .min_h(p.round())
        .px(s.s2)
        .radius(p.radius.md)
        .continuous_corners()
        .items_center()
        .label(name)
        .on_press(|d: &mut Desk| {
            if d.connection.shown.is_some() {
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

pub(super) fn pane_title(desk: &Desk) -> String {
    let full = desk.window_title();
    desk.selected_session_name()
        .and_then(|session| full.strip_suffix(&format!(" — {session}")))
        .unwrap_or(full)
        .to_owned()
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
        .on_press_tx(|d: &mut Desk, tx| d.phone_connections(tx))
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

fn place_detail(desk: &Desk, session: &str) -> String {
    let state = desk
        .connection
        .shown
        .as_ref()
        .map(|shown| desk.activities.mark(&shown.resource).word());
    // Offline, its last state is stale: say what the app is doing instead.
    let state = if desk.offline() {
        Some("reconnecting")
    } else {
        state
    };
    let mut detail = state
        .filter(|word| !word.is_empty())
        .map_or_else(|| session.to_owned(), |word| format!("{session} · {word}"));
    if desk.settings.session_indicators
        && let Some(position) = session_position(desk, session)
    {
        detail = format!("{detail} · {position}");
    }
    // With the strip tucked away the title says which tab this is; a
    // sideways swipe still pages between them.
    if let Some((at, of)) = tucked_tab(desk) {
        detail = format!("{detail} · tab {at} of {of}");
    }
    // A split tab shows one pane at a time: the title says which.
    if let Some((at, of)) = desk.phone_pane_place() {
        detail = format!("{detail} · pane {at} of {of}");
    }
    detail
}

fn session_position(desk: &Desk, session: &str) -> Option<String> {
    let sessions = desk.ordered_sessions();
    let at = sessions.iter().position(|s| s.name == session)?;
    Some(format!("{} / {}", at + 1, sessions.len()))
}

/// The tab strip steps aside while a keyboard is up: typing wants the
/// rows, and a sideways swipe on the terminal pages tabs, naming where it
/// lands. The active tab's place, counted from one, when it has.
fn tucked_tab(desk: &Desk) -> Option<(usize, usize)> {
    let tabs = &desk.connection.tabs.list;
    if tabs.len() < 2 || !desk.phone_typing() {
        return None;
    }
    let at = tabs.iter().position(|tab| tab.active)?;
    Some((at + 1, tabs.len()))
}

/// A compact tab switcher and add action under the thumb. While typing,
/// those rows go to the terminal.
pub(super) fn tab_pills(desk: &Desk, p: &Look) -> Option<El> {
    let several = desk.connection.tabs.list.len() > 1;
    if desk.phone_typing() || (!several && desk.connection.shown.is_none()) {
        return None;
    }
    let s = &p.space;
    // No track: the active tab's chip is the strip's one surface.
    let mut pills = row()
        .key("phone-tabs")
        .shrink()
        .min_w(0.0)
        .items_center()
        .scroll_x()
        // A tab past the edge fades out instead of being cut square,
        // and one scrolled to stops clear of the fade.
        .scroll_edge_fade(s.s5)
        .scroll_margin(s.s5);
    let resources = desk.addressable();
    let all = resources.iter().map(|r| (&r.id, r)).collect();
    for (index, tab) in desk.connection.tabs.list.iter().enumerate() {
        pills = pills.child(tab_pill(desk, index, tab, &all, p));
    }
    // New tab sits with the labels; the active tab owns the strip's fill.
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
            .on_press_tx(move |d: &mut Desk, tx| {
                if several {
                    d.new_tab();
                } else {
                    d.phone_action(crate::keys::Shortcut::NewTerminal, tx);
                }
            })
            .child(glyph(
                &icons::PLUS,
                p.icon.size.md,
                p.roles.text.dim.paint(),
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
        .children(several.then_some(pills))
        .child(new);
    // A modal owns the current group until it closes; with the link down
    // nothing here can reach the server.
    Some(if desk.offline() {
        strip.inert().opacity(crate::ui::tokens::OFFLINE_OPACITY)
    } else if desk.modal().is_some() {
        strip.inert()
    } else {
        strip
    })
}

/// A split tab's panes, one chip each, and + for another beside the one
/// shown: the phone shows one pane at a time and this is how to change it.
pub(super) fn pane_pills(desk: &Desk, p: &Look) -> Option<El> {
    let panes = desk.phone_split_panes();
    if panes.is_empty() || desk.phone_typing() {
        return None;
    }
    let s = &p.space;
    let shown = desk.shown_resource();
    let count = panes.len();
    let mut strip = row()
        .key("phone-panes")
        .w_full()
        .px(s.s3)
        .gap(s.s1)
        .center();
    for (index, id) in panes.into_iter().enumerate() {
        let active = Some(&id) == shown;
        let name = desk.addressable_of(&id).map_or_default(|r| r.label);
        let label = format!("Pane {} of {count}, {name}", index + 1);
        let (ink, font) = if active {
            (p.roles.text.text, p.phone.caption.semibold())
        } else {
            (p.roles.text.dim, p.phone.caption.medium())
        };
        let chip = row()
            .h(s.s6)
            .min_w(s.s6)
            .px(s.s3)
            .radius(p.radius.full)
            .center()
            .child(text((index + 1).to_string()).font(font).color(ink.paint()));
        let chip = if active { surface(chip, p) } else { chip };
        let pill = el()
            .key(crate::ui::element_keys::phone_pane_chip(index))
            .h(s.touch_min)
            .min_w(s.touch_min)
            .radius(p.radius.full)
            .center()
            .role("tab")
            .label(label)
            .on_press(move |d: &mut Desk| d.phone_pick(&id))
            .child(chip);
        strip = strip.child(touchable(pill, p));
    }
    let (key, label) = ("phone-pane-new", "Split pane");
    let new = touchable(
        el().key(key)
            .size(s.touch_min, s.touch_min)
            .radius(p.radius.full)
            .center()
            .label(label)
            .on_press_tx(|d: &mut Desk, tx| d.phone_action(crate::keys::Shortcut::SplitRight, tx))
            .child(glyph(
                &icons::PLUS,
                p.icon.size.md,
                p.roles.text.dim.paint(),
            )),
        p,
    );
    let strip = strip.child(hosted(
        desk,
        new,
        crate::mobile::Control::painted(key, label, !desk.offline()),
    ));
    Some(if desk.offline() {
        strip.inert().opacity(crate::ui::tokens::OFFLINE_OPACITY)
    } else if desk.modal().is_some() {
        strip.inert()
    } else {
        strip
    })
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
        (p.roles.text.text, p.phone.caption.semibold())
    } else {
        (p.roles.text.dim, p.phone.caption.medium())
    };
    // The chip is the size iOS draws a segment; the touch target around it
    // stays 44 points, so the strip reads light without shrinking a tap.
    let chip = row()
        .h(s.s6)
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
                .font(title)
                .color(ink.paint())
                .truncate(),
        );
    let chip = match (tab.active, p.increased_contrast || p.forced) {
        (true, true) => crate::ui::lifted(surface(chip, p), p),
        (true, false) => surface(chip, p),
        (false, _) => chip,
    };
    let pill = el()
        .key(crate::ui::element_keys::phone_tab(index))
        .h(s.touch_min)
        .min_w(s.touch_min)
        .radius(p.radius.full)
        .center()
        .role("tab")
        .label(label)
        .description(face.and_then(|f| f.word).unwrap_or_default())
        .on_press(move |d: &mut Desk| d.select_tab(index))
        .child(chip);
    // Rename, a move and Close in VoiceOver's rotor, as the desktop strip
    // offers them.
    let count = desk.connection.tabs.list.len();
    let pill = crate::ui::tabs::actions(pill, index, count, tab.locked);
    touchable(pill, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_protocol::ids::{ResourceId, SessionId, WindowId};
    use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};

    #[test]
    fn ergonomics_session_position_uses_visible_session_order() {
        let mut desk = crate::test_support::window();
        let snapshot =
            SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
                .with_sessions(vec![
                    SessionInfo::new(SessionId::new(1), "work"),
                    SessionInfo::new(SessionId::new(2), "quick"),
                ]);
        desk.connection.topology = Some(phux_client_runtime::control::Topology::from_snapshot(
            &snapshot,
        ));
        assert_eq!(session_position(&desk, "work"), Some("1 / 1".to_owned()));
        assert_eq!(session_position(&desk, "quick"), None);
    }
}
