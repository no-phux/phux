//! The one notification stack: a question and an update are members of
//! the toasts' stack, bottom left on a desktop and at the stage's top on a
//! phone, never in a corner of their own.

use phux_client_runtime::control::Event;
use phux_protocol::ids::ResourceId;
use rune::Runtime;

use super::window;
use crate::desk::{Desk, NoticeKind};
use crate::test_support::drive::settle;
use crate::test_support::server;
use crate::ui::tokens::layout::OVERLAY;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

/// Half a point: layout's rounding, never a misplaced card.
const EPS: f32 = 0.5;

/// The terminal on screen.
fn shown(rt: &Runtime<Desk>) -> std::result::Result<ResourceId, Box<dyn std::error::Error>> {
    let shown = rt
        .state
        .connection
        .shown
        .as_ref()
        .ok_or("a terminal is shown")?;
    Ok(shown.resource.clone())
}

/// The terminal's agent asks, with answers to pick.
pub(super) fn ask(d: &mut Desk, terminal: &ResourceId) {
    d.activities.apply(
        &server::agent_named(terminal.clone(), "claude-2", "blocked"),
        &[],
    );
    d.activities.apply(
        &Event::AgentAsked {
            terminal_id: terminal.clone(),
            question_id: "release-review".into(),
            text: "The arm64 build is ready. Run the native input checks before publishing?".into(),
            suggestions: vec!["Run the checks".into(), "Wait".into()],
            waiting_seconds: None,
            resource: None,
        },
        &[],
    );
}

/// An update staged to install on restart: its card is due.
pub(super) fn update(d: &mut Desk) {
    d.updater.install = Ok("/not-an-installed-app".into());
    d.updater.staged = Some("999.0.0".into());
    d.updater.reopen();
}

/// `[x, y, w, h]` of the live element keyed `key`.
fn rect(rt: &Runtime<Desk>, key: &str) -> [f32; 4] {
    crate::ui::element(rt, key).rect
}

const fn bottom([_, y, _, h]: [f32; 4]) -> f32 {
    y + h
}

#[test]
fn the_question_and_the_update_stack_over_the_toasts_bottom_left() -> Result {
    let mut rt = window(true, None, false);
    let id = shown(&rt)?;
    let asked = id.clone();
    rt.update(move |d, _| {
        d.set_notice_corner(phux_config_core::rune::NoticeCorner::BottomLeft);
        ask(d, &asked);
        update(d);
        d.say(NoticeKind::Info, "Copied 3 lines");
    });
    settle(&mut rt);
    let (w, h) = rt.viewport();
    let toast = rect(&rt, "toast");
    let ask = rect(&rt, &format!("ask-{id}"));
    let update = rect(&rt, "update-card");
    // The toast nearest the window's foot, the question above it, the
    // update above that: one column, apart by the stack's gap.
    assert!(
        h - bottom(toast) < 40.0,
        "the toast sits at the foot: {toast:?}"
    );
    assert!(bottom(ask) <= toast[1] + EPS, "{ask:?} over {toast:?}");
    assert!(bottom(update) <= ask[1] + EPS, "{update:?} over {ask:?}");
    for card in [ask, update] {
        assert!(
            (card[0] - toast[0]).abs() < EPS,
            "one leading edge: {card:?}"
        );
        assert!((card[2] - toast[2]).abs() < EPS, "one width: {card:?}");
        assert!(card[2] <= OVERLAY.toast_w + EPS);
    }
    // Bottom left of the stage, beside the sidebar: nothing is drawn in
    // the window's top right any more.
    let stage = rect(&rt, "stage");
    for card in [toast, ask, update] {
        assert!(
            card[0] - stage[0] < 20.0,
            "at the stage's leading edge: {card:?}"
        );
        assert!(
            card[0] + card[2] < w - 200.0,
            "clear of the right: {card:?}"
        );
        assert!(card[1] > h / 3.0, "low in the window: {card:?}");
    }
    assert!(rt.find("update-corner").is_none());
    // Members of the notifications region, so a reader finds them there.
    let region = crate::ui::element(&rt, "toast-region");
    for key in [format!("ask-{id}"), "update-card".into(), "toast".into()] {
        let member = crate::ui::element(&rt, &key);
        assert!(member.path.starts_with(&region.path), "{key} in the region");
    }
    Ok(())
}

#[test]
fn a_long_tip_takes_a_second_line_where_other_news_is_cut() {
    let height = |kind| {
        let mut rt = window(true, None, false);
        rt.update(move |d, _| d.say(kind, crate::desk::link::LEFTOVER));
        settle(&mut rt);
        rect(&rt, "toast")[3]
    };
    let (tip, news) = (height(NoticeKind::Tip), height(NoticeKind::Info));
    assert!(tip > news + EPS, "{tip} against {news}");
}

#[test]
fn a_toast_arriving_under_a_question_lifts_it_rather_than_covering_it() -> Result {
    let mut rt = window(true, None, false);
    let id = shown(&rt)?;
    let key = format!("ask-{id}");
    rt.update(move |d, _| ask(d, &id));
    settle(&mut rt);
    let alone = rect(&rt, &key);
    let (_, h) = rt.viewport();
    assert!(h - bottom(alone) < 40.0, "alone, it is the foot: {alone:?}");
    rt.update(|d, _| d.say(NoticeKind::Info, "Saved the layout as phux"));
    settle(&mut rt);
    let lifted = rect(&rt, &key);
    let toast = rect(&rt, "toast");
    assert!(
        bottom(lifted) <= toast[1] + EPS,
        "{lifted:?} over {toast:?}"
    );
    assert!(
        lifted[1] <= alone[1] - toast[3] + EPS,
        "it rose by the toast's height: {alone:?} → {lifted:?}"
    );
    // Find covers the pane: its question leaves the stack, the toast stays.
    rt.update(|d, _| d.open_find());
    settle(&mut rt);
    assert!(rt.find(&key).is_none());
    assert!(rt.find("toast").is_some());
    Ok(())
}

#[test]
fn a_phone_stands_its_notice_and_question_above_the_terminal() -> Result {
    let mut rt = window(true, None, false);
    rt.set_viewport((320.0, 568.0), 2.0);
    let id = shown(&rt)?;
    let asked = id.clone();
    rt.update(move |d, _| {
        d.phone = Some(crate::desk::phone::Phone::default());
        ask(d, &asked);
        d.say(NoticeKind::Error, "Couldn't reach the host.");
    });
    settle(&mut rt);
    let (w, h) = rt.viewport();
    let toast = rect(&rt, "toast");
    let ask = rect(&rt, &format!("ask-{id}"));
    assert!(bottom(toast) <= ask[1] + EPS, "{toast:?} over {ask:?}");
    assert!(toast[1] < h / 3.0, "the notice is at the top: {toast:?}");
    assert!((ask[0] - toast[0]).abs() < EPS && (ask[2] - toast[2]).abs() < EPS);
    assert!(ask[0] >= 0.0 && ask[0] + ask[2] <= w);
    // Both stand above the terminal, which moves down (phux-cf5ww.13,
    // option A): neither covers the prompt the agent asks with.
    let host = format!("{}{id}", crate::ui::questions::PANE_HOST);
    let terminal = rect(&rt, &host);
    assert!(
        bottom(ask) <= terminal[1] + EPS,
        "{ask:?} over {terminal:?}"
    );
    assert!(
        rt.find("toast-region").is_none(),
        "no notice floats over the stage meanwhile"
    );
    Ok(())
}

/// Moving the stack keeps the toast nearest the edge and the same question inside.
#[test]
fn the_stack_keeps_to_the_corner_settings_names() -> Result {
    use phux_config_core::rune::NoticeCorner::{self, BottomLeft, BottomRight, TopLeft, TopRight};

    let mut rt = window(true, None, false);
    let id = shown(&rt)?;
    let key = format!("ask-{id}");
    rt.update(move |d, _| {
        ask(d, &id);
        d.say(NoticeKind::Info, "Copied 3 lines");
    });
    settle(&mut rt);
    let stage = rect(&rt, "stage");
    let middle = stage[1] + stage[3] / 2.0;
    let default = rect(&rt, "toast");
    assert!(
        bottom(default) > middle && default[0] + default[2] > stage[0] + stage[2] / 2.0,
        "bottom right by default: {default:?}"
    );
    rt.update(|d, _| d.set_notice_corner(BottomLeft));
    settle(&mut rt);
    let foot = rect(&rt, "toast");
    let corners = [BottomLeft, BottomRight, TopLeft, TopRight];
    assert_eq!(NoticeCorner::ALL, corners);
    for corner in NoticeCorner::ALL {
        rt.update(move |d, _| d.set_notice_corner(corner));
        settle(&mut rt);
        let [x, y, w, h] = rect(&rt, "toast");
        let [qx, qy, qw, qh] = rect(&rt, &key);
        if matches!(corner, TopLeft | TopRight) {
            assert!(y + h < middle && y + h <= qy + EPS, "{corner:?}");
        } else {
            assert!(y > middle && qy + qh <= y + EPS, "{corner:?}");
        }
        if matches!(corner, BottomRight | TopRight) {
            assert!(x > foot[0] + EPS && x + w > stage[0] + stage[2] / 2.0);
            assert!((x + w - (qx + qw)).abs() < EPS, "{corner:?}");
        } else {
            assert!((x - foot[0]).abs() < EPS, "{corner:?}");
            assert!((x - qx).abs() < EPS, "{corner:?}");
        }
    }
    Ok(())
}

/// Every expanded member is one card: the title row ends in its close, and what
/// it offers sits in a row of its own at the foot, under the words.
#[test]
fn every_card_ends_its_header_in_a_close_and_keeps_its_actions_at_the_foot() -> Result {
    let mut rt = window(true, None, false);
    let id = shown(&rt)?;
    let asked = id.clone();
    rt.update(move |d, _| {
        ask(d, &asked);
        update(d);
        d.offer("A new phux is ready to install.", "Show me", |_| {});
    });
    settle(&mut rt);
    rt.update(|d, _| d.pin_toasts());
    settle(&mut rt);
    let dismiss = format!("ask-dismiss-{id}");
    for (card, close, act) in [
        ("toast", "toast-close", Some("toast-offer")),
        ("update-card", "update-dismiss", Some("update-act")),
        (&format!("ask-{id}"), dismiss.as_str(), None),
    ] {
        let [x, y, w, _] = rect(&rt, card);
        let [cx, cy, cw, ch] = rect(&rt, close);
        assert_eq!(
            crate::ui::element(&rt, close).label.as_deref(),
            Some("Dismiss")
        );
        assert!(cy - y < 16.0, "{close} in the header: {cy} vs {y}");
        assert!(x + w - (cx + cw) < 16.0, "{close} is rightmost");
        if let Some(act) = act {
            let [_, ay, _, _] = rect(&rt, act);
            assert!(ay >= cy + ch - EPS, "{act} at the foot, under {close}");
        }
    }
    Ok(())
}

/// The compact glass strip and its click-open detail card in each look.
#[test]
fn compact_toast_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (tag, dark, theme, more) in super::LOOKS {
        for open in [false, true] {
            let mut rt = window(dark, theme.and_then(crate::theme::find), false);
            rt.set_system_increased_contrast(more);
            rt.update(move |d, _| {
                d.fail(
                    "Couldn't reach the host: connection refused. Check the address and try again.",
                    "Retry",
                    |_| {},
                );
                if open {
                    d.pin_toasts();
                }
            });
            let state = if open { "details" } else { "compact" };
            super::paint(gpu, &mut rt, &format!("toast-{state}-{tag}"));
        }
    }
}

/// Desktop toasts are one useful line until explicitly opened, not a
/// headline, detail and action card that grows merely under the pointer.
#[test]
fn a_desktop_toast_is_one_compact_line_until_clicked() {
    let mut rt = window(true, None, false);
    let words = "Couldn't reach the host: connection refused. Check the address and try again.";
    rt.update(|d, _| d.fail(words, "Retry", |_| {}));
    settle(&mut rt);
    let compact = rect(&rt, "toast");
    assert!(compact[3] <= 40.0, "one compact row: {compact:?}");
    assert!(rt.find("toast-offer").is_none(), "no action row yet");
    super::assert_alert(&rt, words);
    let path = crate::ui::element(&rt, "toast").path;
    let lines = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&path) && e.text.is_some())
        .count();
    assert_eq!(lines, 1, "only the actual message, no headline");
    rt.update(|d, tx| super::super::stack::toast_hover(d, true, tx));
    settle(&mut rt);
    assert!(rect(&rt, "toast")[3] <= 40.0, "hover stays compact");
    assert!(rt.find("toast-offer").is_none());
    let (x, y) = rt.find("toast").expect("a toast");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(rt.state.toasts().pinned());
    super::assert_alert(&rt, words);
    assert!(rect(&rt, "toast")[3] > compact[3], "click opens details");
    assert!(rt.find("toast-offer").is_some());
    assert!(rt.accessibility_action("toast-close", rune::a11y::Action::Click, None));
    settle(&mut rt);
    assert!(
        rt.state.toasts().is_empty(),
        "dismiss never opens the toast"
    );
}

/// The details affordance works from the keyboard, and a pointer action
/// inside it runs only that action rather than toggling the parent card.
#[test]
fn desktop_toast_details_are_keyboard_reachable_and_actions_do_not_toggle_them() {
    let mut rt = window(true, None, false);
    rt.update(|d, _| {
        d.offer("Check the connection settings.", "Settings", |d| {
            d.settings_open = true;
        });
    });
    settle(&mut rt);
    assert!(rt.accessibility_action("toast", rune::a11y::Action::Focus, None));
    super::press(&mut rt, rune::Key::Enter);
    assert!(rt.state.toasts().pinned(), "Enter opens details");
    super::press(&mut rt, rune::Key::Escape);
    assert!(!rt.state.toasts().pinned(), "Escape collapses details");
    super::press(&mut rt, rune::Key::Text(" ".into()));
    assert!(rt.state.toasts().pinned(), "Space opens details");
    let (x, y) = rt.find("toast-offer").expect("the action");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(rt.state.settings_open, "the offered action ran");
    assert!(rt.state.toasts().is_empty());
    assert!(
        !rt.state.toasts().pinned(),
        "the child did not pin an empty stack"
    );
}

/// Hover exposes older entries without turning the stack into detail
/// cards. Clicking an older close removes just that entry, without pinning.
#[test]
fn hovering_multiple_toasts_keeps_them_compact_and_pointer_dismiss_is_isolated() {
    let mut rt = window(true, None, false);
    rt.update(|d, _| {
        d.offer("First message has more to read.", "Open", |_| {});
        d.say(NoticeKind::Info, "Second message");
    });
    settle(&mut rt);
    let older = rt.state.toasts().entries()[0].id;
    let (x, y) = rt.find("toast").expect("the front toast");
    rt.pointer_move(x, y);
    settle(&mut rt);
    let key = format!("toast-{older}");
    assert!(rect(&rt, &key)[3] <= 40.0);
    assert!(rect(&rt, "toast")[3] <= 40.0);
    assert!(rt.find(&format!("toast-offer-{older}")).is_none());
    let (x, y) = rt
        .find(&format!("toast-close-{older}"))
        .expect("older close");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.toasts().entries().len(), 1);
    assert_eq!(
        rt.state.toasts().front().unwrap().options.text,
        "Second message"
    );
    assert!(!rt.state.toasts().pinned());
}

/// The question card can be put away: its close clears the question as
/// the inbox does, until the agent asks something else.
#[test]
fn the_question_card_closes_until_the_agent_asks_again() -> Result {
    let mut rt = window(true, None, false);
    let id = shown(&rt)?;
    let asked = id.clone();
    rt.update(move |d, _| ask(d, &asked));
    settle(&mut rt);
    let card = format!("ask-{id}");
    let dismiss = format!("ask-dismiss-{id}");
    assert!(crate::ui::element(&rt, &dismiss).focusable);
    assert!(rt.accessibility_action(&dismiss, rune::a11y::Action::Click, None));
    settle(&mut rt);
    assert!(rt.find(&card).is_none(), "the dismissed question leaves");
    assert!(!crate::ui::inbox::asking(&rt.state));
    let again = id;
    rt.update(move |d, _| {
        d.activities.apply(
            &Event::AgentAsked {
                terminal_id: again,
                question_id: "release-publish".into(),
                text: "Publish the phone update now?".into(),
                suggestions: vec!["Publish".into()],
                waiting_seconds: None,
                resource: None,
            },
            &[],
        );
    });
    settle(&mut rt);
    assert!(rt.find(&card).is_some(), "a new question shows again");
    Ok(())
}

/// A phone's question card closes with a whole touch target.
#[test]
fn a_phone_question_card_closes_with_a_touch_target() -> Result {
    let mut rt = window(true, None, false);
    rt.set_viewport((320.0, 568.0), 2.0);
    let id = shown(&rt)?;
    let asked = id.clone();
    rt.update(move |d, _| {
        d.phone = Some(crate::desk::phone::Phone::default());
        ask(d, &asked);
    });
    settle(&mut rt);
    let [_, _, w, h] = rect(&rt, &format!("ask-dismiss-{id}"));
    assert!(w >= 44.0 - EPS && h >= 44.0 - EPS, "{w}x{h}");
    Ok(())
}
