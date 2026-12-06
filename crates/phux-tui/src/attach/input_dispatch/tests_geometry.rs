//! Native resize handler: canonical document, private ratios, unchanged floors.
use super::*;

fn root_ratio(workspace: &ArrangementDoc) -> f32 {
    match workspace.active_group().unwrap().tree.as_ref().unwrap() {
        LayoutNode::Split { ratio, .. } => *ratio,
        other @ LayoutNode::Leaf(_) => panic!("expected root Split, got {other:?}"),
    }
}

#[test]
fn resize_pane_moves_ratio_or_bells() {
    let resize = |amount: i64| {
        act(
            "resize-pane",
            &[("direction", "right".into()), ("amount", amount.into())],
        )
    };
    let mut fixture = fx(two_pane_workspace());
    let before = fixture.workspace.clone();
    let effects = fixture.run(&resize(8));
    assert!(!effects.bell && effects.layout_mutated && !effects.set_metadata);
    assert_eq!(fixture.workspace, before, "canonical ratios never change");
    assert!((root_ratio(&fixture.geometry.project(&fixture.workspace)) - 0.6).abs() < 1e-4);
    for action in [bare_action("resize-pane"), resize(80)] {
        let mut workspace = two_pane_workspace();
        let effects = run(&action, &mut workspace);
        assert!(effects.bell && !effects.layout_mutated && !effects.set_metadata);
        assert!((root_ratio(&workspace) - 0.5).abs() < f32::EPSILON);
    }
}
