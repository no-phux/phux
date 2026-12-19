//! A close Undo can take back says so.

use super::*;

/// A server that keeps closed panes for Undo's minute.
struct Held;

impl Names for Held {
    fn pane(&self, id: &ResourceId) -> String {
        format!("top ({id})")
    }
    fn undo_secs(&self, _: &[ResourceId]) -> Option<u32> {
        Some(60)
    }
}

/// A close Undo can take back says so rather than that its program ends.
#[test]
fn an_undoable_close_says_it_can_be_undone() {
    let keeps = "Its program keeps running for a minute, so you can undo this.";
    let close = question(&Pending::Close(ResourceId::local(4)), true, &Held);
    assert_eq!(close.body.as_deref(), Some(keeps));
    let tab = question(&Pending::CloseTab(vec![ResourceId::local(4)]), true, &Held);
    assert_eq!(tab.body.as_deref(), Some(keeps));
    let others = Pending::ClosePanes(vec![ResourceId::local(1), ResourceId::local(2)]);
    assert_eq!(
        question(&others, true, &Held).body.as_deref(),
        Some("Their programs keep running for a minute, so you can undo this.")
    );
}
