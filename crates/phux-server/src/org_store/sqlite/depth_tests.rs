use phux_core::arrangement::{Group, LayoutNode, SplitDir};
use phux_core::{Arrangement, ArrangementKey, ArrangementOwner, EntryRef, Revision};
use phux_core::{ResourceKey, SessionKey};

use super::{Stored as _, checked_json, decode_row};

#[test]
fn a_window_past_the_json_recursion_limit_saves_and_reads_back() {
    let leaf = |n| LayoutNode::Leaf(EntryRef::member([n; 16], ResourceKey::from_bytes([n; 16])));
    let mut tree = leaf(0);
    for n in 1..200 {
        tree = LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.5,
            left: Box::new(leaf(n)),
            right: Box::new(tree),
        };
    }
    let deep = Arrangement {
        key: ArrangementKey::from_bytes([1; 16]),
        owner: ArrangementOwner::Session(SessionKey::from_bytes([2; 16])),
        groups: vec![Group {
            id: [3; 16],
            name: None,
            tree,
            locked: false,
        }],
        revision: Revision::FIRST,
    };
    let encoded = checked_json(&deep.to_row()).expect("a deep window saves");
    assert_eq!(Arrangement::from_row(decode_row(&encoded).unwrap()), deep);
}
