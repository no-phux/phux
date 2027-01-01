//! The first meeting with a computer that nobody added, over ssh.
//!
//! ssh authenticates and gets out of the way: `ssh -T HOST phux bootstrap`
//! starts the server there if needed and opens a listener for this attach
//! alone. Its one JSON line names the port, the fingerprint to pin, and the
//! token, delivered over authenticated ssh (not trust on first use). Then
//! `ssh -G HOST` names the address that ssh itself would connect to, and a
//! short probe tells filtered UDP from a slow host.

use std::process::{Command, ExitCode, Stdio};

use phux_client_runtime::target::AuthorityPin;
use phux_protocol::Version;

use super::enroll::{self, authority, login, ssh_hostname, ssh_program};
use super::native::{DialPlan, RemoteCredentials, plan_quic_dial};
use super::quote::shell_quote;
use crate::exit_codes::{EXIT_FAILURE, ssh_exit};

/// Set by a client that begins a session itself when its person wants one: a
/// server started for it has none.
pub const UNSEEDED_ENV: &str = "PHUX_UNSEEDED";

/// ssh's exit status when ssh itself failed (resolution, connection,
/// authentication), as opposed to the remote command.
const SSH_FAILED: i32 = 255;

/// A POSIX shell's "command not found".
const COMMAND_NOT_FOUND: i32 = 127;

/// Who is met, and how.
#[derive(Debug, Clone)]
pub struct Meeting {
    /// The ssh destination, passed to ssh verbatim.
    pub destination: String,
    /// The `phux` to run on the host.
    pub remote_phux: String,
    /// `MIN-MAX` UDP port range for the host's listener, unparsed.
    pub udp_ports: Option<String>,
    /// The workload client certificate a registered remote enrolled; `None`
    /// reads the environment, as an unregistered destination does.
    pub identity: Option<phux_dial::TlsClientIdentity>,
}

/// The way there from now on.
#[derive(Debug)]
pub enum Met {
    /// Over QUIC to the listener, and ssh is done.
    Direct {
        /// Its `HOST:PORT`.
        at: String,
        /// The dial, which has answered.
        plan: Box<DialPlan>,
        /// What to pin and to present.
        report: Report,
    },
    /// Through ssh, and why.
    OverSsh {
        /// For a person.
        why: String,
        /// UDP went unanswered a while ago, so nobody asked now. Whether it
        /// does again is for [`Meeting::looks_again`].
        is_old_news: bool,
    },
}

/// What `phux bootstrap` reported: where to dial and how to authenticate.
#[derive(Clone, PartialEq, Eq)]
pub struct Report {
    port: u16,
    /// What to pin.
    pub cert_fingerprint: String,
    /// What to present.
    pub token: String,
    protocol_version: Option<String>,
}

/// Without the token.
impl std::fmt::Debug for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Report")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// Why the bootstrap did not produce a dialable [`Report`].
enum Failure {
    /// ssh itself cannot reach the host, or there is no phux there: the
    /// `ssh -t` fallback would fail the same way, so report and stop.
    Fatal(String, u8),
    /// The host is reachable but cannot bootstrap: fall back to `ssh -t`.
    Fallback(String),
}

impl Meeting {
    /// Refuse what ssh is never started with.
    pub fn preflight(&self) -> Result<(), ExitCode> {
        if let Err(err) = phux_dial::network::ssh() {
            error!("{err}");
            return Err(ExitCode::FAILURE);
        }
        if self.destination.is_empty() || self.destination.starts_with('-') {
            error!(
                "--ssh needs an ssh destination such as me@host, got {}",
                crate::output::quoted(&self.destination)
            );
            return Err(ExitCode::from(2));
        }
        if let Some(ports) = self.udp_ports.as_deref()
            && let Err(err) = parse_port_range(ports)
        {
            error!("--udp-ports: {err}");
            return Err(ExitCode::from(2));
        }
        Ok(())
    }

    /// Meet it, on a terminal where ssh may ask. What can't go on is said, and
    /// its exit code comes back.
    pub fn meet(&self, rt: &tokio::runtime::Runtime) -> Result<Met, ExitCode> {
        // One prompt for the bootstrap, the stdio fallback and `ssh -t`.
        login(&self.destination);
        let host = ssh_hostname(&self.destination);
        if enroll::udp_unanswered(&host) {
            return Ok(Met::OverSsh {
                why: format!(
                    "UDP to {host} went unanswered on a recent attach; checking it again in the \
                     background for next time"
                ),
                is_old_news: true,
            });
        }
        let over_ssh = |why| {
            Ok(Met::OverSsh {
                why,
                is_old_news: false,
            })
        };
        info!("bootstrapping {} over ssh…", self.destination);
        let report = match bootstrap(self) {
            Ok(report) => report,
            Err(Failure::Fatal(message, code)) => {
                error!("{message}");
                return Err(ExitCode::from(code));
            }
            Err(Failure::Fallback(message)) => return over_ssh(message),
        };
        let at = authority(&host, report.port);
        match probe(rt, &at, &report, self.identity.clone()) {
            Ok(plan) => Ok(Met::Direct {
                at,
                plan: Box::new(plan),
                report,
            }),
            Err(reason) => over_ssh(format!("QUIC to {at} did not connect: {reason}")),
        }
    }

    /// While an attach rides ssh, bootstrap a listener without a prompt and
    /// probe it, so the next attach uses QUIC once UDP answers again
    /// ([`enroll::probe`] notes the outcome). Silent: the terminal is the
    /// attach's.
    pub fn looks_again(&self) {
        let Ok((output, _)) = bootstrap_once(&ssh_program(), self, true) else {
            return;
        };
        let Ok(report) = parse_report(&String::from_utf8_lossy(&output.stdout)) else {
            return;
        };
        let _ = enroll::probe(
            &authority(&ssh_hostname(&self.destination), report.port),
            &report.token,
            Some(&report.cert_fingerprint),
            &AuthorityPin::default(),
            self.identity.clone(),
        );
    }
}

/// Go to the bootstrapped listener as far as the server's welcome, within the
/// probe deadline, which only a filtered path waits out.
fn probe(
    rt: &tokio::runtime::Runtime,
    target: &str,
    report: &Report,
    identity: Option<phux_dial::TlsClientIdentity>,
) -> Result<DialPlan, String> {
    // The leaf pin arrived over ssh this second; nothing to learn.
    let authority = AuthorityPin::default();
    let credentials = RemoteCredentials {
        name: None,
        token: Some(report.token.clone()),
        cert_fingerprint: Some(report.cert_fingerprint.clone()),
        authority: authority.clone(),
        identity: identity.clone(),
    };
    let plan = plan_quic_dial(rt, target, credentials, None).map_err(|no| no.to_string())?;
    let pin = Some(&*report.cert_fingerprint);
    enroll::probe(target, &report.token, pin, &authority, identity)?;
    Ok(plan)
}

/// Run `phux bootstrap` on the host and read its report. Only stdout is
/// captured: ssh's stderr is copied through as it comes, so host-key,
/// password, and 2FA prompts reach the operator.
fn bootstrap(args: &Meeting) -> Result<Report, Failure> {
    let program = ssh_program();
    let mut retry = 0;
    let (output, stderr) = loop {
        let (output, stderr) = bootstrap_once(&program, args, false).map_err(|err| {
            Failure::Fatal(
                format!("could not run {}: {err}", program.to_string_lossy()),
                EXIT_FAILURE,
            )
        })?;
        let dropped = output.status.code() == Some(SSH_FAILED)
            && phux_client_runtime::connection::ssh_retry_login(&stderr);
        let Some(delay) =
            phux_client_runtime::connection::ssh_pre_auth_retry_delay(retry).filter(|_| dropped)
        else {
            break (output, stderr);
        };
        std::thread::sleep(delay);
        // The dropped login may have been the master's too.
        login(&args.destination);
        retry += 1;
    };

    if output.status.code() == Some(SSH_FAILED)
        && let Some(hint) =
            phux_client_runtime::connection::ssh_failure_hint(&stderr, &args.destination)
    {
        return Err(Failure::Fatal(
            format!("ssh to {} failed (see above): {hint}", args.destination),
            ssh_exit(&stderr),
        ));
    }
    match output.status.code() {
        Some(0) => {}
        Some(SSH_FAILED) => {
            return Err(Failure::Fatal(
                format!("ssh to {} failed (see above)", args.destination),
                ssh_exit(&stderr),
            ));
        }
        Some(COMMAND_NOT_FOUND) => {
            return Err(Failure::Fatal(
                format!(
                    "`{}` was not found on {}; install phux there, or name it with --remote-phux PATH",
                    args.remote_phux, args.destination
                ),
                EXIT_FAILURE,
            ));
        }
        code => {
            let status = code.map_or_else(|| "a signal".to_owned(), |code| format!("exit {code}"));
            return Err(Failure::Fallback(format!(
                "`{} bootstrap` failed on {} ({status}; see above), so it opened no listener",
                args.remote_phux, args.destination
            )));
        }
    }

    let report =
        parse_report(&String::from_utf8_lossy(&output.stdout)).map_err(Failure::Fallback)?;
    let ours = phux_protocol::v2::VERSION;
    check_protocol(ours, report.protocol_version.as_deref(), &args.destination)
        .map_err(Failure::Fallback)?;
    Ok(report)
}

/// One `phux bootstrap` run: its output, with stdout captured, and what
/// ssh printed on stderr, which was copied through as it came. `quiet`
/// never prompts and copies nothing.
fn bootstrap_once(
    program: &std::ffi::OsString,
    args: &Meeting,
    quiet: bool,
) -> std::io::Result<(std::process::Output, String)> {
    use std::io::{Read as _, Write as _};
    let mut command = Command::new(program);
    if quiet {
        command
            .args(phux_client_runtime::connection::ssh_batch_control_options())
            .args(["-o", "BatchMode=yes"]);
    } else {
        command.args(phux_client_runtime::connection::ssh_control_options());
    }
    let mut child = command
        .arg("-T")
        .arg("-o")
        .arg("ClearAllForwardings=yes")
        .arg("--")
        .arg(&args.destination)
        .arg(remote_command(&args.remote_phux, args.udp_ports.as_deref()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let tee = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut chunk = [0; 4096];
            while let Ok(count @ 1..) = pipe.read(&mut chunk) {
                if !quiet {
                    let _ = std::io::stderr().write_all(&chunk[..count]);
                }
                seen.extend_from_slice(&chunk[..count]);
            }
            String::from_utf8_lossy(&seen).into_owned()
        })
    });
    let output = child.wait_with_output()?;
    let stderr = tee.and_then(|tee| tee.join().ok()).unwrap_or_default();
    Ok((output, stderr))
}

/// The command line ssh hands the remote shell. ssh joins its arguments into
/// one string for the far end's shell, so each piece is quoted for it.
/// This client begins a session itself when its person wants one. An older one
/// does not, and says nothing, so its server still starts with a session.
fn remote_command(remote_phux: &str, udp_ports: Option<&str>) -> String {
    let mut command = format!(
        "env {}=1 {} bootstrap --client-version {}",
        UNSEEDED_ENV,
        shell_quote(remote_phux),
        shell_quote(env!("CARGO_PKG_VERSION"))
    );
    if let Some(ports) = udp_ports {
        command.push_str(" --port-range ");
        command.push_str(&shell_quote(ports));
    }
    command
}

/// Find the listener document: the last stdout line that parses as one, so
/// shell startup noise cannot hide it.
fn parse_report(stdout: &str) -> Result<Report, String> {
    let document = stdout
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .find_map(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .filter(|value| value.get("port").is_some())
        })
        .ok_or_else(|| "`phux bootstrap` printed no listener document".to_owned())?;

    let port = document["port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port != 0)
        .ok_or_else(|| {
            format!(
                "`phux bootstrap` reported an invalid port: {}",
                document["port"]
            )
        })?;
    let text = |field: &str| {
        document[field]
            .as_str()
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("`phux bootstrap` reported no {field}"))
    };
    Ok(Report {
        port,
        cert_fingerprint: text("cert_fingerprint")?,
        token: text("token")?,
        protocol_version: document["protocol_version"].as_str().map(str::to_owned),
    })
}

/// Refuse a host on another protocol major. Any minor or patch on our
/// major interoperates, older or newer. HELLO would refuse a foreign major
/// too, but only after the dial, and with less to go on.
fn check_protocol(ours: Version, theirs: Option<&str>, destination: &str) -> Result<(), String> {
    let Some(theirs) = theirs else {
        return Ok(());
    };
    let mut parts = theirs.split('.').map(str::parse::<u16>);
    let (Some(Ok(major)), Some(Ok(_))) = (parts.next(), parts.next()) else {
        return Err(format!(
            "{destination} reported an unreadable protocol version {}",
            crate::output::quoted(theirs)
        ));
    };
    if major == ours.major {
        return Ok(());
    }
    Err(format!(
        "{destination} speaks phux protocol {theirs}, this phux speaks {}; \
         protocol {major}.x and {}.x do not interoperate, so update one side",
        protocol_version(ours),
        ours.major
    ))
}

/// A protocol version as `major.minor.patch`.
#[must_use]
pub fn protocol_version(of: Version) -> String {
    format!("{}.{}.{}", of.major, of.minor, of.patch)
}

/// Parse `MIN-MAX` (or a single `PORT`) into an inclusive, nonzero range.
pub fn parse_port_range(raw: &str) -> Result<(u16, u16), String> {
    let port = |text: &str| {
        text.trim()
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| {
                format!(
                    "{text} is not a port in 1-65535",
                    text = crate::output::quoted(text)
                )
            })
    };
    // A single port is the range from it to itself.
    let (min, max) = raw.split_once('-').unwrap_or((raw, raw));
    let (min, max) = (port(min)?, port(max)?);
    if min > max {
        return Err(format!(
            "{raw} has its lower bound last",
            raw = crate::output::quoted(raw)
        ));
    }
    Ok((min, max))
}

#[cfg(test)]
mod tests {
    use phux_protocol::Version;

    use super::{check_protocol, parse_port_range, parse_report, protocol_version, remote_command};

    const DOC: &str = r#"{"schema_version":1,"transport":"quic","port":60123,"cert_fingerprint":"AB:CD","token":"00ff","protocol_version":"0.9.0"}"#;

    #[test]
    fn the_report_is_found_past_startup_noise() {
        let stdout = format!("Welcome to box\nlast login: never\n{DOC}\n\n");
        let report = parse_report(&stdout).expect("report");
        assert_eq!(report.port, 60123);
        assert_eq!(report.cert_fingerprint, "AB:CD");
        assert_eq!(report.token, "00ff");
        assert_eq!(report.protocol_version.as_deref(), Some("0.9.0"));
    }

    #[test]
    fn a_report_missing_what_the_dial_needs_is_refused() {
        assert!(parse_report("").is_err());
        assert!(parse_report("not json\n").is_err());
        assert!(parse_report(r#"{"port":0,"cert_fingerprint":"a","token":"b"}"#).is_err());
        assert!(parse_report(r#"{"port":70000,"cert_fingerprint":"a","token":"b"}"#).is_err());
        assert!(parse_report(r#"{"port":1,"token":"b"}"#).is_err());
        assert!(parse_report(r#"{"port":1,"cert_fingerprint":"a","token":""}"#).is_err());
    }

    #[test]
    fn protocol_major_must_match_and_minor_patch_may_differ() {
        for v in [(1, 9, 4), (2, 0, 1)] {
            let (major, minor, patch) = v;
            majors_match(Version {
                major,
                minor,
                patch,
            });
        }
    }

    fn majors_match(v: Version) {
        let ours = protocol_version(v);
        assert!(check_protocol(v, Some(&ours), "box").is_ok());
        assert!(
            check_protocol(v, None, "box").is_ok(),
            "an older document says nothing"
        );
        let older = format!("{}.{}.0", v.major, v.minor.saturating_sub(1));
        let newer = format!("{}.{}.4", v.major, v.minor + 1);
        assert!(
            check_protocol(v, Some(&older), "box").is_ok(),
            "older minor"
        );
        assert!(
            check_protocol(v, Some(&newer), "box").is_ok(),
            "newer minor"
        );
        let foreign = format!("{}.0.0", v.major + 1);
        let err = check_protocol(v, Some(&foreign), "box").unwrap_err();
        assert!(err.contains(&foreign) && err.contains(&ours), "{err}");
        assert!(check_protocol(v, Some("garbage"), "box").is_err());
    }

    #[test]
    fn the_remote_command_is_quoted_for_the_far_shell() {
        let command = remote_command("phux", Some("60000-61000"));
        assert!(
            command.starts_with("env PHUX_UNSEEDED=1 phux bootstrap --client-version "),
            "{command}"
        );
        assert!(command.ends_with(" --port-range 60000-61000"), "{command}");
        assert!(!remote_command("phux", None).contains("--port-range"));
    }

    #[test]
    fn port_ranges_parse_and_refuse_nonsense() {
        assert_eq!(parse_port_range("60000-61000"), Ok((60000, 61000)));
        assert_eq!(parse_port_range("60001"), Ok((60001, 60001)));
        assert_eq!(parse_port_range(" 5 - 9 "), Ok((5, 9)));
        assert!(parse_port_range("9-5").is_err());
        assert!(parse_port_range("0-5").is_err());
        assert!(parse_port_range("1-70000").is_err());
        assert!(parse_port_range("ssh").is_err());
        assert!(parse_port_range("").is_err());
    }
}
