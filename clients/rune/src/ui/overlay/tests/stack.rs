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
        },
        &[],
    );
}

/// An update staged to install on restart: its card is due.
pub(super) fn update(d: &mut Desk) {
    d.updater.install = Ok("/not-an-installed-app".into());
    d.updater.staged = Some("999.0.0".into());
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
fn a_phone_stacks_its_notice_over_the_question_at_the_stage_top() -> Result {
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
    assert!(
        toast[1] < h / 3.0,
        "the stack hangs from the top: {toast:?}"
    );
    assert!((ask[0] - toast[0]).abs() < EPS && (ask[2] - toast[2]).abs() < EPS);
    assert!(ask[0] >= 0.0 && ask[0] + ask[2] <= w);
    let region = crate::ui::element(&rt, "toast-region");
    let card = crate::ui::element(&rt, &format!("ask-{id}"));
    assert!(
        card.path.starts_with(&region.path),
        "one stack on a phone too"
    );
    Ok(())
}

/// The person's corner moves the whole stack: top right, the toast is
/// nearest the top edge with the question under it, both held to the
/// trailing side.
#[test]
fn the_stack_keeps_to_the_corner_settings_names() -> Result {
    let mut rt = window(true, None, false);
    let id = shown(&rt)?;
    rt.update(move |d, _| {
        ask(d, &id);
        d.say(NoticeKind::Info, "Copied 3 lines");
    });
    settle(&mut rt);
    let foot = rect(&rt, "toast");
    let stage = rect(&rt, "stage");
    rt.update(|d, _| d.set_notice_corner(phux_config_core::rune::NoticeCorner::TopRight));
    settle(&mut rt);
    let toast = rect(&rt, "toast");
    let question = (rt.elements().into_iter())
        .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("ask-")))
        .ok_or("the question is drawn")?
        .rect;
    let middle = stage[1] + stage[3] / 2.0;
    assert!(bottom(foot) > middle, "bottom left by default: {foot:?}");
    assert!(bottom(toast) < middle, "top after the pick: {toast:?}");
    assert!(toast[1] < question[1], "the toast nearest the edge");
    let right = |[x, _, w, _]: [f32; 4]| x + w;
    assert!(
        (right(toast) - right(question)).abs() < EPS,
        "one trailing edge: {toast:?} {question:?}"
    );
    assert!(
        right(toast) > stage[0] + stage[2] / 2.0 && toast[0] > foot[0] + EPS,
        "held to the trailing side: {toast:?}"
    );
    Ok(())
}
