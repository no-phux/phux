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
