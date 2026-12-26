//! A stopped stage's one face: symbol, title, sentence, Details, one action.

use super::*;
use phux_client_runtime::control::Status;

/// Every stopped stage is one face: a symbol, a short title, one sentence,
/// the raw words folded behind Details, and exactly one primary action.
#[test]
fn a_failed_stage_says_it_plainly_and_folds_the_raw_words_away() {
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(std::sync::Arc::new(phux_client_runtime::Runtime::embedded(
        phux_client_runtime::control::ControlOptions::default(),
    )));
    desk.connection.status = Status::Failed;
    desk.connection.error = Some("quic: frame 7 was odd".to_owned());
    let standing = desk.standing();
    assert_eq!(
        standing,
        Standing::Unreachable("phux didn't answer.".to_owned())
    );
    let acts = stage_actions(&desk, &standing);
    assert_eq!(Act::prioritized(&acts).filter(|a| a.primary).count(), 1);
    let mut rt = crate::test_support::app(desk, (1100.0, 720.0), 2.0);
    rt.frame(0.0);
    let said = rt.accessibility_json().to_string();
    assert!(said.contains("Can't reach phux"), "{said}");
    assert!(said.contains("phux didn't answer."), "{said}");
    assert!(rt.find("placeholder-details-toggle").is_some());
    assert!(
        rt.find("placeholder-details").is_none(),
        "folded until asked"
    );
    rt.update(|d, _| d.link.details_shown = true);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("placeholder-details").is_some());
    assert!(
        rt.accessibility_json()
            .to_string()
            .contains("frame 7 was odd")
    );
}

/// A pane whose picture never came offers to try again first.
#[test]
fn a_stalled_pane_offers_try_again_first() {
    let (title, detail) = words(&Standing::OpeningStalled, "mini", true);
    assert_eq!(title, "This pane didn't load");
    assert!(detail.contains("mini"), "{detail}");
    let first = remedy(&Standing::OpeningStalled, false).expect("a remedy");
    assert_eq!(first.label, "Try again");
}

/// What a restart that ended several panes offers, the widest row there is.
fn widest(desk: &Desk, cx: &mut rune::Cx<Desk>) -> El {
    let t = &*Tokens::for_window(desk, cx);
    let standing = Standing::Ended(11);
    let (title, detail) = said(desk, &standing);
    let acts = [
        remedy(&standing, false).expect("Restore"),
        Act::new("Restart stopped pane…", "placeholder-review-raw", |_| {}).secondary(),
        Act::new("Other hosts…", "placeholder-machines", |_| {}).secondary(),
    ];
    let stage = dead_end::Stage {
        standing: &standing,
        title,
        detail,
        failed: false,
        details: None,
    };
    rune::col()
        .w_full()
        .h_full()
        .center()
        .child(dead_end::desktop(desk, stage, &acts, None, t))
}

/// The narrowest stage, beside a docked sidebar, at the largest text: the
/// buttons wrap, so none runs off it (seen with macOS's Text size at 17).
#[test]
fn a_stages_buttons_stay_inside_the_narrowest_stage() {
    // `MIN_STAGE`: any narrower and the sidebar folds away.
    let (width, height) = (420.0, crate::DESKTOP_MIN_SIZE.1);
    let mut desk = crate::test_support::window();
    desk.set_text_scale(1.4);
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, widest, (width, height), env);
    rt.frame(0.0);
    let restore = remedy(&Standing::Ended(11), false).expect("Restore").key;
    for key in [restore, "placeholder-review-raw", "placeholder-machines"] {
        let [x, y, w, h] = crate::test_support::drive::rect(&rt, key);
        assert!(
            x >= 0.0 && x + w <= width && y >= 0.0 && y + h <= height,
            "{key}: {x},{y} {w}x{h} in {width}x{height}"
        );
    }
}

/// What a 2.0 server answers this app, word for word.
const NEWER_SERVER: &str = "incompatible protocol: client offered 1.4.0, server requires 2.x; \
                            update phux there; a program started before an update keeps the old \
                            version until it is started again";

#[test]
fn a_2_0_server_sends_people_to_the_new_app_and_not_to_an_update() {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.link.incompatible = Some(NEWER_SERVER.to_owned());
    let standing = desk.standing();
    assert!(!updates_can_fix(&standing, false) && !updates_can_fix(&standing, true));
    let (title, detail) = said(&desk, &standing);
    assert_eq!(title, "Use the new Phux app");
    let here = crate::desk::link::here();
    assert!(detail.contains(&format!("phux on {here} is 2.0: use the new app")));
    assert!(detail.contains("`phux channel stable`."), "{detail}");
    let there = words(&standing, "mini", true).1;
    assert!(
        there.contains("`phux channel stable` on mini. Installing"),
        "{there}"
    );
    let size = (1100.0, 720.0);
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, env);
    rt.frame(0.0);
    let [x, _, w, _] = crate::test_support::drive::rect(&rt, "placeholder-copy");
    assert!(x + w < size.0, "beside the line, which wraps: {x} + {w}");
    assert!(rt.find("placeholder-retry").is_some(), "after a rollback");
    assert!(rt.find("placeholder-update").is_none());
}
