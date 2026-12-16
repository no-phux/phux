//! Selected form fixtures shared by baseline and candidate, never gap goldens.
use super::*;

mod discovery;
mod grouping;
mod held_actions;
mod render;

const NOTE: &str = "Keep pairing intact; verify input and pane layout.";
const NOTE_KEY: Widget<'static> = Widget::Field("note");
const SUBMIT_KEY: Widget<'static> = Widget::Action("submit");
const CANCEL_KEY: Widget<'static> = Widget::Action("cancel");

#[derive(Clone, Copy)]
struct View {
    name: &'static str,
    size: (u32, u32),
    editing: Option<(u32, u32)>,
    scale: u32,
    phone: bool,
}

// Full logical phone surfaces at 1×, then UIKit-safe-area-shaped surfaces at
// true 2×. Only the latter shrink after field focus, as UIKit's keyboard does.
// No drawn keyboard is used or claimed to prove UIKit behavior.
const PHONES: [View; 4] = [
    View {
        name: "phone",
        size: (393, 852),
        editing: None,
        scale: 1,
        phone: true,
    },
    View {
        name: "small",
        size: (320, 568),
        editing: None,
        scale: 1,
        phone: true,
    },
    View {
        name: "native",
        size: (393, 759),
        editing: Some((393, 480)),
        scale: 2,
        phone: true,
    },
    View {
        name: "native-small",
        size: (320, 478),
        editing: Some((320, 340)),
        scale: 2,
        phone: true,
    },
];

const DESKTOPS: [View; 2] = [
    View {
        name: "desktop",
        size: (1100, 720),
        editing: None,
        scale: 1,
        phone: false,
    },
    View {
        name: "desktop-min",
        size: (640, 360),
        editing: None,
        scale: 1,
        phone: false,
    },
];

fn ordinary() -> NativeQuestion {
    NativeQuestion {
        title: "Review deployment checks".into(),
        message: "Choose a run mode and leave a review note before the agent continues.".into(),
        fields: json!({
            "properties": {
                "mode": {"title": "Run mode", "enum": ["safe", "fast"]},
                "note": {
                    "title": "Review note",
                    "description": "Tell the agent what to verify before it continues.",
                    "type": "string"
                },
                "tags": {
                    "title": "Checks to include",
                    "description": "Select any relevant follow-up checks.",
                    "type": "array", "items": {"enum": ["input", "layout"]}
                }
            },
            "required": ["mode", "note"]
        }),
        ..question("form")
    }
}

fn scene(view: View, stress: bool, large: bool, light: bool) -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture((view.size.0 as f32, view.size.1 as f32), "form");
    rt.set_viewport((view.size.0 as f32, view.size.1 as f32), view.scale as f32);
    rt.set_srgb_blend(true);
    rt.update(|d, tx| {
        d.phone = view.phone.then(crate::desk::phone::Phone::default);
        d.native = view.phone.then(crate::mobile::Platform::test);
        d.settings.theme = crate::theme::find(if light { "phux-light" } else { "phux" });
        d.set_accessibility(
            false,
            if large {
                "UICTContentSizeCategoryAccessibilityXXXL"
            } else {
                "UICTContentSizeCategoryL"
            },
        );
        let asked = if stress { question("form") } else { ordinary() };
        let terminal = d.connection.shown.as_ref().unwrap().resource.clone();
        d.inbox
            .questions
            .views
            .get_mut(&terminal)
            .unwrap()
            .1
            .questions = vec![asked];
        d.inbox.questions.reconcile();
        tx.instant();
    });
    settle_animations(&mut rt);
    assert_eq!(rt.state.inbox_items().len(), 1);
    assert!(draft(&rt.state).choices.is_empty());
    (client, rt)
}

/// Require complete visible bounds, not merely a 44-point fragment.
fn whole(rt: &Runtime<Desk>, key: &str, phone: bool) {
    let e = crate::ui::element(rt, key);
    for (full, visible) in e.rect.into_iter().zip(e.visible) {
        assert!(
            (full - visible).abs() < 0.5,
            "{key}: {:?} visible {:?}",
            e.rect,
            e.visible
        );
    }
    let [x, y, w, h] = e.rect;
    assert!(
        x >= -0.5 && x + w <= rt.viewport().0 + 0.5,
        "{key}: horizontal bounds"
    );
    assert!(
        y >= -0.5 && y + h <= rt.viewport().1 + 0.5,
        "{key}: vertical bounds"
    );
    if phone {
        assert!(w >= 44.0 && h >= 44.0, "{key}: full touch target");
    }
}

fn show(rt: &mut Runtime<Desk>, part: Widget<'_>, phone: bool) {
    let key = key(rt, part);
    rt.update(|_, tx| {
        tx.scroll_into_view(&key);
        tx.instant();
    });
    settle_animations(rt);
    whole(rt, &key, phone);
}

fn activate(rt: &mut Runtime<Desk>, part: Widget<'_>) {
    show(rt, part, true);
    touch_part(rt, part, TouchPhase::Ended);
}

fn select(rt: &mut Runtime<Desk>, stress: bool) {
    activate(rt, Widget::Choice("mode", "\"safe\""));
    let tag = if stress { "a" } else { "input" };
    activate(rt, Widget::Choice("tags", &format!("\"{tag}\"")));
    let draft = draft(&rt.state);
    assert_eq!(draft.choices["mode"], ["\"safe\""]);
    assert_eq!(draft.choices["tags"], [format!("\"{tag}\"")]);
}

fn edit(rt: &mut Runtime<Desk>, view: View) {
    let keyboard = rt.state.phone.as_ref().map(|phone| phone.keyboard);
    show(rt, NOTE_KEY, view.phone);
    assert!(rt.accessibility_action(&key(rt, NOTE_KEY), rune::accesskit::Action::Focus, None));
    settle_animations(rt);
    if let Some(size) = view.editing {
        rt.set_viewport((size.0 as f32, size.1 as f32), view.scale as f32);
    }
    rt.ime(rune::Ime::Commit(NOTE.into()));
    settle_animations(rt);
    show(rt, NOTE_KEY, view.phone);
    assert!(crate::ui::element(rt, &key(rt, NOTE_KEY)).focused);
    assert_eq!(draft(&rt.state).text("note"), NOTE);
    if view.phone {
        let snapshot = crate::desk::native_input::Bridge::default().snapshot(rt);
        assert_eq!(snapshot.kind, "field");
        assert!(snapshot.wanted, "ACP field owns the native keyboard");
        assert_eq!(snapshot.text, NOTE);
        assert_eq!(
            rt.state.phone.as_ref().map(|phone| phone.keyboard),
            keyboard,
            "terminal preference unchanged"
        );
    }
}

/// Bring the note heading to the reading edge independently of editor focus.
/// LONG/AX5 may exceed the entire reduced viewport: record that limit, never
/// assert that showing the editor also showed the complete heading.
#[expect(
    clippy::float_cmp,
    reason = "fully visible means the clip rect is the element rect"
)]
#[expect(
    clippy::print_stderr,
    reason = "the printed geometry is this acceptance test's evidence"
)]
fn heading(rt: &mut Runtime<Desk>) {
    rt.update(|_, tx| tx.scroll_to_instant("inbox-scroll", 0.0, 0.0));
    settle_animations(rt);
    let fast = crate::ui::element(rt, &key(rt, Widget::Choice("mode", "\"fast\""))).rect;
    let field = crate::ui::element(rt, &key(rt, NOTE_KEY)).rect;
    let title = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.contains("/inbox/")
                && e.text.as_deref() == Some(LONG)
                && e.rect[1] >= fast[1] + fast[3]
                && e.rect[1] < field[1]
        })
        .expect("the note heading, not the identical message or description");
    let scroll = crate::ui::element(rt, "inbox-scroll").rect;
    rt.update(|_, tx| tx.scroll_to_instant("inbox-scroll", 0.0, title.rect[1] - scroll[1]));
    settle_animations(rt);
    let shown = rt
        .elements()
        .into_iter()
        .find(|e| e.path == title.path)
        .unwrap();
    eprintln!(
        "ACP form heading: viewport={:?} rect={:?} visible={:?}; full={}",
        rt.viewport(),
        shown.rect,
        shown.visible,
        shown.rect == shown.visible
    );
    assert!(
        shown.visible[2] >= shown.rect[2] - 0.5,
        "the heading keeps its complete reading width"
    );
    let available = crate::ui::element(rt, "inbox-scroll").visible[3];
    if shown.rect[3] <= available {
        assert!(
            shown.visible[3] >= shown.rect[3] - 0.5,
            "a heading that fits must be fully revealed"
        );
    }
    // This diagnostic intentionally reports natural overflow; no content,
    // scale, or production assertion is shortened to obtain a green image.
}

fn cancelled_draft_actions(view: View, keyboard: bool) {
    let (client, mut rt) = scene(view, false, true, false);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = keyboard);
    settle_animations(&mut rt);
    let original = owner(&rt.state).clone();
    activate(&mut rt, Widget::Choice("mode", "\"fast\""));
    select(&mut rt, false);
    activate(&mut rt, Widget::Choice("tags", "\"layout\""));
    activate(&mut rt, Widget::Choice("tags", "\"layout\""));
    assert_eq!(draft(&rt.state).choices["mode"], ["\"safe\""]);
    assert_eq!(draft(&rt.state).choices["tags"], ["\"input\""]);
    edit(&mut rt, view);
    let before = held_actions::draft_state(&rt);
    let actions = [SUBMIT_KEY, CANCEL_KEY].map(|part| key(&rt, part));
    let labels: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "button")
        .filter(|e| e.key.as_ref().is_some_and(|k| actions.contains(k)))
        .map(|e| e.label.expect("labelled ACP action"))
        .collect();
    assert_eq!(labels, ["Submit response", "Cancel request"]);
    for key in [SUBMIT_KEY, CANCEL_KEY] {
        show(&mut rt, key, true);
        touch_part(&mut rt, key, TouchPhase::Cancelled);
        assert_eq!(owner(&rt.state), &original);
        assert_eq!(draft(&rt.state).text("note"), NOTE);
        assert_eq!(held_actions::draft_state(&rt), before, "{key:?}");
        assert!(rt.state.inbox.open);
        assert!(rt.state.inbox.questions.pending.is_empty());
        assert!(rt.state.inbox.questions.error.is_empty());
        assert_eq!(rt.state.phone.as_ref().unwrap().keyboard, keyboard);
        assert_no_input(&client);
    }
}

#[test]
fn acp_form_fixture_choices_draft_and_final_controls_keep_ownership() {
    for view in [PHONES[0], PHONES[3]] {
        for keyboard in [false, true] {
            cancelled_draft_actions(view, keyboard);
        }
    }
}

pub(in crate::ui) fn draft_actions() {
    cancelled_draft_actions(PHONES[3], true);
    held_actions::desktop_available_acp_submit_and_cancel_send_one_native_answer();
}
