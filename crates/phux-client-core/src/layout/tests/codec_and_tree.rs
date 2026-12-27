//! Tree operations.

use super::*;

#[test]
fn split_at_rejects_bad_ratio() {
    let tree = leaf(1);
    for bad in [0.0_f32, 1.0, -0.1, 1.1, f32::NAN] {
        let err = split_at(&tree, &t(1), &t(2), SplitDir::Horizontal, bad).unwrap_err();
        assert!(matches!(err, LayoutError::InvalidRatio(_)));
    }
}
