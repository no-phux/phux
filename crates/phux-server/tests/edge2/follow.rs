//! A client that only applies what it is told.

use phux_protocol::v2::server::EventSent;
use phux_protocol::v2::{BlockView, Change, Kept, Left, Open, SessionView};

/// Apply every event of one group to `view`. The first group about a session
/// nobody read starts from `empty`.
pub fn apply(view: &mut Option<SessionView>, group: &[EventSent], empty: &SessionView) {
    let [number, live] = [group[0].view, group[0].live];
    assert!(number.is_some() != live.is_some(), "one of the two numbers");
    for (n, sent) in group.iter().enumerate() {
        assert_eq!([sent.view, sent.live], [number, live]);
        assert_eq!(sent.more, (n + 1 < group.len()).then_some(true));
        let Open::Known(change) = &sent.event.change else {
            panic!("an unknown change")
        };
        if matches!(change, Change::SessionGone) {
            let gone = view.take().expect("it was told of the session");
            assert!(number > Some(gone.view));
            continue;
        }
        change_one(view.get_or_insert_with(|| empty.clone()), change);
    }
    let Some(view) = view else { return };
    let counted = [(number, &mut view.view), (live, &mut view.live)];
    for (new, had) in counted {
        let Some(new) = new else { continue };
        assert!(new > *had, "{new} after {had}");
        *had = new;
    }
    view.session.view = view.view;
    // In the session's order, as a read has them.
    let order = &view.session.tabs;
    let place = |tab| order.iter().position(|key| *key == tab);
    view.tabs.sort_by_key(|tab| place(tab.key));
    view.blocks.sort_by_key(|row| row.block.key);
    view.closes.sort_by_key(|close| close.close);
}

fn change_one(view: &mut SessionView, change: &Change) {
    match change {
        Change::Other => {}
        Change::Session(row) => view.session = (**row).clone(),
        Change::Tab(row) => {
            view.tabs.retain(|tab| tab.key != row.key);
            view.tabs.push((**row).clone());
        }
        Change::TabGone { tab } => {
            let before = view.tabs.len();
            view.tabs.retain(|row| row.key != *tab);
            assert!(view.tabs.len() < before, "it was never told of {tab}");
        }
        Change::Block(row) => {
            let known = view
                .blocks
                .iter_mut()
                .find(|view| view.block.key == row.key);
            match known {
                Some(known) => known.block = (**row).clone(),
                None => view.blocks.push(bare(row)),
            }
        }
        Change::BlockGone { block, left } => {
            let before = view.blocks.len();
            view.blocks.retain(|row| row.block.key != *block);
            let knew = view.blocks.len() < before;
            let again = |had: &Kept<Left>| had.block == *block;
            assert!(
                knew || view.left.iter().any(again),
                "it was never told of {block}"
            );
            if let Some(left) = left {
                let same = |had: &Kept<Left>| (had.block, had.at) == (left.block, left.at);
                if let Some(had) = view.left.iter_mut().find(|had| same(had)) {
                    *had = (**left).clone();
                    return;
                }
                view.left.push((**left).clone());
                if view.left.len() > phux_protocol::v2::MAX_LEFT {
                    view.left.remove(0);
                }
            }
        }
        Change::Closing(row) => {
            view.closes.retain(|close| close.close != row.close);
            view.closes.push((**row).clone());
        }
        Change::ClosingOver { close, .. } => {
            let before = view.closes.len();
            view.closes.retain(|row| row.close != *close);
            assert!(view.closes.len() < before, "it was never told of {close}");
        }
        other => panic!("not from a commit: {other:?}"),
    }
}

fn bare(row: &phux_protocol::v2::Block) -> BlockView {
    let bare = serde_json::json!({"block": row, "asks": []});
    serde_json::from_value(bare).unwrap()
}
