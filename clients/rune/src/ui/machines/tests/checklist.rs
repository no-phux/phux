//! Checklist actions in the real Machines sheet, not a button-only harness.
use super::*;
use crate::desk::machines::checklist::{Item, Verdict};
use crate::test_support::drive::settle_ticks;

mod readability;

const COPY: &str = "check-copy-restore";
const RUN: &str = "check-run-restore";
const FIX: &str = "phux service install --adopt";
const FORMS: [(&str, (u32, u32), u32); 6] = [
    ("desktop", (1100, 720), 1),
    ("desktop-min", (640, 360), 1),
    ("phone", (393, 852), 1),
    ("small", (320, 568), 1),
    ("native", (393, 480), 2),
    ("native-small", (320, 340), 2),
];

#[derive(Clone, Copy)]
struct Case {
    form: &'static str,
    size: (u32, u32),
    scale: u32,
    dark: bool,
    large: bool,
}

impl Case {
    fn phone(self) -> bool {
        !self.form.starts_with("desktop")
    }

    fn stem(self, stage: &str) -> String {
        format!(
            "machine-checklist-{}-{}-{}-{stage}-{}x",
            self.form,
            if self.dark { "dark" } else { "light" },
            if self.large { "ax5" } else { "standard" },
            self.scale,
        )
    }
}

fn cases() -> impl Iterator<Item = Case> {
    FORMS.into_iter().flat_map(|(form, size, scale)| {
        [false, true].into_iter().flat_map(move |dark| {
            [false, true].into_iter().map(move |large| Case {
                form,
                size,
                scale,
                dark,
                large,
            })
        })
    })
}

fn fixture(case: Case) -> Runtime<Desk> {
    let (_, mut rt) = crate::test_support::input_fixture();
    rt.set_viewport((case.size.0 as f32, case.size.1 as f32), case.scale as f32);
    rt.set_srgb_blend(true);
    rt.set_system_reduced_motion(true);
    rt.update(|d, _| {
        d.settings.theme = crate::theme::find(if case.dark { "phux-dark" } else { "phux-light" });
        if case.phone() {
            d.phone = Some(crate::desk::phone::Phone::default());
            d.phone.as_mut().unwrap().keyboard = case.scale == 2;
        }
        if case.scale == 2 {
            // Reduced logical room at 2x, not proof of UIKit or hardware input.
            d.native = Some(crate::mobile::Platform::test());
        }
        d.set_accessibility(
            false,
            if case.large {
                "UICTContentSizeCategoryAccessibilityXXXL"
            } else {
                "UICTContentSizeCategoryL"
            },
        );
        d.machines.open = true;
        d.machines.field.replace_text("draft@computer");
        // Ask while disconnected, so the worker cannot make a network call.
        // Seeding answer is safe: pump_checklist only installs the inbox when
        // answer.is_none(). The worker cannot overwrite this public answer.
        let client = d.connection.client.take();
        d.ask_checklist(None);
        d.connection.client = client;
        d.machines.checklist.as_mut().unwrap().answer = Some(Ok(vec![Item {
            id: "restore".into(),
            title: "Restore after restart".into(),
            verdict: Verdict::Off,
            reason: "The server is not supervised.".into(),
            fix: Some(FIX.into()),
        }]));
    });
    settle_animations(&mut rt);
    rt
}

fn contained(inner: [f32; 4], outer: [f32; 4]) {
    for axis in [0, 1] {
        assert!(
            inner[axis] >= outer[axis] - 0.5
                && inner[axis] + inner[axis + 2] <= outer[axis] + outer[axis + 2] + 0.5,
            "{inner:?} outside {outer:?}"
        );
    }
}

fn complete(rt: &Runtime<Desk>, key: &str, case: Case, words: &str) {
    let e = crate::ui::element(rt, key);
    assert!(e.focusable && !e.inert, "{e:?}");
    if case.phone() {
        assert!(e.rect[2] >= 44.0 && e.rect[3] >= 44.0, "{e:?}");
        contained(e.rect, crate::ui::element(rt, "machines-body").visible);
    }
    contained(e.rect, [0.0, 0.0, rt.viewport.0, rt.viewport.1]);
    contained(e.rect, e.visible);
    hit_bounds(rt, key);
    labels_fit(rt, key, words);
}

fn hit_bounds(rt: &Runtime<Desk>, key: &str) {
    let e = crate::ui::element(rt, key);
    // Check the whole presented target, not Runtime::find's clipped centre.
    for x in [0.5, e.rect[2] / 2.0, e.rect[2] - 0.5] {
        for y in [0.5, e.rect[3] / 2.0, e.rect[3] - 0.5] {
            assert!(rt.contains(key, e.rect[0] + x, e.rect[1] + y), "{e:?}");
        }
    }
    // Rounded corners need not hit. The centre line, including each enlarged
    // vertical edge, must belong to this action rather than an overlay.
    for y in [0.5, e.rect[3] / 2.0, e.rect[3] - 0.5] {
        let hit = rt
            .element_at(e.rect[0] + e.rect[2] / 2.0, e.rect[1] + y)
            .expect("visible action");
        assert!(
            hit.path().split('/').any(|part| part == key),
            "{key} covered by {hit:?}"
        );
    }
}

fn labels_fit(rt: &Runtime<Desk>, key: &str, words: &str) {
    let e = crate::ui::element(rt, key);
    let elements = rt.elements();
    let labels: Vec<_> = elements
        .iter()
        .filter(|child| child.text.is_some() && child.path.starts_with(&format!("{}/", e.path)))
        .collect();
    assert!(
        labels
            .iter()
            .any(|label| label.text.as_deref() == Some(words)),
        "must inspect the actual {words} label"
    );
    for label in labels {
        contained(label.rect, e.rect);
        contained(label.rect, label.visible);
    }
}

fn focused(rt: &Runtime<Desk>, key: &str) {
    let e = crate::ui::element(rt, key);
    assert!(e.focused && e.focus_visible, "{e:?}");
}

fn press_center(rt: &mut Runtime<Desk>, phase: rune::TouchPhase, at: f64) {
    let [x, y, w, h] = crate::ui::element(rt, COPY).rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    assert!(rt.contains(COPY, x, y));
    rt.touch(7, rune::TouchPhase::Started, x, y, at);
    settle_ticks(rt);
    rt.touch(7, phase, x, y, at + 0.05);
    settle_animations(rt);
}

fn touch_reveal(rt: &mut Runtime<Desk>) {
    for swipe in 0..=12 {
        let action = crate::ui::element(rt, COPY);
        if action
            .rect
            .into_iter()
            .zip(action.visible)
            .all(|(a, b)| (a - b).abs() < 0.5)
        {
            return;
        }
        assert!(
            swipe < 12,
            "touch scrolling did not reveal Copy: {action:?}"
        );
        let body = crate::ui::element(rt, "machines-body").visible;
        let x = body[0] + body[2] / 2.0;
        let start = body[1] + body[3] * 0.8;
        let end = body[1] + body[3] * 0.2;
        let at = 3.0 + f64::from(swipe);
        rt.touch(1, rune::TouchPhase::Started, x, start, at);
        rt.touch(1, rune::TouchPhase::Moved, x, end, at + 0.1);
        rt.touch(1, rune::TouchPhase::Ended, x, end, at + 0.2);
        settle_animations(rt);
    }
}

fn keyboard_copy(rt: &mut Runtime<Desk>, case: Case, board: &rune::clipboard::MemoryClipboard) {
    // Real Tab traversal between sibling actions, then Space on Copy.
    keyboard_focus(rt, COPY);
    focused(rt, COPY);
    rt.key(crate::keys::plain(rune::Key::Tab));
    settle_animations(rt);
    focused(rt, RUN);
    complete(rt, RUN, case, "Run in a new pane");
    rt.key(rune::KeyEvent {
        key: rune::Key::Tab,
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    settle_animations(rt);
    focused(rt, COPY);
    rt.update(|d, _| d.machines.checklist.as_mut().unwrap().copied = None);
    board.set_text("clipboard retained");
    settle_animations(rt);
    rt.key(crate::keys::plain(rune::Key::Text(" ".into())));
    settle_animations(rt);
    complete(rt, COPY, case, "Copied");
    assert_eq!(board.text().as_deref().map(String::as_str), Some(FIX));
    assert_eq!(
        rt.state
            .machines
            .checklist
            .as_ref()
            .unwrap()
            .copied
            .as_deref(),
        Some("restore")
    );
}

#[test]
fn checklist_targets_labels_touch_and_keyboard_preserve_the_session() {
    for case in cases() {
        let mut rt = fixture(case);
        let board = rune::clipboard::memory();
        board.set_text("clipboard retained");
        rt.use_clipboard(&board);
        let client = rt.state.connection.client.as_ref().unwrap().clone();
        let layout = rt.state.connection.layout.clone();
        let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
        let current = rt.state.machines.current.clone();
        let hosts = rt.state.machines.hosts.clone();
        let keyboard = rt.state.phone.as_ref().map(|p| p.keyboard);
        let _ = client.take_outbound();

        if case.phone() {
            touch_reveal(&mut rt);
        } else {
            keyboard_focus(&mut rt, COPY);
        }
        complete(&rt, COPY, case, "Copy");
        if !case.phone() && !case.large {
            assert!(crate::ui::element(&rt, COPY).rect[3] < 44.0);
            let copy = crate::ui::element(&rt, COPY).rect;
            let run = crate::ui::element(&rt, RUN).rect;
            assert!((copy[1] + copy[3] / 2.0 - run[1] - run[3] / 2.0).abs() < 0.5);
        }

        press_center(&mut rt, rune::TouchPhase::Cancelled, 30.0);
        assert!(
            rt.state
                .machines
                .checklist
                .as_ref()
                .unwrap()
                .copied
                .is_none()
        );
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("clipboard retained")
        );
        press_center(&mut rt, rune::TouchPhase::Ended, 31.0);
        assert_eq!(
            rt.state
                .machines
                .checklist
                .as_ref()
                .unwrap()
                .copied
                .as_deref(),
            Some("restore")
        );
        assert_eq!(board.text().as_deref().map(String::as_str), Some(FIX));
        complete(&rt, COPY, case, "Copied");

        keyboard_copy(&mut rt, case, &board);

        assert!(
            rt.state.machines.open,
            "Copy must not invoke its Run neighbour"
        );
        assert_eq!(rt.state.machines.field.text, "draft@computer");
        assert_eq!(rt.state.machines.current, current);
        assert_eq!(rt.state.machines.hosts, hosts);
        assert_eq!(rt.state.connection.layout, layout);
        assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
        assert!(std::sync::Arc::ptr_eq(
            rt.state.connection.client.as_ref().unwrap(),
            &client
        ));
        assert_eq!(rt.state.phone.as_ref().map(|p| p.keyboard), keyboard);
        for frame in crate::test_support::sent(&client) {
            use phux_protocol::wire::frame::FrameKind;
            assert!(
                !matches!(
                    frame,
                    FrameKind::InputKey { .. }
                        | FrameKind::InputPaste { .. }
                        | FrameKind::InputMouse { .. }
                        | FrameKind::Command { .. }
                ),
                "Copy/navigation must not type or submit a session command: {frame:?}"
            );
        }
    }
}

fn capture(
    gpu: &rune::render::Gpu,
    renderer: &mut rune::render::Renderer,
    rt: &mut Runtime<Desk>,
    case: Case,
    stage: &str,
) {
    let stem = case.stem(stage);
    let size = (case.size.0 * case.scale, case.size.1 * case.scale);
    let pixels = crate::ui::offscreen_as_app_with_renderer(gpu, renderer, rt, size);
    crate::test_support::snap::frame("settings", &stem, rt, size, &pixels, &stem);
    if let Some(dir) = crate::test_support::snap::dir("settings") {
        let path = dir.join(format!("{stem}.json"));
        let mut metadata: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let copy = crate::ui::element(rt, COPY);
        let run = crate::ui::element(rt, RUN);
        metadata["checklist"] = serde_json::json!({
            "stage": stage,
            "copyRect": copy.rect, "copyVisible": copy.visible,
            "runRect": run.rect, "runVisible": run.visible,
            "copied": rt.state.machines.checklist.as_ref().unwrap().copied,
            "copyActivation": "accessibility Click after keyboard reveal",
            "scope": "real Desk/Runtime/GPU app-sRGB; synthetic native-like room, not hardware or UIKit",
            "comparison": "same fixture on both products; observed geometry, no new-target assertions"
        });
        std::fs::write(path, serde_json::to_vec_pretty(&metadata).unwrap()).unwrap();
    }
}

/// Deliberately does not call complete/reveal: old Copy must still export.
#[test]
fn machine_checklist_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for case in cases() {
        let mut rt = fixture(case);
        let mut renderer = rune::render::Renderer::new(
            &gpu.device,
            rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix(),
        );
        renderer.set_srgb_blend(true);
        capture(gpu, &mut renderer, &mut rt, case, "open");
        readability::capture_stages(gpu, &mut renderer, &mut rt, case);
        keyboard_focus(&mut rt, COPY);
        assert!(rt.accessibility_action(COPY, rune::accesskit::Action::Click, None));
        settle_animations(&mut rt);
        capture(gpu, &mut renderer, &mut rt, case, "copied");
        keyboard_focus(&mut rt, RUN);
        capture(gpu, &mut renderer, &mut rt, case, "action-revealed");
    }
}
