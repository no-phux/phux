use phux_client::layout::{ArrangementDoc, Group, LayoutNode, LayoutState, SplitDir};
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};
use serde_json::json;

use super::*;

const GROUP: [u8; 16] = [0x11; 16];

fn snapshot() -> SessionSnapshot {
    let window = WindowId::new(10);
    SessionSnapshot::new(SessionId::new(1), window, ResourceId::new(7))
        .with_sessions(vec![SessionInfo::new(SessionId::new(1), "work")])
        .with_windows(vec![WindowInfo::new(window, SessionId::new(1), "w")])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::new(7), window, 80, 24)
                .with_title(Some("editor".to_owned())),
            ResourceInfo::new(ResourceId::new(8), window, 80, 24),
            ResourceInfo::new(ResourceId::new(9), window, 80, 24),
        ])
}

fn arranged() -> Arranged {
    let tree = LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.25,
        left: Box::new(LayoutNode::Leaf(ResourceId::new(7))),
        right: Box::new(LayoutNode::Split {
            dir: SplitDir::Vertical,
            ratio: 0.5,
            left: Box::new(LayoutNode::Leaf(ResourceId::new(8))),
            right: Box::new(LayoutNode::Leaf(ResourceId::new(7_000))),
        }),
    };
    let state = LayoutState {
        tree: Some(tree),
        focus: Some(ResourceId::new(8)),
    };
    Arranged {
        doc: ArrangementDoc::from_groups(vec![Group::with_id(GROUP, String::new(), state)]),
        revision: 4,
    }
}

fn window() -> String {
    format!("window:work/{}", "11".repeat(16))
}

#[test]
fn session_list_names_each_session() {
    assert_eq!(
        session_list(&snapshot()),
        json!({"sessions": [{"session_id": "session:work", "label": "work"}]})
    );
}

#[test]
fn view_has_rex_windows_layers_and_a_layout_tree_with_rects() {
    let snapshot = snapshot();
    let view = session_view(&snapshot, &snapshot.sessions[0], &arranged());
    assert_eq!(view["revision"], 4);
    assert_eq!(view["active_window_id"], window());
    let window_json = &view["windows"][0];
    assert_eq!(window_json["window_id"], window());
    assert_eq!(window_json["label"], "Window 11111111");
    assert_eq!(window_json["focused_block_id"], "block:8");
    let layer = &window_json["layers"][0];
    assert_eq!(layer["kind"], "tiled");
    assert_eq!(layer["blocks"][0]["label"], "editor");
    assert_eq!(layer["blocks"][1]["label"], "shell");
    // A leaf the snapshot doesn't list keeps only its id.
    assert_eq!(layer["blocks"][2], json!({"block_id": "block:7000"}));
    let root = &layer["layout"];
    assert_eq!(root["rect"], json!([0.0, 0.0, 1.0, 1.0]));
    assert_eq!(root["split"]["direction"], "horizontal");
    assert_eq!(root["split"]["ratio"], 0.25);
    assert_eq!(
        root["split"]["split_id"],
        format!("split:work/{}/p", "11".repeat(16))
    );
    assert_eq!(
        root["split"]["before"],
        json!({"block_id": "block:7", "rect": [0.0, 0.0, 0.25, 1.0]})
    );
    let after = &root["split"]["after"];
    assert_eq!(after["rect"], json!([0.25, 0.0, 0.75, 1.0]));
    assert_eq!(after["split"]["direction"], "vertical");
    assert_eq!(
        after["split"]["after"]["rect"],
        json!([0.25, 0.5, 0.75, 0.5])
    );
    assert_eq!(
        after["split"]["split_id"],
        format!("split:work/{}/p1", "11".repeat(16))
    );
}

#[test]
fn list_blocks_marks_unarranged_blocks_detached() {
    let snapshot = snapshot();
    let listed = list_blocks(&snapshot, &snapshot.sessions[0], &arranged().doc);
    let blocks = listed["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 3);
    assert_eq!(
        blocks[0],
        json!({
            "block_id": "block:7",
            "label": "editor",
            "creator_name": CREATOR,
            "flavor": FLAVOR,
            "placement": "placed",
            "window_id": window(),
        })
    );
    assert_eq!(blocks[2]["placement"], "detached");
    assert!(blocks[2].get("window_id").is_none());
}

#[test]
fn an_empty_session_has_no_windows_and_no_active_window() {
    let snapshot = snapshot();
    let view = session_view(&snapshot, &snapshot.sessions[0], &Arranged::default());
    assert_eq!(view["windows"], json!([]));
    assert!(view.get("active_window_id").is_none());
}
