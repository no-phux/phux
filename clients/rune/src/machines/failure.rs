//! A failed add in words a person can act on.

/// A failed `phux host add` for `target` as one sentence: what went wrong
/// and what to do. The CLI's own words, with its commands, go under Details.
pub(crate) fn add_failure(target: &str, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let says = |phrases: &[&str]| phrases.iter().any(|phrase| lower.contains(phrase));
    if says(&[
        "could not resolve hostname",
        "nodename nor servname",
        "name or service not known",
    ]) {
        format!(
            "Can't find {target}. Check the name, and that Tailscale is on if it's on your tailnet."
        )
    } else if says(&["connection refused"]) {
        format!(
            "{target} doesn't accept ssh. On a Mac, turn on Remote Login in System Settings > \
             General > Sharing; on Linux, start sshd."
        )
    } else if says(&["host key"]) {
        format!("{target}'s ssh identity changed since you last connected, so phux stopped.")
    } else if says(&["permission denied", "sign-in"]) {
        format!("{target} didn't accept your ssh sign-in. Check the user name and your ssh key.")
    } else if says(&["timed out", "no route to host", "network is unreachable"]) {
        format!("{target} didn't answer. Check that it's awake and on the network.")
    } else if says(&["could not install phux", "no phux on the path"]) {
        format!("Couldn't install phux on {target}.")
    } else if says(&["accepts no network connections"]) {
        format!("phux on {target} isn't accepting connections from other computers.")
    } else {
        format!("Couldn't set up {target}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_add_is_a_sentence_without_cli_words() {
        let raw = "phux: error: cannot reach field@fr-host over ssh: ssh: Could not resolve \
                   hostname fr-host: nodename nor servname provided, or not known\n\
                   hint: check that `ssh field@fr-host` works from this machine, then rerun \
                   `phux host add field@fr-host`; or register it without contacting it: \
                   `phux host add field@fr-host --ssh-only`";
        let said = add_failure("field@fr-host", raw);
        assert!(said.starts_with("Can't find field@fr-host."), "{said}");
        for engineer in ["phux:", "hint", "--ssh-only", "`"] {
            assert!(!said.contains(engineer), "{said}");
        }
        assert!(add_failure("mini", "Connection refused").contains("Remote Login"));
        assert_eq!(add_failure("mini", "boom"), "Couldn't set up mini.");
    }
}
