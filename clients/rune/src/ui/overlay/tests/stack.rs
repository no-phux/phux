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

/// `[x, y, w, h]` of the live element keyed `key`.
fn rect(rt: &Runtime<Desk>, key: &str) -> [f32; 4] {
    crate::ui::element(rt, key).rect
}

const fn bottom([_, y, _, h]: [f32; 4]) -> f32 {
    y + h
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

/// Every expanded member is one card: the title row ends in its close, and what
/// it offers sits in a row of its own at the foot, under the words.
#[test]
fn every_card_ends_its_header_in_a_close_and_keeps_its_actions_at_the_foot() -> Result {
    let mut rt = window(true, None, false);
    let id = shown(&rt)?;
    let asked = id.clone();
    rt.update(move |d, _| {
        ask(d, &asked);
        d.offer("A new phux is ready to install.", "Show me", |_| {});
    });
    settle(&mut rt);
    rt.update(|d, _| d.pin_toasts());
    settle(&mut rt);
    let dismiss = format!("ask-dismiss-{id}");
    for (card, close, act) in [
        ("toast", "toast-close", Some("toast-offer")),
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
