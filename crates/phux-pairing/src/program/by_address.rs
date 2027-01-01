//! `pipe --quic`, `--ws` and `--ssh`: the way to a server that nobody added.

use std::process::ExitCode;

use phux_client::attach::Dial;
use phux_client_runtime::dial::NoServer;
use phux_client_runtime::target::AuthorityPin;
use phux_edge::pipe::carry_dial;
use tokio::runtime::Runtime;

use super::Secrets;
use super::words::Words;
use crate::commands::cli_runtime;
use crate::commands::native::{RemoteCredentials, plan_quic_dial, plan_ws_dial, relay_hop};

pub(super) fn pipe(mut words: Words, secrets: Secrets) -> Result<ExitCode, String> {
    let way = Way::of(&mut words, secrets)?;
    words.end()?;
    let near = phux_edge::process::near()?;
    let runtime = match cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return Ok(code),
    };
    let (name, dial) = way.plan(&runtime);
    let carried = runtime.block_on(carry_dial(&name, dial, near));
    // A name that is still looked up would hold it here.
    runtime.shutdown_background();
    if let Err(why) = carried {
        error!("phux-edge: {why}");
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

enum Way {
    Quic(String, RemoteCredentials),
    Ws(String, RemoteCredentials, Option<String>),
    Ssh(String, Dial),
}

impl Way {
    fn of(words: &mut Words, secrets: Secrets) -> Result<Self, String> {
        if let Some(destination) = words.value("--ssh")? {
            let remote_phux = words.value("--remote-phux")?;
            let no_server = if words.is("--start") {
                NoServer::Start
            } else {
                NoServer::Say
            };
            let dial = Dial::Ssh {
                destination: destination.clone(),
                remote_phux: remote_phux.unwrap_or_else(|| "phux".to_owned()),
                no_server,
                askpass: None,
            };
            return Ok(Self::Ssh(destination, dial));
        }
        let quic = words.value("--quic")?;
        let url = words.value("--ws")?;
        let server_name = words.value("--tls-server-name")?;
        let authority = words.value("--ca-fingerprint")?;
        let hop = relay_hop(quic.as_deref(), server_name.as_deref(), authority)?;
        let credentials = RemoteCredentials {
            name: None,
            token: secrets.token,
            cert_fingerprint: words.value("--cert-fingerprint")?,
            authority: hop.map_or_else(AuthorityPin::default, |hop| AuthorityPin {
                ca: hop.ca,
                route: Some(hop.route),
            }),
            identity: None,
        };
        match (quic, url) {
            (Some(target), None) => Ok(Self::Quic(target, credentials)),
            (None, Some(url)) => Ok(Self::Ws(url, credentials, server_name)),
            _ => Err("`pipe` takes one of `--quic`, `--ws` and `--ssh`".to_owned()),
        }
    }

    /// Who is called, and how, or why that can't be.
    fn plan(self, runtime: &Runtime) -> (String, Result<Dial, String>) {
        match self {
            Self::Quic(target, credentials) => {
                let plan = plan_quic_dial(runtime, &target, credentials, None);
                (
                    target,
                    plan.map(|plan| plan.dial).map_err(|no| no.to_string()),
                )
            }
            Self::Ws(url, credentials, server_name) => {
                let plan = plan_ws_dial(url.clone(), credentials, server_name);
                (url, plan.map(|plan| plan.dial).map_err(|no| no.to_string()))
            }
            Self::Ssh(destination, dial) => (destination, Ok(dial)),
        }
    }
}
