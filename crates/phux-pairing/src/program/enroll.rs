//! `enroll NAME --ssh DESTINATION` and `enroll-link NAME`: everything that a
//! computer is added with, except its entry.

use std::process::ExitCode;

use serde_json::{Value, json};

use super::words::Words;
use super::{Narrator, Secrets, answers, fails, refuses};
use crate::commands::enroll::{
    self, CertificateStatus, EnrollOutcome, EnrollRequest, FarHost, ServicePolicy,
};
use crate::commands::host::{
    EnrollmentReport, HostRole, PreviousEnrollment, Ready, Route, add_failure_error,
    hardware_key_ready, pin, previous_enrollment, provisioned_phux, ready_in,
};
use crate::commands::json_err::{CliError, codes};
use crate::commands::remote::{NewRemote, validate_name};
use crate::commands::remote_target::{RemoteTarget, enroll_from_code};
use crate::commands::satellite::registry_name;
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// What `phux host add` says about it.
struct Asked {
    name: String,
    ssh_host: String,
    role: HostRole,
    remote_phux: String,
    endpoint: Option<String>,
    quic_port: Option<u16>,
    service: ServicePolicy,
    is_to_install: bool,
    accepts_new_host_key: bool,
    hardware_key: bool,
}

impl Asked {
    fn of(mut words: Words) -> Result<(Self, Narrator), String> {
        let is_quiet = words.is("--quiet");
        let mut asked = Self {
            ssh_host: words.needs("--ssh")?,
            role: match words.value("--role")?.as_deref() {
                None | Some("remote") => HostRole::Remote,
                Some("satellite") => HostRole::Satellite,
                Some(_) => return Err("`--role` is `remote` or `satellite`".to_owned()),
            },
            remote_phux: words
                .value("--remote-phux")?
                .unwrap_or_else(|| "phux".to_owned()),
            endpoint: words.value("--endpoint")?,
            quic_port: words.number("--quic-port")?,
            service: ServicePolicy::of(words.is("--no-service")),
            is_to_install: words.is("--install"),
            accepts_new_host_key: words.is("--accept-new-host-key"),
            hardware_key: words.is("--hardware-key"),
            name: words.one("the name of a computer")?,
        };
        // Names become files, before anybody looks at an entry.
        asked.name = match asked.role {
            HostRole::Remote => validate_name(&asked.name)?,
            HostRole::Satellite => registry_name(&asked.name)?,
        };
        if asked.ssh_host.starts_with('-') {
            return Err("`--ssh` needs a computer".to_owned());
        }
        if asked.hardware_key && asked.role == HostRole::Satellite {
            return Err("`--hardware-key` is for a remote: a satellite gets no key".to_owned());
        }
        let narrator = Narrator::new(&asked.name, is_quiet);
        Ok((asked, narrator))
    }
}

pub(super) fn over_ssh(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let (asked, mut narrator) = Asked::of(words)?;
    Ok(match enrolled(&asked, &mut narrator) {
        Ok(answer) => answers(&answer),
        Err((why, exit)) => refuses(&why, exit),
    })
}

fn enrolled(asked: &Asked, narrator: &mut Narrator) -> Result<Value, (CliError, u8)> {
    let (name, ssh_host) = (asked.name.as_str(), asked.ssh_host.as_str());
    hardware_key_ready(asked.hardware_key).map_err(|why| (why, EXIT_FAILURE))?;
    if asked.accepts_new_host_key {
        enroll::accept_new_host_keys();
    }
    // One prompt for every ssh run the enrollment makes.
    enroll::login(ssh_host);
    let phux = (asked.remote_phux.as_str(), asked.is_to_install);
    let phux = provisioned_phux(name, ssh_host, asked.role, phux, &mut |event| {
        narrator.says(event);
    })?;
    let PreviousEnrollment {
        token,
        fingerprint,
        identity,
        held,
    } = previous_enrollment(name, asked.role);
    let state = phux_config::instance::state_dir();
    let remotes = state.join("remotes");
    let workload = held.replacement(&remotes, name, asked.hardware_key);
    let req = EnrollRequest {
        ssh_host,
        remote_phux: &phux,
        endpoint_override: asked.endpoint.as_deref(),
        quic_port: asked.quic_port,
        service: asked.service,
        previous_token: token.as_deref(),
        previous_fingerprint: fingerprint.as_deref(),
        previous_identity: identity.as_ref(),
        workload: (asked.role == HostRole::Remote).then_some(workload),
    };
    let outcome =
        enroll::enroll_over_ssh(&req, &mut |event| narrator.says(&event)).map_err(|why| {
            (
                add_failure_error(ssh_host, asked.role, &why),
                why.exit_code(),
            )
        })?;
    let route = Route {
        endpoint: &outcome.endpoint,
        pairing: Some(&outcome.report),
        direct: outcome.direct.as_deref(),
        identity: outcome.identity.as_ref(),
        remote_phux: Some(&phux),
    };
    let ready = ready_in(&state, asked.role, name, &route, None, Some(ssh_host));
    let ready = ready.map_err(|why| {
        // Nothing is going to name the new key.
        if let Some(workload) = &req.workload {
            let far = FarHost {
                ssh_host,
                remote_phux: &phux,
            };
            let fresh = outcome.identity.as_ref();
            enroll::settle_identity(&far, fresh, false, &held, workload, &mut |event| {
                narrator.says(&event);
            });
        }
        (why, EXIT_FAILURE)
    })?;
    Ok(answer(asked, &outcome, &phux, ready, &narrator.warnings))
}

fn answer(
    asked: &Asked,
    outcome: &EnrollOutcome,
    remote_phux: &str,
    ready: Ready,
    warnings: &[String],
) -> Value {
    let mut answer = match ready {
        Ready::Remote(new) => {
            pin(&new, Some(&outcome.report));
            let status = match &outcome.certificate {
                // Nothing that is dialed shows it.
                CertificateStatus::Kept if new.client_cert.is_none() => CertificateStatus::Skipped,
                status => status.clone(),
            };
            of_a_remote(&new, status)
        }
        Ready::Satellite(new) => json!({
            "name": new.name(),
            "endpoint": outcome.endpoint,
            "token_file": new.token_file(),
            "cert_fingerprint": new.cert_fingerprint(),
        }),
    };
    answer["ca_fingerprint"] = json!(outcome.report.ca_fingerprint);
    answer["remote_phux"] = json!(remote_phux);
    answer["ssh"] = json!(asked.ssh_host);
    answer["supervision"] = json!(
        outcome
            .supervision
            .as_ref()
            .map(enroll::Supervision::describe)
    );
    answer["tried"] = json!(outcome.tried);
    answer["quic_port"] = json!(outcome.quic_port);
    answer["warnings"] = json!(warnings);
    answer
}

/// What is in the entry of a computer, and its key.
fn of_a_remote(new: &NewRemote, status: CertificateStatus) -> Value {
    let certificate = EnrollmentReport::new(status).to_json(new.client_cert.as_deref());
    json!({
        "name": new.name,
        "endpoint": new.endpoint,
        "direct": new.direct,
        "token_file": new.token_file,
        "cert_fingerprint": new.cert_fingerprint,
        "tls_server_name": new.tls_server_name,
        "client_cert": new.client_cert,
        "client_key": new.client_key,
        "certificate": {
            "status": certificate["status"],
            "error": certificate["error"],
            "credential_id": certificate["credential_id"],
            "expires_at": certificate["expires_at"],
        },
    })
}

/// The link is on descriptor 3.
pub(super) fn with_a_link(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let link = phux_edge::process::handed()?;
    let hardware_key = words.is("--hardware-key");
    words.is("--quiet");
    let name = words.one("the name of a computer")?;
    let target = RemoteTarget::parse_labeled(&name, "host add")?;
    if let Err(why) = hardware_key_ready(hardware_key) {
        return Ok(refuses(&why, EXIT_FAILURE));
    }
    if let Err(why) = phux_client_runtime::pairing::parse_connect_link(&link) {
        return Ok(no_link(&format!("--code: {why}"), EXIT_USAGE));
    }
    let linked = match enroll_from_code(&target, &link, hardware_key) {
        Ok(linked) => linked,
        Err(why) => return Ok(no_link(&why, EXIT_FAILURE)),
    };
    linked.pin();
    let mut answer = of_a_remote(&linked.new, linked.status.clone());
    answer["ca_fingerprint"] = json!(linked.ca_fingerprint());
    answer["warnings"] = json!([]);
    Ok(answers(&answer))
}

fn no_link(why: &str, exit: u8) -> ExitCode {
    let hint = "mint a new link with `phux pair` on that machine (`--relay-route ROUTE` for a \
                relay), then run `phux host add NAME --code LINK` again";
    fails(codes::REGISTRY, why, hint, exit)
}
