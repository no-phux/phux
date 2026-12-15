//! The `Mode` row of `phux status`.

/// The `Mode` row: `hub` when the server is one, and a warning when the
/// running server and its service unit disagree.
pub(super) fn mode_value(hub: Option<bool>, unit_hub: Option<bool>) -> Option<String> {
    match (hub?, unit_hub) {
        (false, Some(true)) => Some(
            "not a hub, but its service unit starts it with --hub; \
             `phux host enable <satellite>` turns the hub on now, without a restart"
                .to_owned(),
        ),
        (true, Some(false)) => Some(
            "hub, but its service unit starts it without --hub; the hub goes off at the next restart"
                .to_owned(),
        ),
        (true, _) => Some("hub".to_owned()),
        (false, _) => None,
    }
}
