//! Complete feedback and verbatim commands, including accessibility text sizes.
use super::*;

fn words(rt: &Runtime<Desk>, value: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some(value))
        .unwrap_or_else(|| panic!("missing {value}"))
}

fn horizontal(inner: [f32; 4], outer: [f32; 4]) {
    assert!(
        inner[0] >= outer[0] - 0.5 && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5,
        "{inner:?} outside horizontal bounds {outer:?}"
    );
}

fn viewport(rt: &Runtime<Desk>, path: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .filter(|e| e.scroll_axes[1] && path.starts_with(&format!("{}/", e.path)))
        .max_by_key(|e| e.path.len())
        .expect("text's actual scrolling ancestor")
        .visible
}

fn readable(rt: &Runtime<Desk>, value: &str) {
    let e = words(rt, value);
    assert!(!e.truncate && !e.text_cut, "{e:?}");
    horizontal(e.rect, viewport(rt, &e.path));
    let [width, height] = e.text_size.expect("laid out text");
    assert!(width <= e.rect[2] + 0.5, "{e:?}");
    assert!(height <= e.rect[3] + 0.5, "{e:?}");
}

fn reveal_text(rt: &mut Runtime<Desk>, value: &str) {
    let text = words(rt, value);
    let body = viewport(rt, &text.path);
    // Centre fitting text in its actual scroll viewport using real wheel input.
    // Tall text remains vertically scrollable, not shrunk or truncated.
    rt.wheel(
        body[0] + body[2] / 2.0,
        body[1] + body[3] / 2.0,
        body[1] + ((body[3] - text.rect[3]) / 2.0).max(0.0) - text.rect[1],
    );
    settle_animations(rt);
}

pub(super) fn capture_stages(
    gpu: &rune::render::Gpu,
    renderer: &mut rune::render::Renderer,
    rt: &mut Runtime<Desk>,
    case: Case,
) {
    keyboard_focus(rt, "check-refresh");
    capture(gpu, renderer, rt, case, "heading-revealed");
    reveal_text(rt, "Restore after restart");
    capture(gpu, renderer, rt, case, "title-revealed");
    reveal_text(rt, FIX);
    capture(gpu, renderer, rt, case, "command-revealed");
}

#[test]
fn checklist_feedback_and_exact_commands_fit_without_smaller_type() {
    for case in cases() {
        let mut rt = fixture(case);
        keyboard_focus(&mut rt, "check-refresh");
        complete(&rt, "check-refresh", case, "Refresh");
        readable(&rt, "What works here");
        readable(&rt, "Restore after restart");
        readable(&rt, "The server is not supervised.");
        readable(&rt, FIX);
        readable(&rt, &format!("Runs on {}.", crate::machines::LOCAL));
        if case.phone() && case.large {
            let heading = words(&rt, "What works here");
            let refresh = crate::ui::element(&rt, "check-refresh");
            assert!(heading.rect[1] + heading.rect[3] <= refresh.rect[1] + 0.5);
            // Preserve the actual scaled fonts rather than fitting by shrinking.
            assert!(heading.text_style.unwrap().size > 30.0);
            assert!(words(&rt, FIX).text_style.unwrap().size > 30.0);
        }
        reveal_text(&mut rt, FIX);
        let command = words(&rt, FIX);
        contained(command.rect, command.visible);
    }
}

#[test]
fn checklist_long_tokens_wrap_and_copy_remains_verbatim() {
    const LONG: &str = "phux agent setup a-long-future-tool-identifier-without-spaces";
    for case in cases().filter(|case| case.phone()) {
        let mut rt = fixture(case);
        rt.update(|d, _| {
            let shown = d.machines.checklist.as_mut().unwrap();
            shown.answer.as_mut().unwrap().as_mut().unwrap()[0].fix = Some(LONG.into());
        });
        settle_animations(&mut rt);
        readable(&rt, LONG);
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        keyboard_focus(&mut rt, COPY);
        assert!(rt.accessibility_action(COPY, rune::accesskit::Action::Click, None));
        settle_animations(&mut rt);
        complete(&rt, COPY, case, "Copied");
        assert_eq!(board.text().as_deref().map(String::as_str), Some(LONG));
        assert!(rt.state.machines.open, "Copy cannot invoke Run");
    }
}
