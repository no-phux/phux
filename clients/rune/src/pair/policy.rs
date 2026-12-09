//! Pairing and the machine policy an administrator set
//! (`docs/security.md#machine-policy`): why Pair a phone is off, in words.

/// Why pairing is off on this computer, in a sentence, when the machine
/// policy an administrator set locks it (`docs/security.md#machine-policy`).
pub(crate) fn locked(policy: &phux_config::machine_policy::MachinePolicy) -> Option<String> {
    policy.lock(phux_config::machine_policy::Feature::Pairing)?;
    let by = policy.managed_by().map_or_else(
        || "this computer's policy".to_owned(),
        |who| format!("{who}'s policy on this computer"),
    );
    Some(format!(
        "Pairing is turned off by {by}. Only an administrator can turn it on."
    ))
}

/// The CLI refused because the machine policy locks pairing.
pub(crate) fn policy_refused(error: &str) -> bool {
    error.contains("turned off by the machine policy")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_policy_that_locks_pairing_says_who_in_a_sentence() {
        use phux_config::machine_policy::{MachinePolicy, PolicyFile, Source, Store};
        let policy = |file: Option<PolicyFile>| MachinePolicy {
            file: Source {
                path: "/etc/phux/policy.toml".into(),
                store: file.map_or(Store::Absent, Store::Valid),
            },
            profile: None,
        };
        assert_eq!(locked(&policy(None)), None);
        let mut file = PolicyFile::default();
        file.allow_remote = false;
        assert_eq!(
            locked(&policy(Some(file.clone()))).as_deref(),
            Some(
                "Pairing is turned off by this computer's policy. Only an administrator can \
                 turn it on."
            )
        );
        file.managed_by = Some("Example IT".to_owned());
        assert!(locked(&policy(Some(file))).is_some_and(|line| {
            line.starts_with("Pairing is turned off by Example IT's policy on this computer.")
        }));
        let mut forwarding = PolicyFile::default();
        forwarding.allow_forwarding = false;
        assert_eq!(locked(&policy(Some(forwarding))), None);
    }
}
