use super::*;

/// A store that will not load still binds, admitting nobody.
#[test]
fn a_legacy_store_still_yields_a_bindable_listener_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote-tokens");
    std::fs::write(&path, format!("# old\n{}\n", "ab".repeat(32))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let store = remote_token_store(&path, "wss");
    assert!(
        store.is_empty(),
        "a store that will not load still binds, admitting nobody"
    );
}

/// Only the default profile auto-binds (ports are host-global), and the
/// disable switch wins over everything.
#[test]
fn auto_overlay_gate_matrix() {
    for (disabled, default_profile, open) in [
        (false, true, true),
        (false, false, false),
        (true, true, false),
        (true, false, false),
    ] {
        assert_eq!(
            auto_overlay_gate_open(disabled, default_profile),
            open,
            "disabled={disabled} default_profile={default_profile}"
        );
    }
}
