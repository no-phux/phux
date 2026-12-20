//! The inbox drawer: its empty state, its answer chips and its rules, and
//! populated full-window cases, not an empty drawer over a shell prompt.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use phux_client_runtime::Client;
use phux_client_runtime::approvals::{Approval, Requester};
use phux_client_runtime::control::Event;
use rune::{Key, Runtime};

use crate::desk::Desk;
use crate::test_support::drive::{press, reveal, settle_layout};
use crate::test_support::{QUESTION_TIME, assert_no_typing};

mod delivery;
mod grid;
mod scene;
mod unanswerable;

use scene::Scene;

const QUESTION: &str = "release-review";
const WORDS: &str = "The arm64 build is ready. Should I run the native input checks before publishing the phone update?";
const ANSWERS: [&str; 3] = [
    "Run the native checks",
    "Let me review the changes before publishing",
    "Wait",
];
const APPROVAL_ID: &str = "0123456789abcdef0123456789abcdef";

fn fixture(size: (u32, u32), phone: bool, scale: f32) -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = crate::test_support::input_fixture_showing(
        "\x1b[2J\x1b[HRelease verification\r\n  tests: passed\r\n  native input: waiting for review\r\n",
    );
    rt.state.phone = phone.then(crate::desk::phone::Phone::default);
    rt.state.connection.topology = client.with_control(|c| c.topology().cloned());
    rt.set_viewport((size.0 as f32, size.1 as f32), scale);
    rt.set_system_reduced_motion(true);
    (client, rt)
}

fn question(desk: &mut Desk, suggestions: &[&str]) {
    let terminal_id = desk.connection.shown.as_ref().unwrap().resource.clone();
    desk.activities.apply(
        &crate::test_support::server::agent_named(
            terminal_id.clone(),
            "Claude — native release verification",
            "blocked",
        ),
        &[],
    );
    desk.activities.apply(
        &Event::AgentAsked {
            terminal_id,
            question_id: QUESTION.into(),
            text: WORDS.into(),
            suggestions: suggestions.iter().map(|word| (*word).to_owned()).collect(),
            waiting_seconds: None,
        },
        &[],
    );
}

fn approval() -> Approval {
    let now = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    Approval {
        id: APPROVAL_ID.into(),
        requester: Requester {
            client: 7,
            credential_id: None,
            client_name: Some("Release verification worker".into()),
        },
        method: "SIGNAL_TERMINAL".into(),
        signal: Some("TERM".into()),
        subjects: vec!["terminal:release-verification-arm64-worker".into()],
        credential: None,
        requested_at_ms: now,
        // Created anew for every frame case; remains "5m" during its export.
        expires_at_ms: now + 330_000,
    }
}

fn prepare(rt: &mut Runtime<Desk>, scene: Scene, light: bool) {
    rt.update(|d, tx| {
        d.settings.theme = crate::theme::find(if light {
            "catppuccin-latte"
        } else {
            "catppuccin-mocha"
        });
        scene.populate(d);
        tx.instant();
    });
    settle_layout(rt);
    scene.check(rt);
}

#[test]
fn desktop_approval_help_reveals_only_the_clipped_details() {
    let (_, mut rt) = fixture((1100, 720), false, 1.0);
    let subject = format!("terminal:{}production", "verification-".repeat(10));
    let requester = "release-worker-".repeat(10);
    rt.update(|d, _| {
        let mut request = approval();
        request.subjects = vec![subject.clone(), "short".into()];
        request.requester.client_name = Some(requester.clone());
        d.inbox.approvals.push(request);
        d.toggle_inbox();
    });
    settle_layout(&mut rt);
    let elements = rt.elements();
    for detail in [subject, format!("Asked by {requester}")] {
        assert!(
            elements.iter().any(|e| e.help.as_ref() == Some(&detail)),
            "{detail}"
        );
    }
    let short = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("short"))
        .unwrap();
    assert!(short.help.is_none());
}

#[test]
fn desktop_shortcuts_follow_the_picked_approval_or_question() {
    let (_, mut rt) = fixture((1100, 720), false, 1.0);
    let second = format!("{:032x}", 1);
    rt.update(|d, _| {
        question(d, &ANSWERS);
        d.inbox.approvals.push(approval());
        d.inbox.approvals.push(Approval {
            id: second.clone(),
            ..approval()
        });
        d.toggle_inbox();
    });
    let terminal = &rt.state.connection.shown.as_ref().unwrap().resource;
    let chip = format!("chip-{terminal}-Wait");
    for picked in 0..3 {
        rt.update(|d, tx| d.pick_item(picked, tx));
        settle_layout(&mut rt);
        let tree = rt.accessibility_json();
        for (index, id) in [APPROVAL_ID, second.as_str()].into_iter().enumerate() {
            for action in ["Approve", "Deny"] {
                let key = format!("decide-{action}-{id}");
                let node = crate::ui::keyed(&tree, &key).unwrap();
                assert_eq!(node["shortcut"].is_string(), picked == index, "{node}");
            }
        }
        let suggestion = crate::ui::keyed(&tree, &chip).unwrap();
        if picked == 2 {
            assert_eq!(suggestion["shortcut"], format!("{}3", super::MOD));
        } else {
            assert!(suggestion["shortcut"].is_null());
        }
    }
}

// Rendering and waiting for the real ApplyInput request can cross a second.
// Freeze only question time, leaving delivery and its deadlines untouched.
struct QuestionClock(Option<Instant>);

impl QuestionClock {
    fn freeze(now: Instant) -> Self {
        Self(QUESTION_TIME.replace(Some(now)))
    }
}

impl Drop for QuestionClock {
    fn drop(&mut self) {
        QUESTION_TIME.set(self.0);
    }
}

#[test]
fn pending_answer_keeps_the_gallery_question_age() {
    let (_, mut rt) = fixture((1100, 720), false, 1.0);
    let start = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
    let _clock = QuestionClock::freeze(start);
    prepare(&mut rt, Scene::Sending, false);
    assert!(
        rt.elements().iter().any(|e| e.role == "group" && e.busy),
        "the desktop question group stays busy until the receipt arrives"
    );
    let items = rt.state.inbox_items();
    assert_eq!(items[0].clock().as_deref(), Some("0s"));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("sending… · 0s"))
    );
    QUESTION_TIME.set(Some(start + Duration::from_secs(2)));
    assert_eq!(items[0].clock().as_deref(), Some("2s"));
}

fn render_case(
    gpu: &rune::render::Gpu,
    phone: bool,
    size: (u32, u32),
    scale: u32,
    light: bool,
    scene: Scene,
) {
    let _clock = QuestionClock::freeze(Instant::now());
    let (_, mut rt) = fixture(size, phone, scale as f32);
    if phone && size.1 <= 420 {
        rt.state.native = Some(crate::mobile::Platform::test());
    }
    prepare(&mut rt, scene, light);
    let mut renderer = rune::render::Renderer::new(&gpu.device, rune::render::OFFSCREEN_FORMAT);
    let pixels = (size.0 * scale, size.1 * scale);
    let rgba = crate::ui::offscreen(gpu, &mut renderer, &mut rt, pixels);
    assert_eq!(rgba.len(), (pixels.0 * pixels.1 * 4) as usize);
    let theme = if light { "light" } else { "dark" };
    let form = if phone { "phone" } else { "desktop" };
    let (scenario, (w, h)) = (scene.name(), size);
    let name = format!("{form}-{scenario}-{theme}-{w}x{h}-{scale}x");
    crate::test_support::snap::frame("inbox", &name, &rt, pixels, &rgba, scenario);
}

#[test]
fn phone_inbox_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (phone, size, scale) in [
        (false, (1100, 720), 1),
        (false, (640, 360), 1),
        (false, (520, 360), 1),
        (true, (393, 852), 1),
        (true, (320, 568), 1),
        (true, (393, 852), 2),
        (true, (320, 568), 2),
    ] {
        for light in [false, true] {
            for scene in [
                Scene::Question,
                Scene::Reply,
                Scene::Approval,
                Scene::Empty,
                Scene::Scrolled,
                Scene::Sending,
                Scene::Delivered,
                Scene::Refused,
                Scene::Unknown,
                Scene::NewDraft,
                Scene::OtherQuestion,
            ] {
                render_case(gpu, phone, size, scale, light, scene);
            }
        }
    }
    for size in [(393, 420), (320, 280)] {
        for light in [false, true] {
            render_case(gpu, true, size, 1, light, Scene::NativeReply);
            for scene in [
                Scene::Sending,
                Scene::Delivered,
                Scene::Refused,
                Scene::Unknown,
                Scene::NewDraft,
                Scene::OtherQuestion,
            ] {
                render_case(gpu, true, size, 1, light, scene);
            }
        }
    }
    for size in [(393, 852), (320, 568)] {
        for light in [false, true] {
            for scene in [Scene::Inline, Scene::InlineNoChoices] {
                render_case(gpu, true, size, 1, light, scene);
            }
        }
    }
}

#[test]
fn phone_inbox_controls_are_reachable_touch_targets_and_keep_safe_dismissal() {
    for size in [(393, 852), (320, 568)] {
        let (client, mut rt) = fixture(size, true, 1.0);
        prepare(&mut rt, Scene::Reply, false);
        let editor = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("inbox-reply"))
            .unwrap();
        assert!(
            editor.visible[3] >= 44.0,
            "editing reveals the whole phone input: {editor:?}"
        );
        assert!(
            editor.rect[0] + editor.rect[2] <= size.0 as f32,
            "long drafts fit horizontally"
        );
        let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
        for answer in ANSWERS {
            let key = format!("chip-{terminal}-{answer}");
            reveal(&mut rt, &key);
            press(&mut rt, &key, rune::TouchPhase::Cancelled);
            assert!(rt.state.inbox.answers.is_empty(), "cancel cannot answer");
        }
        reveal(&mut rt, "inbox-reply");
        reveal(&mut rt, "inbox-close");
        assert_no_typing(&client);
        press(&mut rt, "inbox-close", rune::TouchPhase::Cancelled);
        assert!(rt.state.inbox.open);
        assert!(!rt.state.inbox.reply.text.is_empty());
        press(&mut rt, "inbox-close", rune::TouchPhase::Ended);
        assert!(!rt.state.inbox.open);
        assert!(
            rt.state.inbox.reply.text.is_empty(),
            "same draft semantics as Escape"
        );
        assert!(!rt.state.inbox.reply.focused);
        assert_no_typing(&client);
    }
}

#[test]
fn phone_approval_cancel_and_plain_return_never_decide() {
    for size in [(393, 852), (320, 568)] {
        let (client, mut rt) = fixture(size, true, 1.0);
        prepare(&mut rt, Scene::Approval, true);
        for label in ["Deny", "Approve"] {
            let key = format!("decide-{label}-{APPROVAL_ID}");
            reveal(&mut rt, &key);
            press(&mut rt, &key, rune::TouchPhase::Cancelled);
        }
        rt.key(crate::keys::plain(Key::Enter));
        settle_layout(&mut rt);
        assert!(
            rt.state.notice.is_none(),
            "no unsupported decision was attempted"
        );
        assert_no_typing(&client);
    }
}

#[test]
fn completed_phone_touches_use_the_existing_answer_and_decision_protocols() {
    use phux_protocol::ids::ApprovalId;
    use phux_protocol::wire::frame::{AgentEvent, Command, FrameKind};

    let (client, mut rt) = fixture((320, 568), true, 1.0);
    prepare(&mut rt, Scene::Question, false);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    client
        .feed(FrameKind::Event {
            terminal: Some(terminal.clone()),
            event: AgentEvent::Asked {
                id: QUESTION.into(),
                question: WORDS.into(),
                suggestions: ANSWERS.iter().map(|word| (*word).to_owned()).collect(),
                elapsed_seconds: None,
            },
            stamp: None,
        })
        .unwrap();
    assert_no_typing(&client);
    let key = format!("chip-{terminal}-{}", ANSWERS[0]);
    reveal(&mut rt, &key);
    press(&mut rt, &key, rune::TouchPhase::Ended);
    let frames: Vec<_> = client
        .take_outbound()
        .iter()
        .map(|bytes| FrameKind::decode(bytes).unwrap().0)
        .collect();
    assert_eq!(
        frames
            .iter()
            .filter(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: Command::ApplyInput { .. },
                    ..
                }
            ))
            .count(),
        1,
        "a completed answer uses acknowledged input exactly once"
    );

    let (client, mut rt) = fixture((320, 568), true, 1.0);
    prepare(&mut rt, Scene::Approval, false);
    let key = format!("decide-Approve-{APPROVAL_ID}");
    reveal(&mut rt, &key);
    assert_no_typing(&client);
    press(&mut rt, &key, rune::TouchPhase::Ended);
    let decide_key = ApprovalId::parse(APPROVAL_ID).unwrap().decide_key();
    let frames: Vec<_> = client
        .take_outbound()
        .iter()
        .map(|bytes| FrameKind::decode(bytes).unwrap().0)
        .collect();
    assert_eq!(
        frames
            .iter()
            .filter(|frame| matches!(frame,
                FrameKind::SetMetadata { key, .. } if key == &decide_key
            ))
            .count(),
        1,
        "a completed approval uses the held-action decision gate"
    );
}

#[test]
fn inline_phone_answers_scroll_within_the_pane_and_no_choices_has_an_honest_hint() {
    let size = (320, 568);
    let (client, mut rt) = fixture(size, true, 1.0);
    prepare(&mut rt, Scene::Inline, false);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    let key = format!("chip-{terminal}-Wait");
    let card = crate::ui::element(&rt, &format!("ask-{terminal}"));
    assert_eq!(card.role, "group");
    assert!(
        !card.focusable,
        "the scroll boundary is not a phantom button"
    );
    let before = rt.presented(&key).unwrap().0[1];
    // The header names the question too; the swipe is on the card's.
    let question = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.text.as_deref() == Some(WORDS)
                && !(e.key.as_deref()).is_some_and(|k| k.starts_with("phone-place-"))
        })
        .unwrap();
    let [x, y, w, h] = question.visible;
    assert!(h > 0.0, "the swipe starts on actual question text");
    let start = (x + w / 2.0, y + h / 2.0);
    rt.touch(8, rune::TouchPhase::Started, start.0, start.1, 0.1);
    rt.frame(1.0 / 60.0);
    rt.touch(8, rune::TouchPhase::Moved, start.0, start.1 - 100.0, 0.2);
    rt.frame(1.0 / 60.0);
    rt.touch(8, rune::TouchPhase::Ended, start.0, start.1 - 100.0, 0.25);
    settle_layout(&mut rt);
    let after = rt.presented(&key).unwrap().0[1];
    assert!(
        after < before - 20.0,
        "text swipe scrolls the card, not the terminal: {before} → {after}"
    );
    reveal(&mut rt, &key);
    press(&mut rt, &key, rune::TouchPhase::Cancelled);
    assert_no_typing(&client);
    assert!(!rt.state.inbox.open);

    let (_, mut rt) = fixture(size, true, 1.0);
    prepare(&mut rt, Scene::InlineNoChoices, false);
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("Reply in Inbox"));
    assert!(!tree.contains("Tap an answer"));
}

fn asked(rt: &mut Runtime<Desk>, suggestions: &[&str]) {
    let terminal_id = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    rt.state.connection.topology = rt
        .state
        .connection
        .client
        .as_ref()
        .and_then(|c| c.topology());
    rt.state.activities.apply(
        &Event::AgentAsked {
            terminal_id,
            question_id: "q-1".into(),
            text: "Continue?".into(),
            suggestions: suggestions.iter().map(|s| (*s).to_owned()).collect(),
            waiting_seconds: None,
        },
        &[],
    );
}

#[test]
fn suggested_answers_are_named_buttons() {
    let (_, mut rt) = crate::test_support::input_fixture();
    rt.frame(0.0);
    asked(&mut rt, &["yes", "no"]);
    rt.update(|d, _| d.toggle_inbox());
    rt.frame(0.0);
    let chips: Vec<_> = (rt.elements().into_iter())
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("chip-")))
        .collect();
    assert_eq!(chips.len(), 2, "one chip per answer");
    for chip in &chips {
        assert_eq!(chip.role, "button");
        assert!(chip.focusable, "a chip is a Tab stop");
        assert!(matches!(chip.label.as_deref(), Some("yes" | "no")));
    }
}

/// An item is one named list item to a screen reader: who asks and its
/// state's word, selected while it is the picked one, its answers still
/// buttons inside it. The terminal behind it reads as its text area.
#[test]
fn a_screen_reader_hears_an_item_by_who_asks_and_its_state() {
    let (_, mut rt) = fixture((1100, 720), false, 1.0);
    rt.update(|d, _| {
        d.set_assistive_reader(true);
    });
    rt.frame(0.0);
    let window = rt.accessibility_json().to_string();
    assert!(
        window.contains("\"roleDescription\":\"terminal\""),
        "{window}"
    );
    assert!(
        window.contains("native input: waiting for review"),
        "{window}"
    );
    rt.update(|d, _| question(d, &["yes", "no"]));
    rt.update(|d, _| d.toggle_inbox());
    rt.frame(1.0);
    let tree = rt.accessibility_json();
    let list = crate::ui::keyed(&tree, "inbox-list").expect("the list");
    assert_eq!(
        (&list["role"], &list["name"]),
        (&"list".into(), &"Inbox".into())
    );
    let first = super::item_key(&rt.state.inbox_items()[0]);
    let item = crate::ui::keyed(&tree, &first).expect("an item");
    assert_eq!(item["role"], "list-item", "{item}");
    assert_eq!(
        item["name"], "Claude — native release verification, needs you",
        "{item}"
    );
    assert!(
        item["states"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "selected"),
        "{item}"
    );
    assert!(
        item["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "click"),
        "{item}"
    );
    assert!(item.to_string().contains("\"name\":\"yes\""), "{item}");
}

/// A card's detail says where the pane is without repeating its title: a
/// shell's ask is headed by its label, so the label leaves the detail; an
/// agent's card keeps it beside the session.
#[test]
fn a_waiting_card_places_its_pane_without_repeating_the_title() {
    let shell = crate::inbox::Waiting {
        terminal: phux_protocol::ids::ResourceId::local(1),
        session: "phux".to_owned(),
        label: "bash \u{b7} website".to_owned(),
        agent: None,
        kind: None,
        mark: crate::activity::Mark::Blocked,
        ask: None,
        host: None,
        background: false,
    };
    assert_eq!(super::place(&shell), "phux");
    let remote = crate::inbox::Waiting {
        host: Some("mini".to_owned()),
        ..shell.clone()
    };
    assert_eq!(super::place(&remote), "mini \u{b7} phux");
    let agent = crate::inbox::Waiting {
        agent: Some("codex".to_owned()),
        label: "review #2617".to_owned(),
        kind: Some("acp".to_owned()),
        ..shell
    };
    assert_eq!(super::place(&agent), "review #2617 \u{b7} phux \u{b7} acp");
}

/// Option A for phux-cf5ww.13: on a phone the question stands above the
/// terminal, which moves down and fits what is left, so the agent's own
/// prompt is never under the card.
#[test]
fn a_phone_question_stands_above_the_terminal_not_over_it() {
    let (_client, mut rt) = fixture((393, 852), true, 2.0);
    settle_layout(&mut rt);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    let host = format!("{}{terminal}", crate::ui::questions::PANE_HOST);
    let alone = crate::ui::element(&rt, &host).rect;
    prepare(&mut rt, Scene::Inline, false);
    let [_, card_y, _, card_h] = crate::ui::element(&rt, &format!("ask-{terminal}")).rect;
    let [_, top, _, height] = crate::ui::element(&rt, &host).rect;
    assert!(
        card_y + card_h <= top,
        "the card ends at {} and the terminal starts at {top}",
        card_y + card_h
    );
    assert!(height < alone[3], "the terminal fits under the card");
    let rows = rt.state.metrics().cell_h * 8.0;
    assert!(
        height >= rows,
        "it keeps at least eight rows: {height} < {rows}"
    );
}
