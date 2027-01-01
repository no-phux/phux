//! The certificate that browsers trust for this machine's name in its tailnet.
//!
//! `tailscale cert` gets one from a public authority the first time, and says
//! the one it has after that; tailscaled keeps and renews it. The first time
//! puts the machine's name into public logs for good, so nobody may ask for it
//! unless the person chose it (`[browser] certificate = "tailscale"`).

use std::time::Duration;

use super::{STATUS_DEADLINE, TailnetState};
use crate::overlay::{run_tailscale_output, tailscale_cli, within};

/// A public authority has to see the name's proof first.
const ISSUE_DEADLINE: Duration = Duration::from_secs(120);

/// The most that is told of what `tailscale` said.
const SAID_MAX: usize = 300;

/// A certificate, its chain and its private key.
pub struct TailnetCertificate {
    /// The name that it is for.
    pub name: String,
    /// The PEM text of all of them. It is a secret.
    pub pem: String,
}

impl std::fmt::Debug for TailnetCertificate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TailnetCertificate")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Get the certificate for this machine's own name. It may take minutes, and
/// ends soon after `is_unwanted` says so.
///
/// # Errors
///
/// Why there is none, and what helps.
pub fn certificate(is_unwanted: &dyn Fn() -> bool) -> Result<TailnetCertificate, String> {
    let cli = tailscale_cli().ok_or("there is no Tailscale on this machine that phux may use")?;
    certificate_with(cli.as_os_str(), is_unwanted)
}

fn certificate_with(
    cli: &std::ffi::OsStr,
    is_unwanted: &dyn Fn() -> bool,
) -> Result<TailnetCertificate, String> {
    let runs = |args: &[&str], time| {
        let is_late = within(time);
        run_tailscale_output(cli, args, &|| is_late() || is_unwanted())
    };
    let silent = "Tailscale does not answer: is it running?";
    let status = runs(&["status", "--json", "--peers=false"], STATUS_DEADLINE);
    let name = own_name(&status.ok_or(silent)?.stdout)?;
    let args = ["cert", "--cert-file=-", "--key-file=-", &name];
    let made = runs(&args, ISSUE_DEADLINE)
        .ok_or("Tailscale did not get a certificate in time; phux tries again")?;
    if made.success {
        let pem = made.stdout;
        return Ok(TailnetCertificate { name, pem });
    }
    Err(refused(&made.stderr))
}

/// The name that Tailscale can get a certificate for.
fn own_name(status: &str) -> Result<String, String> {
    let status: serde_json::Value =
        serde_json::from_str(status).map_err(|_| "Tailscale does not answer: is it running?")?;
    let state = status["BackendState"].as_str().unwrap_or_default();
    if TailnetState::from_backend(state) != TailnetState::Running {
        return Err("Tailscale is not connected: run `tailscale up`".to_owned());
    }
    let name = status["CertDomains"][0].as_str().unwrap_or_default();
    // It becomes an argument of a command.
    let is_name = |c: char| c.is_ascii_alphanumeric() || "-.".contains(c);
    if name.is_empty() || name.starts_with('-') || !name.chars().all(is_name) {
        return Err(
            "HTTPS certificates are off for this tailnet: turn them on at \
             https://login.tailscale.com/admin/dns"
                .to_owned(),
        );
    }
    Ok(name.to_ascii_lowercase())
}

/// What Tailscale said, and what helps when it takes no orders from this user.
fn refused(said: &str) -> String {
    let said = said.trim();
    if said.to_ascii_lowercase().contains("access denied") {
        return "Tailscale gives its certificate only to its operator: run \
                `sudo tailscale set --operator=$USER` once"
            .to_owned();
    }
    let printable = |c: &char| !c.is_control();
    let line = said.lines().last().unwrap_or("it did not say why");
    let line: String = line.chars().filter(printable).take(SAID_MAX).collect();
    format!("Tailscale got no certificate: {line}")
}

#[cfg(all(test, unix))]
mod tests {
    use super::certificate_with;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    /// What comes of a `tailscale` that says this status, and runs this for `cert`.
    fn with(status: &str, cert: &str) -> Result<Result<(String, String), String>, std::io::Error> {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir()?;
        let cli = dir.path().join("tailscale");
        let script = format!(
            "#!/bin/sh\ncase \"$1\" in\nstatus) echo '{status}' ;;\ncert) {cert} ;;\nesac\n"
        );
        std::fs::write(&cli, script)?;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700))?;
        let made = certificate_with(cli.as_os_str(), &|| false);
        Ok(made.map(|made| (made.name, made.pem)))
    }

    const HAS: &str = r#"{"BackendState":"Running","CertDomains":["Box.tail12.ts.net"]}"#;

    #[test]
    fn it_asks_for_the_own_name_and_keeps_no_file() -> Tested {
        let made = with(HAS, "echo \"$2 $3 $4\"")??;
        let asked = "--cert-file=- --key-file=- box.tail12.ts.net\n";
        assert_eq!(made, ("box.tail12.ts.net".to_owned(), asked.to_owned()));
        Ok(())
    }

    #[test]
    fn it_says_what_helps() -> Tested {
        let asks = "echo asked; exit 0";
        let denied = "echo 'Access denied: cert access denied' >&2; exit 1";
        let odd = r#"{"BackendState":"Running","CertDomains":["--serve-demo"]}"#;
        for (status, cert, helps) in [
            (r#"{"BackendState":"Stopped"}"#, asks, "tailscale up"),
            (
                r#"{"BackendState":"Running","CertDomains":null}"#,
                asks,
                "admin/dns",
            ),
            (odd, asks, "admin/dns"),
            ("no status", asks, "is it running"),
            (HAS, denied, "--operator=$USER"),
            (HAS, "echo 'rate limited' >&2; exit 1", "rate limited"),
        ] {
            let said = with(status, cert)?.err().ok_or(helps)?;
            assert!(said.contains(helps), "{said}");
        }
        Ok(())
    }
}
