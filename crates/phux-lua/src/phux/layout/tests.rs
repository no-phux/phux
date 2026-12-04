use phux_client::layout::{LayoutNode, SplitDir};
use phux_protocol::ids::ResourceId;
use serde_json::json;

use super::*;

#[test]
fn a_nested_rex_layout_parses_to_a_spec() {
    let layout = json!({"split": {
        "direction": "vertical",
        "ratio": 0.3,
        "before": {"block": {"flavor": "com.superlogical.terminal.shell", "label": "top",
            "options": {"command": ["htop"], "cwd": "/tmp", "initial_input": "ls\r"}}},
        "after": {"split": {
            "direction": "horizontal",
            "before": {"block": {}},
            "after": {"block": {"options": {"command": "make test", "shell": "/bin/zsh"}}},
        }},
    }});
    let spec = parse(&layout).unwrap();
    let Spec::Split {
        dir,
        ratio,
        before,
        after,
    } = &spec
    else {
        panic!("{spec:?}");
    };
    assert_eq!(*dir, SplitDir::Vertical);
    assert!((ratio - 0.3).abs() < f32::EPSILON);
    assert_eq!(
        **before,
        Spec::Block(Launch {
            argv: vec!["htop".into()],
            cwd: Some("/tmp".into()),
            label: Some("top".into()),
            initial_input: Some("ls\r".into()),
        })
    );
    assert_eq!(spec.first(), before.first());
    let Spec::Split { ratio, after, .. } = &**after else {
        panic!("{after:?}");
    };
    assert!((ratio - 0.5).abs() < f32::EPSILON);
    assert_eq!(after.first().argv, ["/bin/zsh", "-c", "make test"]);
}

#[test]
fn shells_wrap_commands_and_none_runs_them_directly() {
    let launch = |options| parse_options(Some(&options)).unwrap().argv;
    assert_eq!(
        launch(json!({"command": ["echo", "it's"], "shell": "/bin/bash"})),
        ["/bin/bash", "-c", r"echo 'it'\''s'"]
    );
    assert_eq!(launch(json!({"command": ["ls"], "shell": "none"})), ["ls"]);
    assert_eq!(launch(json!({"shell": "/bin/zsh"})), ["/bin/zsh"]);
    assert!(launch(json!({})).is_empty());
}

#[test]
fn bad_layouts_are_refused() {
    for layout in [
        json!("x"),
        json!({}),
        json!({"split": {"before": {"block": {}}}}),
        json!({"split": {"ratio": 1.5, "before": {"block": {}}, "after": {"block": {}}}}),
        json!({"split": {"direction": "diagonal", "before": {"block": {}}, "after": {"block": {}}}}),
        json!({"block": {"options": {"command": [1]}}}),
    ] {
        assert_eq!(parse(&layout).unwrap_err().code, "bad_request", "{layout}");
    }
    let foreign = json!({"block": {"flavor": "com.example.browser"}});
    assert_eq!(parse(&foreign).unwrap_err().code, "unsupported");
}

fn leaf(id: u32) -> LayoutNode {
    LayoutNode::Leaf(ResourceId::new(id))
}

fn split(dir: SplitDir, ratio: f32, left: LayoutNode, right: LayoutNode) -> LayoutNode {
    LayoutNode::Split {
        dir,
        ratio,
        left: Box::new(left),
        right: Box::new(right),
    }
}

#[test]
fn set_border_moves_the_innermost_split_between_the_two_blocks() {
    let nested = split(
        SplitDir::Horizontal,
        0.5,
        leaf(1),
        split(SplitDir::Vertical, 0.5, leaf(2), leaf(3)),
    );
    let ids = |a, b| (ResourceId::new(a), ResourceId::new(b));
    let (two, three) = ids(2, 3);
    let edited = set_border(&nested, SplitDir::Vertical, (&two, &three), 0.2).unwrap();
    assert_eq!(
        edited,
        split(
            SplitDir::Horizontal,
            0.5,
            leaf(1),
            split(SplitDir::Vertical, 0.2, leaf(2), leaf(3)),
        )
    );
    let (one, three) = ids(1, 3);
    let edited = set_border(&nested, SplitDir::Horizontal, (&one, &three), 0.7).unwrap();
    assert_eq!(
        edited,
        split(
            SplitDir::Horizontal,
            0.7,
            leaf(1),
            split(SplitDir::Vertical, 0.5, leaf(2), leaf(3)),
        )
    );
    let (two, one) = ids(2, 1);
    assert_eq!(common_split(&nested, &one, &three), Some(String::new()));
    assert_eq!(common_split(&nested, &three, &two), Some("1".to_owned()));
    assert_eq!(common_split(&nested, &one, &ResourceId::new(9)), None);
    assert_eq!(common_split(&leaf(1), &one, &one), None);
    // Wrong axis, or the blocks on the wrong sides: no such border.
    assert!(set_border(&nested, SplitDir::Vertical, (&one, &three), 0.7).is_none());
    assert!(set_border(&nested, SplitDir::Horizontal, (&three, &one), 0.7).is_none());
}
