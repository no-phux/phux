//! Where others can come in, of what the person asks for and the administrator
//! of this machine leaves.

use phux_config::machine_policy::MachinePolicy;

use crate::runtime::ServerEnv;
use crate::runtime::listeners::listening::Listen;
use crate::transport::iroh::{IrohListen, relay_urls};

mod machine_policy;
pub use machine_policy::uplink_source;

/// From the person's config, the process's environment, and what was given at
/// the start: two addresses, and one relay of those in the config. A server that
/// `resumes` lets go of what can't be read.
///
/// # Errors
///
/// A relay in the config is no address.
pub fn listens(
    policy: &MachinePolicy,
    theirs: &mut phux_config::Config,
    asked: [Option<std::net::SocketAddr>; 2],
    connect: Option<String>,
    resumes: bool,
) -> Result<Listen, String> {
    let ([ws, quic], relay) = machine_policy::apply(policy, theirs, asked, connect);
    let mut env = ServerEnv::from_process();
    machine_policy::apply_env(policy, &mut env);
    env.ws_addr = ws.or(env.ws_addr);
    env.quic_addr = quic.or(env.quic_addr);
    env.browser = theirs.browser.clone();
    let relays = match relay_urls(&theirs.iroh.relays) {
        Ok(relays) => theirs.iroh.enabled.then_some(relays),
        // What runs in it is worth more than one way to it.
        Err(why) if resumes => {
            tracing::error!("nobody comes in over iroh until the config is mended: {why}");
            None
        }
        Err(why) => return Err(why),
    };
    Ok(Listen {
        policy: theirs.policy,
        env,
        connectors: select_connectors(std::mem::take(&mut theirs.connector), relay.as_deref()),
        iroh: relays.map(|relays| IrohListen {
            relays,
            ..IrohListen::public()
        }),
    })
}

/// Those of the config, or the one that was given alone.
#[must_use]
pub fn select_connectors(
    configured: Vec<phux_config::ConnectorConfigEntry>,
    connect: Option<&str>,
) -> Vec<phux_config::ConnectorConfigEntry> {
    match connect {
        Some(relay) => vec![
            configured
                .into_iter()
                .find(|entry| entry.relay == relay)
                .unwrap_or_else(|| phux_config::ConnectorConfigEntry {
                    relay: relay.to_owned(),
                    token_file: None,
                    cert_fingerprint: None,
                }),
        ],
        None => configured,
    }
}

/// Where the work store of this computer is, which keeps mail and claims.
#[must_use]
pub fn work_endpoint() -> phux_work::Endpoint {
    phux_work::Endpoint::new(
        &phux_config::instance::state_dir(),
        &phux_config::instance::runtime_dir(),
    )
}

/// The client of that store. When nobody keeps it, this starts `phux` at
/// `program` to do so.
#[must_use]
pub fn work_store(program: std::path::PathBuf) -> phux_work::Client {
    let endpoint = work_endpoint();
    let log = endpoint.store.parent().map(|dir| dir.join("keeper.log"));
    let args = vec!["keeper".into()];
    let launcher = phux_work::Launcher { program, args, log };
    phux_work::Client::new(endpoint, Some(launcher))
}
