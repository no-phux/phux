//! `phux forward -L`: listen here, carry each connection to a port on the
//! server's loopback (`docs/ssh.md#forwarding-a-port`) through the shared
//! [`LocalForwards`], which also tells the server about each listener so
//! `phux forward ls` shows it. `phux forward @N` forwards a pane's ports the
//! same way. `-R` is in [`super::forward_remote`], and one run serves `-L`,
//! `@N` and `-R` together until Ctrl-C or until another client closes every
//! listener it holds. `phux forward --agent` is in [`super::forward_agent`];
//! `ls` and `close` are in [`super::forward_list`].
use std::process::ExitCode;

use super::forward_pane::PaneForward;

/// One `-L` (or `-R`) argument: where to listen and what to reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::commands) struct Spec {
    pub(super) bind: String,
    pub(super) local_port: u16,
    pub(super) host: String,
    pub(super) port: u16,
    /// The user spelled the target as a Unix socket's path (`host` is the
    /// path, `port` 0). Only this decides that a socket is dialed.
    pub(super) unix: bool,
}

const USAGE: &str = "expected PORT, [BIND_ADDR:]LOCAL_PORT:REMOTE_HOST:REMOTE_PORT, or [BIND_ADDR:]LOCAL_PORT:/SOCKET";

/// Parse `[bind_addr:]local_port:remote_host:remote_port`, with an IPv6
/// address in brackets as ssh spells it, a lone `port`, which is
/// `port:localhost:port`, or `[bind_addr:]local_port:/path`, a Unix socket
/// target (its `host` is the path and its `port` 0, as the registry spells
/// it).
pub(super) fn parse(spec: &str) -> Result<Spec, String> {
    if let Some(at) = spec.find(":/") {
        return parse_unix(&spec[..at], &spec[at + 1..]);
    }
    let parts = split(spec)?;
    let (bind, local_port, host, remote_port) = match parts[..] {
        [both] => ("127.0.0.1", both, "localhost", both),
        [local, host, remote] => ("127.0.0.1", local, host, remote),
        [bind, local, host, remote] => (bind, local, host, remote),
        _ => return Err(USAGE.to_owned()),
    };
    if bind.is_empty() || host.is_empty() {
        return Err(USAGE.to_owned());
    }
    Ok(Spec {
        bind: bind.to_owned(),
        local_port: port(local_port)?,
        host: host.to_owned(),
        port: port(remote_port)?,
        unix: false,
    })
}

/// `[bind_addr:]local_port` and a Unix socket's absolute `path`.
fn parse_unix(head: &str, path: &str) -> Result<Spec, String> {
    let parts = split(head)?;
    let (bind, local_port) = match parts[..] {
        [local] => ("127.0.0.1", local),
        [bind, local] if !bind.is_empty() => (bind, local),
        _ => return Err(USAGE.to_owned()),
    };
    Ok(Spec {
        bind: bind.to_owned(),
        local_port: port(local_port)?,
        host: path.to_owned(),
        port: 0,
        unix: true,
    })
}

fn port(text: &str) -> Result<u16, String> {
    text.parse::<u16>().map_err(|_| {
        format!(
            "{text} is not a port; {USAGE}",
            text = crate::output::quoted(text)
        )
    })
}

/// `spec`'s `:`-separated parts, an IPv6 address in brackets as one.
fn split(spec: &str) -> Result<Vec<&str>, String> {
    let mut parts = Vec::new();
    let mut rest = spec;
    while !rest.is_empty() {
        let (part, tail) = match rest.strip_prefix('[') {
            Some(bracketed) => {
                let (addr, tail) = bracketed.split_once(']').ok_or(USAGE)?;
                (addr, tail)
            }
            None => rest.split_at(rest.find(':').unwrap_or(rest.len())),
        };
        parts.push(part);
        rest = match tail.strip_prefix(':') {
            Some(next) if !next.is_empty() => next,
            None if tail.is_empty() => "",
            _ => return Err(USAGE.to_owned()),
        };
    }
    Ok(parts)
}

/// What one run forwards, parsed before anything is dialed.
pub(in crate::commands) struct Plan {
    pub(in crate::commands) local: Vec<Spec>,
    pub(in crate::commands) reverse: Vec<Spec>,
    pub(in crate::commands) pane: Option<PaneForward>,
    /// The ports the pane listens on, once read.
    pub(in crate::commands) pane_ports: Vec<u16>,
}

impl Plan {
    pub(in crate::commands) fn parse(
        args: &crate::commands::ForwardArgs,
    ) -> Result<Self, ExitCode> {
        let usage = |flag: &str, raw: &str, err: String| {
            error!("{flag} {raw}: {err}");
            ExitCode::from(2)
        };
        let local = args
            .local
            .iter()
            .map(|raw| parse(raw).map_err(|err| usage("-L", raw, err)))
            .collect::<Result<_, _>>()?;
        let reverse = args
            .reverse
            .iter()
            .map(|raw| {
                parse(raw)
                    .and_then(|spec| super::forward_remote::check(&spec).map(|()| spec))
                    .map_err(|err| usage("-R", raw, err))
            })
            .collect::<Result<_, _>>()?;
        let pane = args
            .pane
            .as_deref()
            .map(|raw| PaneForward::parse(raw).map_err(|err| usage("forward", raw, err)))
            .transpose()?;
        Ok(Self {
            local,
            reverse,
            pane,
            pane_ports: Vec::new(),
        })
    }

    pub(in crate::commands) const fn forwards_anything(&self) -> bool {
        !self.local.is_empty() || !self.reverse.is_empty() || self.pane.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{Spec, parse};

    fn spec(bind: &str, local_port: u16, host: &str, port: u16) -> Spec {
        Spec {
            bind: bind.to_owned(),
            local_port,
            host: host.to_owned(),
            port,
            unix: host.starts_with('/'),
        }
    }

    #[test]
    fn a_forward_names_a_local_port_and_a_remote_host_and_port() {
        assert_eq!(
            parse("3000:localhost:8080"),
            Ok(spec("127.0.0.1", 3000, "localhost", 8080))
        );
        assert_eq!(
            parse("0.0.0.0:3000:127.0.0.1:80"),
            Ok(spec("0.0.0.0", 3000, "127.0.0.1", 80))
        );
        assert_eq!(parse("0:[::1]:80"), Ok(spec("127.0.0.1", 0, "::1", 80)));
        assert_eq!(
            parse("[::1]:3000:db.internal:5432"),
            Ok(spec("::1", 3000, "db.internal", 5432))
        );
        assert_eq!(
            parse("5173"),
            Ok(spec("127.0.0.1", 5173, "localhost", 5173))
        );
        // A Unix socket target: its path, colons and all, and port 0.
        assert_eq!(
            parse("8080:/run/app.sock"),
            Ok(spec("127.0.0.1", 8080, "/run/app.sock", 0))
        );
        assert_eq!(
            parse("[::1]:8080:/tmp/a:b.sock"),
            Ok(spec("::1", 8080, "/tmp/a:b.sock", 0))
        );
        for bad in [
            "",
            "x",
            "65536",
            "[::1]",
            "3000:localhost",
            "3000:localhost:",
            "3000::80",
            "x:localhost:80",
            "3000:localhost:65536",
            "a:b:3000:localhost:80",
            "[::1:3000:localhost:80",
            "[::1]3000:localhost:80",
            ":3000:localhost:80",
            ":/run/app.sock",
            "x:/run/app.sock",
            "a:b:8080:/run/app.sock",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} parsed");
        }
    }
}
