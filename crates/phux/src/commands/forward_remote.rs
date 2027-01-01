//! `phux forward -R`: the server listens on its loopback and each
//! connection there reaches a port on this machine, like `ssh -R`
//! (`docs/ssh.md#forwarding-a-port`), through the client runtime's
//! [`ReverseForwards`]. After a reconnect it listens on the same ports
//! again, except the ones another client closed; one the server can no
//! longer take is dropped with a warning and the rest keep serving.

use super::forward::Spec;

/// The server addresses `-R` may listen on: its loopback, nothing else.
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

/// Check one parsed `-R`: the bind address is the server's loopback, and a
/// Unix socket target is one this platform can dial.
pub(super) fn check(spec: &Spec) -> Result<(), String> {
    if !LOOPBACK.contains(&spec.bind.as_str()) {
        return Err(format!(
            "the server listens only on its loopback (localhost, 127.0.0.1, or [::1]), not {}",
            spec.bind
        ));
    }
    if spec.unix && cfg!(not(unix)) {
        return Err(format!(
            "{} is a Unix socket, which this platform cannot reach",
            spec.host
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Spec, check};

    fn spec(bind: &str) -> Spec {
        Spec {
            bind: bind.to_owned(),
            local_port: 8080,
            host: "localhost".to_owned(),
            port: 3000,
            unix: false,
        }
    }

    #[test]
    fn a_reverse_forward_binds_only_the_servers_loopback() {
        for bind in ["localhost", "127.0.0.1", "::1"] {
            assert_eq!(check(&spec(bind)), Ok(()), "{bind}");
        }
        for bind in ["0.0.0.0", "::", "example.com", "10.0.0.5"] {
            assert!(check(&spec(bind)).is_err(), "{bind}");
        }
    }
}
