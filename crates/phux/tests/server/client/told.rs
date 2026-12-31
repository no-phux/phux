//! What a server tells, as the records that a client keeps.

use phux_client_core::blocks::{BlockRead, Change, Live};
use phux_protocol::v2 as wire;

use super::same;

pub(super) fn block(view: &wire::BlockView) -> BlockRead {
    BlockRead {
        block: same(&view.block),
        live: Live {
            down: same(&view.down),
            status: same(&view.status),
            size: same(&view.size),
            lease: same(&view.lease),
            asks: same(&view.asks),
            finished: same(&view.finished),
            unseen: same(&view.unseen),
            typed: same(&view.typed),
        },
    }
}

/// What a change on the wire is for the records a client keeps.
pub(super) fn change(change: &wire::Change) -> Vec<Change> {
    use wire::Change as Told;
    let one = match change {
        Told::Session(session) => Change::Session(same(session)),
        Told::SessionGone => Change::SessionGone,
        Told::Tab(tab) => Change::Tab(same(tab)),
        Told::TabGone { tab } => Change::TabGone(same(tab)),
        Told::Block(block) => Change::Block(same(block)),
        Told::BlockGone { block, left } => {
            let left = left.iter().map(|left| Change::Left(same(left)));
            return std::iter::once(Change::BlockGone(same(block)))
                .chain(left)
                .collect();
        }
        Told::Closing(close) => Change::Closing(same(close)),
        Told::ClosingOver { close, .. } => Change::ClosingOver(same(close)),
        Told::Status { block, status } => Change::Status(same(block), Some(same(status))),
        Told::Unseen { block, unseen } => Change::Unseen(same(block), same(unseen)),
        Told::Finished { block, at } => Change::Finished(same(block), same(at)),
        Told::Size { block, size } => Change::Size(same(block), Some(same(size))),
        Told::Lease { block, lease } => Change::Lease(same(block), same(lease)),
        Told::Ask { block, ask } => Change::Ask(same(block), Box::new(same(ask))),
        Told::AskOver { block, ask } => Change::AskOver(same(block), same(ask)),
        Told::Typed { block, typed } => Change::Typed(same(block), same(typed)),
        Told::Down { block, down } => Change::Down(same(block), same(down)),
        // Nothing these records keep.
        Told::Other
        | Told::Data { .. }
        | Told::Custom { .. }
        | Told::Ending(_)
        | Told::EndingOver { .. }
        | Told::Owed(_)
        | Told::OwedSettled { .. } => return Vec::new(),
        other => panic!("nobody expects {other:?} here"),
    };
    vec![one]
}
