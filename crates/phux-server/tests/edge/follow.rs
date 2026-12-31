//! A client that only applies what it is told.

use phux_protocol::v2::server::EventSent;
use phux_protocol::v2::{BlockView, Change, HostView, Kept, Left, Open, SessionView};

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
        other => now(view, other),
    }
}

/// What is true of a block and not stored.
fn now(view: &mut SessionView, change: &Change) {
    let block = match change {
        Change::Status { block, .. }
        | Change::Size { block, .. }
        | Change::Lease { block, .. }
        | Change::Typed { block, .. }
        | Change::Down { block, .. }
        | Change::Ask { block, .. }
        | Change::AskOver { block, .. }
        | Change::Unseen { block, .. }
        | Change::Finished { block, .. } => *block,
        other => panic!("not about a session: {other:?}"),
    };
    let row = view.blocks.iter_mut().find(|row| row.block.key == block);
    let row = row.expect("it was told of the block first");
    match change {
        Change::Status { status, .. } => row.status = Some(status.clone()),
        Change::Size { size, .. } => row.size = Some(size.clone()),
        Change::Lease { lease, .. } => row.lease.clone_from(lease),
        Change::Typed { typed, .. } => row.typed = Some(typed.clone()),
        Change::Down { down, .. } => row.down.clone_from(down),
        Change::Unseen { unseen, .. } => row.unseen.clone_from(unseen),
        Change::Finished { at, .. } => row.finished = Some(*at),
        Change::AskOver { ask, .. } => row.asks.retain(|had| had.id != *ask),
        Change::Ask { ask, .. } => match row.asks.iter_mut().find(|had| had.id == ask.id) {
            Some(had) => *had = (**ask).clone(),
            None => row.asks.push((**ask).clone()),
        },
        _ => unreachable!(),
    }
}

/// Apply one group about the host's own lists.
pub fn apply_host(view: &mut HostView, group: &[EventSent]) {
    let live = group[0].live.expect("the lists have only this number");
    assert!(live > view.live, "{live} after {}", view.live);
    view.live = live;
    for (n, sent) in group.iter().enumerate() {
        assert_eq!((sent.view, sent.live), (None, Some(live)));
        assert_eq!(sent.more, (n + 1 < group.len()).then_some(true));
        let Open::Known(change) = &sent.event.change else {
            panic!("an unknown change")
        };
        host_one(view, change);
    }
    view.sessions.sort_by_key(|line| line.session.key);
    view.hosts.sort_by_key(|line| line.host);
    view.clients.sort_by_key(|line| line.client.id);
    view.owed.sort_by_key(|owed| (owed.host, owed.block));
    view.stops.sort_by_key(|stop| (stop.block, stop.run.id));
}

fn host_one(view: &mut HostView, change: &Change) {
    match change {
        Change::Other => {}
        Change::Line(line) => {
            view.sessions
                .retain(|had| had.session.key != line.session.key);
            view.sessions.push((**line).clone());
        }
        Change::LineGone(on) => view.sessions.retain(|had| had.session.key != on.session),
        Change::Host(line) => {
            view.hosts.retain(|had| had.host != line.host);
            view.hosts.push(line.clone());
        }
        Change::HostGone { host } => view.hosts.retain(|had| had.host != *host),
        Change::Client(line) => {
            view.clients.retain(|had| had.client.id != line.client.id);
            view.clients.push(line.clone());
        }
        Change::ClientGone { client } => view.clients.retain(|had| had.client.id != *client),
        Change::Owed(owed) => {
            view.owed
                .retain(|had| (had.host, had.block) != (owed.host, owed.block));
            view.owed.push(owed.clone());
        }
        Change::OwedSettled { host, block, .. } => {
            view.owed
                .retain(|had| (had.host, had.block) != (*host, *block));
        }
        Change::Ending(stop) => {
            view.stops
                .retain(|had| (had.block, had.run.id) != (stop.block, stop.run.id));
            view.stops.push((**stop).clone());
        }
        Change::EndingOver { block, run } => {
            view.stops
                .retain(|had| (had.block, had.run.id) != (*block, *run));
        }
        other => panic!("not about the host's lists: {other:?}"),
    }
}

fn bare(row: &phux_protocol::v2::Block) -> BlockView {
    let bare = serde_json::json!({"block": row, "asks": []});
    serde_json::from_value(bare).unwrap()
}
