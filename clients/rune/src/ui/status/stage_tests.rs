//! A stopped stage's one face: symbol, title, sentence, Details, one action.

use super::*;

/// A pane whose picture never came offers to try again first.
#[test]
fn a_stalled_pane_offers_try_again_first() {
    let (title, detail) = words(&Standing::OpeningStalled, "mini", true);
    assert_eq!(title, "This pane didn't load");
    assert!(detail.contains("mini"), "{detail}");
    let first = remedy(&Standing::OpeningStalled).expect("a remedy");
    assert_eq!(first.label, "Try again");
}
