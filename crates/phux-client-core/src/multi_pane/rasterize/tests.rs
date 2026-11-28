use std::collections::HashSet;

use phux_protocol::ResourceId;

use crate::layout::{LayoutNode, LayoutState, Rect, SplitDir};
use crate::multi_pane::{PaneLayout, compute_layout_in};

fn split(dir: SplitDir, ratio: f32, left: LayoutNode, right: LayoutNode) -> LayoutNode {
    LayoutNode::Split {
        dir,
        ratio,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn nested_layout(dir: SplitDir, inner_dir: SplitDir, ratio: f32, inner_first: bool) -> LayoutState {
    let leaf = |id| LayoutNode::Leaf(ResourceId::local(id));
    let inner = split(inner_dir, 0.5, leaf(1), leaf(2));
    let (left, right) = if inner_first {
        (inner, leaf(3))
    } else {
        (leaf(3), inner)
    };
    LayoutState {
        tree: Some(split(dir, ratio, left, right)),
        focus: None,
    }
}

fn assert_content_partition(layout: PaneLayout, content: Rect) {
    let cols = content.x..content.x + content.w;
    let rows = content.y..content.y + content.h;
    let mut covered = HashSet::new();
    for cell in layout.dividers {
        let (x, y) = (cell.x, cell.y);
        assert!(
            cols.contains(&x) && rows.contains(&y),
            "divider ({x}, {y}) outside content {content:?}"
        );
        assert!(covered.insert((x, y)));
    }

    let mut hits = HashSet::new();
    for pos in layout.divider_hits.into_iter().flat_map(|hit| hit.cells) {
        assert!(hits.insert(pos), "multiple splits claim divider {pos:?}");
    }
    assert_eq!(
        hits, covered,
        "hit cells must match the inset divider cells"
    );

    for rect in layout.rects.values() {
        for y in rect.y..rect.y + rect.h {
            for x in rect.x..rect.x + rect.w {
                assert!(cols.contains(&x) && rows.contains(&y));
                assert!(covered.insert((x, y)), "overlap at ({x}, {y})");
            }
        }
    }
    assert_eq!(
        covered.len(),
        usize::from(content.w) * usize::from(content.h)
    );
}

#[test]
fn squeezed_cross_splits_tile_only_inset_content_with_unique_hits() {
    use SplitDir::{Horizontal, Vertical};

    // Either child can be squeezed to zero across the inner divider. Put
    // chrome on all four sides so an end coordinate can still be in-view.
    for (dir, inner_dir) in [(Horizontal, Vertical), (Vertical, Horizontal)] {
        for ratio in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for inner_first in [false, true] {
                let state = nested_layout(dir, inner_dir, ratio, inner_first);
                for (w, h) in (0..=5).flat_map(|w| (0..=5).map(move |h| (w, h))) {
                    let content = Rect { x: 2, y: 1, w, h };
                    let viewport = (content.x + w + 1, content.y + h + 1);
                    assert_content_partition(compute_layout_in(&state, content, viewport), content);
                }
            }
        }
    }
}
