//! `may-forward`: whether the machine policy lets `phux forward` do a thing,
//! and where a name leads that one of its ports is for.
//!
//! The command line has the sockets. It asks for each connection, as the policy
//! counts from when it is written, and it ends this when a name takes too long.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs as _};
use std::process::ExitCode;

use phux_config::machine_policy::{Feature, MachinePolicy};
use phux_protocol::forward::is_localhost_name;
use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, fails};
use crate::commands::json_err::{CliError, codes};
use crate::commands::locked::refusal;
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// What is asked about.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// Lending keys, which has no port.
    Agent,
    /// Forwarding at all.
    Ports,
    /// Somebody who connected here from there.
    From(IpAddr),
    /// What a connection that began on the server is to reach from here.
    To(String, u16),
}

impl Asked {
    fn of(mut words: Words) -> Result<Self, String> {
        if let Some(ip) = words.value("--from")? {
            words.end()?;
            let ip = ip.parse().map_err(|_| "`--from` needs an IP address")?;
            return Ok(Self::From(ip));
        }
        if words.is("--agent") {
            words.end()?;
            return Ok(Self::Agent);
        }
        if words.second().is_empty() {
            return Ok(Self::Ports);
        }
        let [host, port] = words.names("a host and a port")?;
        let port = port.parse().map_err(|_| "that is not a port")?;
        Ok(Self::To(host, port))
    }
}

pub(super) fn run(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let asked = Asked::of(words)?;
    let policy = MachinePolicy::read();
    if let Some(no) = refusal(&policy, Feature::Forwarding) {
        return Ok(fails(no.code, &no.message, &no.remedy, EXIT_USAGE));
    }
    Ok(match judged(&policy, &asked) {
        Ok(at) => answers(&json!({"at": at})),
        Err(no) => fails(no.code, &no.message, &no.remedy, EXIT_FAILURE),
    })
}

/// The addresses to try, in this order, which are none where no host was named.
fn judged(policy: &MachinePolicy, asked: &Asked) -> Result<Vec<SocketAddr>, CliError> {
    let no = |why: io::Error| CliError::new(codes::CLI_ERROR, why.to_string(), "");
    if *asked == Asked::Agent {
        return Ok(Vec::new());
    }
    policy.transport("forward", None).map_err(no)?;
    match asked {
        Asked::Agent | Asked::Ports => Ok(Vec::new()),
        Asked::From(ip) => policy
            .address(true, Some(*ip))
            .map(|()| Vec::new())
            .map_err(no),
        Asked::To(host, port) => {
            policy.hostname(host).map_err(no)?;
            let at = looked_up(host, *port)?;
            for addr in &at {
                policy.address(false, Some(addr.ip())).map_err(no)?;
            }
            Ok(at)
        }
    }
}

/// Names of this computer itself are never looked up (RFC 6761).
fn looked_up(host: &str, port: u16) -> Result<Vec<SocketAddr>, CliError> {
    if is_localhost_name(host) {
        return Ok(vec![
            (Ipv4Addr::LOCALHOST, port).into(),
            (Ipv6Addr::LOCALHOST, port).into(),
        ]);
    }
    let found: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_or_default(Iterator::collect);
    if found.is_empty() {
        let why = format!("nobody knows the name {host}");
        return Err(CliError::new(codes::CLI_ERROR, why, ""));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::{Asked, MachinePolicy, judged};

    /// What is said where the administrator wrote `rules`.
    fn says(rules: &str, asked: &Asked) -> Result<Vec<String>, String> {
        let none = |why: std::io::Error| why.to_string();
        let dir = tempfile::tempdir().map_err(none)?;
        let path = dir.path().join("policy.toml");
        std::fs::write(&path, rules).map_err(none)?;
        let owner = rustix::process::getuid().as_raw();
        let policy = MachinePolicy::read_from(&path, owner);
        judged(&policy, asked)
            .map(|at| at.iter().map(ToString::to_string).collect())
            .map_err(|no| no.message)
    }

    fn to(host: &str) -> Asked {
        Asked::To(host.to_owned(), 80)
    }

    #[test]
    fn a_policy_that_says_nothing_of_it_allows_it() {
        let rules = "allow-relay = false\n";
        for asked in [
            Asked::Agent,
            Asked::Ports,
            Asked::From([10, 0, 0, 1].into()),
        ] {
            assert_eq!(says(rules, &asked), Ok(Vec::new()), "{asked:?}");
        }
        let own = ["127.0.0.1:80", "[::1]:80"].map(str::to_owned);
        assert_eq!(says(rules, &to("db.localhost")), Ok(own.to_vec()));
        assert_eq!(says(rules, &to("::1")), Ok(vec!["[::1]:80".to_owned()]));
    }

    #[test]
    fn what_cannot_be_read_forbids_all_ports() {
        for rules in ["allow-forwarding = false\n", "allow-relay = \"maybe\"\n"] {
            for asked in [
                Asked::Ports,
                Asked::From([127, 0, 0, 1].into()),
                to("localhost"),
            ] {
                let said = says(rules, &asked);
                assert!(said.is_err_and(|why| why.contains("machine policy")));
            }
        }
    }

    /// Each rule is about its own side, and lending keys has neither.
    #[test]
    fn the_rules_of_the_network_count() {
        let far = Asked::From([10, 0, 0, 1].into());
        let rules = "[network]\ndeny-ingress = [\"10.0.0.0/8\"]\n";
        assert!(says(rules, &far).is_err_and(|why| why.contains("ingress")));
        assert!(says(rules, &to("10.0.0.1")).is_ok());
        let rules = "[network]\ndeny-egress = [\"10.0.0.0/8\"]\n";
        assert!(says(rules, &to("10.0.0.1")).is_err_and(|why| why.contains("egress")));
        assert!(says(rules, &far).is_ok());
        let rules = "[network]\ndeny-hosts = [\"db.localhost\"]\n";
        assert!(says(rules, &to("db.localhost")).is_err_and(|why| why.contains("hosts")));
        assert!(says(rules, &to("localhost")).is_ok());
        let rules = "[network]\ndeny-transports = [\"forward\"]\n";
        assert!(says(rules, &Asked::Ports).is_err_and(|why| why.contains("transports")));
        assert!(says(rules, &Asked::Agent).is_ok());
    }
}
