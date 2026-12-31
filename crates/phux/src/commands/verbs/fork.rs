//! `phux agent fork`.
//!
//! Which command goes on with a copy of the conversation is found as on 1.x.
//! The conversation is that of the session which the agent has open there.

use phux_client::agent_session_record::AgentSessionRecord;
use phux_client::blocks::{LinkError, same};
use phux_core::block::PlaceAt;
use phux_plugin::LaunchMode;
use phux_protocol::ids::ResourceId;

use super::agent_log::session_in;
use super::launch::pane_id;
use super::open::{self, ToMake};
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes, place};
use crate::commands::SpawnSplit;
use crate::commands::agent::fork::{Placement, plan, print_forked};
use crate::commands::archive::bridge::resolve_resume_owner;

/// `phux launch` keeps its own record for another start, and nobody can read
/// that from here.
const REMEDY: &str = "fork works on agents whose hooks say which conversation they have, and \
                      whose integration declares `fork_args`; nothing was started";

pub(super) async fn run(mut server: Server, target: &str, tab: bool) -> Done {
    let found = server.block(target).await?;
    let session = same(&found.session).map_err(LinkError::from)?;
    let key = same(&found.block.block).map_err(LinkError::from)?;
    server.link.watch(session).await?;
    let gone = || Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE);
    let view = server.view()?;
    let is_detached = view.block(key).ok_or_else(gone)?.detached.is_some();
    let status = view.live_of(key).and_then(|live| live.status.as_ref());
    let directory = status.and_then(|status| status.directory.clone());
    let directory = directory.map(Into::into);
    let directory = directory.or_else(|| std::env::current_dir().ok());
    let directory = directory.unwrap_or_else(|| "/".into());
    let talks =
        session_in(view, key).and_then(|(agent, _)| Some((agent.provider, agent.native_id?)));

    let pane = ResourceId::local(found.alias.0);
    let record = talks.map(|(provider, native_id)| {
        let owner = resolve_resume_owner(&provider)?;
        AgentSessionRecord::new(&owner.plugin_id, &owner.integration_id, &native_id)
    });
    let planned = record.transpose().and_then(|record| {
        plan(&pane, record.as_ref(), |integration| {
            let config = phux_config::loader::config_path();
            phux_plugin::resolve_launch(&config, integration, &[], &directory, LaunchMode::Terminal)
                .map_err(|why| why.to_string())
        })
    });
    let (resolved, argv, record) = match planned {
        Ok(planned) => planned,
        Err(why) => {
            return Err(Refusal::new(
                codes::FORK_UNSUPPORTED,
                why,
                REMEDY,
                EXIT_USAGE,
            ));
        }
    };
    let restore = record.as_ref().map(AgentSessionRecord::encode).transpose();
    let restore = restore.map_err(|why| {
        let message = format!("could not encode agent session provenance: {why}");
        Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })?;

    let placement = match (tab, is_detached) {
        (true, _) => Placement::Tab,
        (false, true) => Placement::TabFallback,
        (false, false) => Placement::Split,
    };
    let at = match placement {
        Placement::Split => place::beside(key, SpawnSplit::Vertical, 0.5)?,
        Placement::Tab | Placement::TabFallback => PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        },
    };
    let fork = ToMake {
        argv: argv.clone(),
        cwd: Some(resolved.cwd.clone()),
        env: Vec::new(),
        restore,
        keep: false,
        notices: None,
        parent: None,
        operation: None,
        at: Ok(at),
    };
    let made = open::make_terminal(&mut server, fork).await?;
    let child = ResourceId::local(pane_id(&made)?);
    Ok(print_forked(
        &pane,
        &child,
        placement,
        &resolved,
        &argv,
        server.json,
    ))
}
