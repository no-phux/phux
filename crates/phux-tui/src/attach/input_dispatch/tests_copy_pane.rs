//! `copy-pane-id` and `copy-pane-link` copy the focused pane's address,
//! its host included on a linked machine.

use phux_protocol::ResourceId;

use crate::layout::ArrangementDoc;

use super::args::bare_action;
use super::test_support::*;

#[test]
fn copy_pane_id_and_link_name_the_focused_pane_and_its_host() {
    for (pane, id, link) in [
        (tid(3), "@3", "phux://pane/@3"),
        (
            ResourceId::satellite("box", 7),
            "box/@7",
            "phux://pane/box/@7",
        ),
    ] {
        let mut f = fx(ArrangementDoc::single(pane));
        for (action, text) in [("copy-pane-id", id), ("copy-pane-link", link)] {
            let effects = f.run(&bare_action(action));
            assert_eq!(effects.clipboard.as_deref(), Some(text), "{action}");
            assert_eq!(f.rename_notice.take(), Some(format!("copied {text}")));
        }
    }
}
