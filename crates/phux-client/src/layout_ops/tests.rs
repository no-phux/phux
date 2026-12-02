use super::*;
use crate::attach::connection::Connection;
use crate::layout::{
    Group, LayoutDecodeError, LayoutNode, LayoutState, SplitDir, adopt_unarranged_groups, leaves,
};
use crate::testkit::ScriptSpec;
use phux_protocol::wire::frame::FrameKind;

fn tid(id: u32) -> ResourceId {
    ResourceId::local(id)
}

/// Whose layout a key names: an unattributable key is `None`, never
/// `Legacy`, and a private `--projection` prefix is never the TUI's own.
#[test]
fn layout_key_session_names_the_owner_and_ignores_private_projections() {
    let own = |id| Some(LayoutKeyOwner::Session(SessionId::new(id)));
    assert_eq!(layout_key_session(LAYOUT_KEY), Some(LayoutKeyOwner::Legacy));
    assert_eq!(layout_key_session("phux.tui.layout/v1/7"), own(7));
    assert_eq!(layout_key_session(&layout_key(SessionId::new(42))), own(42));
    for foreign in [
        "phux.tui.layout/v1/zzz",
        "phux.tui.layout/v12",
        "phux.tui.other/v1",
        "myapp.layout/v1/7",
        "a.b.c.layout/v1/7",
    ] {
        assert_eq!(layout_key_session(foreign), None, "{foreign:?}");
    }
}

fn split(left: u32, right: u32, dir: SplitDir, ratio: f32) -> LayoutNode {
    LayoutNode::Split {
        dir,
        ratio,
        left: Box::new(LayoutNode::Leaf(tid(left))),
        right: Box::new(LayoutNode::Leaf(tid(right))),
    }
}

fn two_window_workspace() -> ArrangementDoc {
    ArrangementDoc {
        groups: vec![
            Group::new(
                "editor".to_owned(),
                LayoutState {
                    tree: Some(split(1, 2, SplitDir::Horizontal, 0.6)),
                    focus: Some(tid(1)),
                },
            ),
            Group::new("tests".to_owned(), LayoutState::single(tid(3))),
        ],
        active: 0,
        slots: Vec::new(),
    }
}

/// An empty arrangement takes the fallback whole, so a placed spawn
/// beside an unarranged seed creates the first group instead of failing.
#[test]
fn placement_into_an_empty_arrangement_creates_a_group() {
    let mut document = ArrangementDoc::new();
    adopt_unarranged_groups(&mut document, &ArrangementDoc::single(tid(1)));
    let mutation = LayoutMutation::SplitPreservingFocus {
        target: tid(1),
        new_pane: tid(2),
        dir: SplitDir::Vertical,
        ratio: 0.5,
    };
    apply_mutation(&mut document, &mutation).expect("placement succeeds");
    assert_eq!(document.groups.len(), 1);
    assert_eq!(document.active, 0);
    let tree = document.groups[0].state.tree.as_ref().expect("tree");
    assert_eq!(leaves(tree), vec![tid(1), tid(2)]);
}

/// A fallback group is appended only when none of its panes is arranged:
/// an arranged owner keeps its place, an unarranged one gets a new group.
#[test]
fn adopt_unarranged_groups_skips_arranged_panes() {
    let mut document = two_window_workspace();
    adopt_unarranged_groups(&mut document, &ArrangementDoc::single(tid(3)));
    assert_eq!(document.groups.len(), 2);
    adopt_unarranged_groups(&mut document, &ArrangementDoc::single(tid(9)));
    assert_eq!(document.groups.len(), 3);
    assert_eq!(document.active, 0, "an existing active group is kept");
}

// Fixed bytes from the pre-window v1 encoder, kept literal so an encoder
// change cannot weaken the old-schema refusal.
const LEGACY_V1_FIXTURE: &[u8] = &[
    163, 103, 118, 101, 114, 115, 105, 111, 110, 1, 100, 114, 111, 111, 116, 165, 100, 107, 105,
    110, 100, 101, 115, 112, 108, 105, 116, 99, 100, 105, 114, 104, 118, 101, 114, 116, 105, 99,
    97, 108, 101, 114, 97, 116, 105, 111, 249, 52, 0, 100, 108, 101, 102, 116, 162, 100, 107, 105,
    110, 100, 100, 108, 101, 97, 102, 100, 112, 97, 110, 101, 162, 100, 107, 105, 110, 100, 101,
    108, 111, 99, 97, 108, 98, 105, 100, 1, 101, 114, 105, 103, 104, 116, 162, 100, 107, 105, 110,
    100, 100, 108, 101, 97, 102, 100, 112, 97, 110, 101, 162, 100, 107, 105, 110, 100, 101, 108,
    111, 99, 97, 108, 98, 105, 100, 2, 101, 102, 111, 99, 117, 115, 162, 100, 107, 105, 110, 100,
    101, 108, 111, 99, 97, 108, 98, 105, 100, 2,
];

#[test]
fn fixed_v1_fixture_is_refused_without_implicit_rewrite() {
    assert!(matches!(
        ArrangementDoc::decode_cbor(LEGACY_V1_FIXTURE),
        Err(LayoutDecodeError::UnsupportedVersion(1))
    ));
}

#[test]
fn current_fixture_supports_split_and_swap() {
    let fixture = two_window_workspace().encode_cbor().unwrap();
    let mut workspace = ArrangementDoc::decode_cbor(&fixture).unwrap();

    apply_mutation(
        &mut workspace,
        &LayoutMutation::Split {
            target: tid(3),
            new_pane: tid(4),
            dir: SplitDir::Vertical,
            ratio: 0.3,
        },
    )
    .unwrap();
    assert_eq!(workspace.groups[1].state.focus, Some(tid(4)));
    assert_eq!(
        leaves(workspace.groups[1].state.tree.as_ref().unwrap()),
        vec![tid(3), tid(4)]
    );

    apply_mutation(
        &mut workspace,
        &LayoutMutation::Swap {
            first: tid(1),
            second: tid(4),
        },
    )
    .unwrap();
    assert_eq!(
        leaves(workspace.groups[0].state.tree.as_ref().unwrap()),
        vec![tid(4), tid(2)]
    );
    assert_eq!(
        leaves(workspace.groups[1].state.tree.as_ref().unwrap()),
        vec![tid(3), tid(1)]
    );
}

#[test]
fn headless_split_preserves_serialized_focus_and_active_window() {
    let mut workspace = two_window_workspace();
    apply_mutation(
        &mut workspace,
        &LayoutMutation::SplitPreservingFocus {
            target: tid(3),
            new_pane: tid(4),
            dir: SplitDir::Vertical,
            ratio: 0.3,
        },
    )
    .unwrap();
    assert_eq!(workspace.active, 0);
    assert_eq!(workspace.groups[0].state.focus, Some(tid(1)));
    assert_eq!(workspace.groups[1].state.focus, Some(tid(3)));
    assert_eq!(
        leaves(workspace.groups[1].state.tree.as_ref().unwrap()),
        vec![tid(3), tid(4)]
    );
}

#[test]
fn close_collapses_nested_parent_and_repairs_focus() {
    let nested = LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.5,
        left: Box::new(split(1, 2, SplitDir::Vertical, 0.4)),
        right: Box::new(LayoutNode::Leaf(tid(3))),
    };
    let mut workspace = ArrangementDoc {
        groups: vec![Group::new(
            "1".to_owned(),
            LayoutState {
                tree: Some(nested),
                focus: Some(tid(2)),
            },
        )],
        active: 0,
        slots: Vec::new(),
    };
    apply_mutation(&mut workspace, &LayoutMutation::Close { target: tid(2) }).unwrap();
    assert_eq!(
        leaves(workspace.active_group().unwrap().tree.as_ref().unwrap()),
        vec![tid(1), tid(3)]
    );
    assert_eq!(workspace.active_group().unwrap().focus, Some(tid(1)));
}

#[test]
fn move_collapses_source_and_can_remove_an_empty_window() {
    let mut workspace = two_window_workspace();
    apply_mutation(
        &mut workspace,
        &LayoutMutation::Move {
            source: tid(3),
            target: tid(2),
            dir: SplitDir::Vertical,
            ratio: 0.7,
        },
    )
    .unwrap();
    assert_eq!(workspace.groups.len(), 1);
    assert_eq!(
        leaves(workspace.groups[0].state.tree.as_ref().unwrap()),
        vec![tid(1), tid(2), tid(3)]
    );
    assert_eq!(workspace.groups[0].state.focus, Some(tid(3)));
    let LayoutNode::Split { right, .. } = workspace.groups[0].state.tree.as_ref().unwrap() else {
        panic!("expected outer split");
    };
    assert_eq!(leaves(right), vec![tid(2), tid(3)]);
}

#[test]
fn malformed_and_foreign_targets_are_rejected_without_mutation() {
    assert!(matches!(
        ArrangementDoc::decode_cbor(b"not cbor"),
        Err(LayoutDecodeError::Cbor(_))
    ));
    let mut workspace = two_window_workspace();
    let original = workspace.clone();
    let err =
        apply_mutation(&mut workspace, &LayoutMutation::Close { target: tid(99) }).unwrap_err();
    assert!(matches!(err, LayoutOpsError::ForeignTarget(id) if id == tid(99)));
    assert_eq!(workspace, original);

    let err = apply_mutation(
        &mut workspace,
        &LayoutMutation::Split {
            target: tid(1),
            new_pane: tid(2),
            dir: SplitDir::Horizontal,
            ratio: 0.5,
        },
    )
    .unwrap_err();
    assert!(matches!(err, LayoutOpsError::DuplicatePane(id) if id == tid(2)));
    assert!(matches!(
        apply_mutation(
            &mut ArrangementDoc::single(tid(1)),
            &LayoutMutation::Close { target: tid(1) }
        ),
        Err(LayoutOpsError::LastPane)
    ));

    let original = workspace.clone();
    assert!(matches!(
        apply_mutation(
            &mut workspace,
            &LayoutMutation::Move {
                source: tid(1),
                target: tid(3),
                dir: SplitDir::Horizontal,
                ratio: f32::NAN,
            }
        ),
        Err(LayoutOpsError::Layout(LayoutError::InvalidRatio(ratio))) if ratio.is_nan()
    ));
    assert_eq!(workspace, original, "a rejected move is transactional");
}

mod organization;
