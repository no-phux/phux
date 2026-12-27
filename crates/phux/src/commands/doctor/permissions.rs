//! macOS only: which program the live server runs from, against the
//! `phux Server` bundle, and the privacy grants it holds (`PRIVACY_STATUS`).

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::doctor::Status;

    #[test]
    fn a_server_outside_the_bundle_is_flagged() {
        let root = Path::new("/Users/u/Library/Application Support/sh.phux/Server");
        let current = server_bundle::current_executable(root);
        let inside = serde_json::json!({"executable": current});
        assert_eq!(bundle_check(&inside, Some(root)).status, Status::Pass);
        let outside = serde_json::json!({"executable": "/Users/u/.local/bin/phux"});
        assert_eq!(bundle_check(&outside, Some(root)).status, Status::Warn);
        assert_eq!(bundle_check(&outside, None).status, Status::Pass);
    }

    #[test]
    fn the_permissions_line_names_every_status() {
        let report = serde_json::json!({
            "responsible_path": "/Applications/Ghostty.app",
            "permissions": [
                {"service": "full_disk_access", "status": "granted"},
                {"service": "screen_recording", "status": "denied"},
                {"service": "accessibility", "status": "unknown"},
            ],
        });
        let check = permissions_check(&report);
        assert_eq!(
            check.detail,
            "Full Disk Access granted, Screen Recording denied, Accessibility unknown \
             (charged to /Applications/Ghostty.app)"
        );
        assert_eq!(check.status, Status::Warn, "a denied grant is not a pass");
        assert_eq!(
            check.hint.as_deref(),
            Some(
                "grant Screen Recording with `phux server permissions --open screen-recording`\n\
                 grant Accessibility with `phux server permissions --open accessibility`"
            )
        );
    }

    /// macOS keeps a process's answers for its lifetime: a grant given
    /// while the server runs still fails in its panes, so doctor says so.
    #[test]
    fn a_grant_given_after_the_server_started_warns() {
        let report = serde_json::json!({
            "permissions": [
                {"service": "full_disk_access", "status": "denied", "at_start": "denied"},
                {"service": "screen_recording", "status": "granted", "at_start": "denied"},
                {"service": "accessibility", "status": "granted", "at_start": "granted"},
            ],
        });
        let check = permissions_check(&report);
        assert_eq!(check.status, Status::Warn);
        assert_eq!(
            check.detail,
            "Full Disk Access denied, Screen Recording granted, Accessibility granted; \
             Screen Recording granted after the server started"
        );
        let hint = check.hint.unwrap_or_default();
        assert!(hint.contains("`phux server restart`"), "{hint}");
        assert!(hint.contains("--open full-disk-access"), "{hint}");

        let at_start_unknown = serde_json::json!({
            "permissions": [{"service": "screen_recording", "status": "granted"}],
        });
        assert_eq!(
            permissions_check(&at_start_unknown).status,
            Status::Pass,
            "a server that predates at_start is not flagged"
        );
    }

    #[test]
    fn grants_not_yet_asked_for_pass() {
        let report = serde_json::json!({
            "permissions": [
                {"service": "full_disk_access", "status": "granted"},
                {"service": "accessibility", "status": "not_determined"},
            ],
        });
        let check = permissions_check(&report);
        assert_eq!(check.status, Status::Pass);
        assert_eq!(
            check.detail,
            "Full Disk Access granted, Accessibility not determined"
        );
        assert_eq!(
            check.hint.as_deref(),
            Some("grant Accessibility with `phux server permissions --open accessibility`"),
            "a grant not asked for yet still names the command that asks"
        );
        let all_granted = serde_json::json!({
            "permissions": [{"service": "full_disk_access", "status": "granted"}],
        });
        assert_eq!(permissions_check(&all_granted).hint, None);
    }
}
