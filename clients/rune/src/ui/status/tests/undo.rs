//! A close Undo can take back says so.

use phux_protocol::ids::SessionKey;

use super::*;

/// A server that keeps closed panes for Undo's minute.
struct Held {
    session: Vec<ResourceId>,
}

impl Held {
    fn panes(ids: &[u32]) -> Self {
        Self {
            session: ids.iter().copied().map(ResourceId::local).collect(),
        }
    }
}

impl Names for Held {
    fn pane(&self, id: &ResourceId) -> String {
        format!("top ({id})")
    }
    fn undo_secs(&self, panes: &[ResourceId]) -> Option<u32> {
        (!panes.is_empty() && panes.iter().all(ResourceId::is_local)).then_some(60)
    }
    fn session_panes(&self, _: SessionKey) -> Vec<ResourceId> {
        self.session.clone()
    }
}

/// A close Undo can take back says so rather than that its program ends.
#[test]
fn an_undoable_close_says_it_can_be_undone() {
    let held = Held::panes(&[4]);
    let keeps = "Its program keeps running for a minute, so you can undo this.";
    let close = question(&Pending::Close(ResourceId::local(4)), true, &held);
    assert_eq!(close.body.as_deref(), Some(keeps));
    let tab = question(&Pending::CloseTab(vec![ResourceId::local(4)]), true, &held);
    assert_eq!(tab.body.as_deref(), Some(keeps));
    let others = Pending::ClosePanes(vec![ResourceId::local(1), ResourceId::local(2)]);
    assert_eq!(
        question(&others, true, &held).body.as_deref(),
        Some("Their programs keep running for a minute, so you can undo this.")
    );
}

/// Closing a session mentions Undo only when the server can hold its panes
/// (at least one pane, all local, and Undo on); an empty or unheld session
/// still warns that everything running in it ends (phux-h92ch).
#[test]
fn an_undoable_session_close_says_it_can_be_undone() {
    let key = SessionKey::new([1; 16]).expect("a key");
    let pending = Pending::CloseSession(key, "work".to_owned());

    let one = question(&pending, true, &Held::panes(&[1]));
    assert_eq!(
        one.body.as_deref(),
        Some("Its program keeps running for a minute, so you can undo this.")
    );

    assert_eq!(one.title, "Close session 'work'?");

    let many = question(&pending, false, &Held::panes(&[1, 2]));
    assert_eq!(many.title, "Close session 'work' and its 2 panes?");
    assert_eq!(
        many.body.as_deref(),
        Some("Its programs keep running for a minute, so you can undo this.")
    );

    let empty = question(&pending, true, &Held::panes(&[]));
    assert_eq!(
        empty.body.as_deref(),
        Some("Everything running in it ends.")
    );

    let satellite = Held {
        session: vec![ResourceId::local(1), ResourceId::satellite("box", 2)],
    };
    assert_eq!(
        question(&pending, true, &satellite).body.as_deref(),
        Some("Everything running in it ends.")
    );

    assert_eq!(
        question(&pending, true, &bare).body.as_deref(),
        Some("Everything running in it ends.")
    );
}
