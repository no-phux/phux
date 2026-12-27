//! The document reader and target checks.
use super::*;
use phux_protocol::caps::BootstrapStreamProfile;
use phux_protocol::ids::{BootstrapId, StreamId};

#[test]
fn invalid_target_labels_are_refused_before_spawn() {
    let check = |target: &str| super::validate_target(super::Kind::Tree, target);
    assert!(check("").is_err());
    assert!(check(&"x".repeat(121)).is_err());
    assert!(check(&"雪".repeat(41)).is_err());
    assert!(check(&"雪".repeat(40)).is_ok());
    assert!(super::validate_target(super::Kind::Document, "markdown").is_err());
}

#[test]
fn an_old_server_is_told_apart_by_the_kind_it_lacks() {
    let surface = TreeError::Unsupported(Some(Kind::Surface)).to_string();
    assert!(surface.contains("PIXEL_SURFACE"), "{surface}");
    let tree = TreeError::Unsupported(Some(Kind::Tree)).to_string();
    assert!(tree.contains("ACCESSIBILITY_TREE"), "{tree}");
    assert!(
        TreeError::Unsupported(None)
            .to_string()
            .contains("PIXEL_SURFACE")
    );
}

#[test]
fn a_document_the_server_would_drop_the_connection_over_is_refused_here() {
    assert!(super::check_publish_size(1).is_ok());
    assert!(super::check_publish_size(MAX_PUBLISH_BYTES).is_ok());
    assert!(matches!(
        super::check_publish_size(MAX_PUBLISH_BYTES + 1),
        Err(TreeError::Invalid(_))
    ));
    assert!(super::check_publish_size(0).is_err());
}
