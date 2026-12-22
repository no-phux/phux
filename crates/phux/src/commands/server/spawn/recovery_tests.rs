#[cfg(test)]
mod tests {
    use std::path::Path;

    use phux_client::attach::AttachError;

    use super::skew_handover_lines;
    use crate::commands::upgrade::UpgradeAck;

    /// Attaching to a server of another version says which side to update, and
    /// never claims to go on or to upgrade it.
    #[test]
    fn a_server_of_another_version_names_the_side_to_update() {
        for (requires, says) in [
            ("2.x; update phux there", "this phux is older than the server"),
            ("0.9.x; update the phux server", "is older than this phux"),
        ] {
            let message = format!("client offered 1.4.0, server requires {requires}");
            let refused = Err(AttachError::IncompatibleProtocol(message));
            let socket = Path::new("/tmp/other.sock");
            let text = skew_handover_lines("a", "b", &refused, socket, Some(4242)).join("\n");
            assert!(text.contains(says), "{text}");
            for forbidden in ["in place", "continuing on", "kill", "stop", "stale", "remove"] {
                assert!(!text.contains(forbidden), "{forbidden} in {text}");
            }
        }
    }

    /// An accepted handover is the only in-place line; a compatible
    /// refusal keeps continuing on the running version.
    #[test]
    fn only_an_accepted_handover_upgrades_in_place() {
        let refused = UpgradeAck::Refused("agent sessions are open".to_owned());
        for (ack, says, never) in [
            (
                UpgradeAck::Upgrading,
                "upgrading it in place",
                "continuing on",
            ),
            (refused, "continuing on 0.14.0", "upgrading it in place"),
        ] {
            let text =
                skew_handover_lines("0.14.0", "0.15.0", &Ok(ack), Path::new("/tmp/s.sock"), None)
                    .join("\n");
            assert!(text.contains(says), "{text}");
            assert!(!text.contains(never), "{text}");
            assert!(!text.contains("pkill"), "{text}");
        }
    }
}
