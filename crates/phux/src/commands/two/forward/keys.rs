//! `phux forward --agent`: this computer's ssh-agent, for what runs on the
//! server.

use std::process::ExitCode;
use std::sync::Arc;

use phux_client_runtime::agent_forward::{AgentRequest, AgentServing};
use phux_core::block::BlockKey;
use phux_protocol::ids::ResourceId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{
    SSH_AGENT, SSH_NEXT, SSH_REPLY, SshAsked, read_ssh_asked, ssh_replied_bytes,
};
use serde_json::json;
use tokio::sync::oneshot;

use super::super::{Done, Two};
use super::back;
use super::calls::{Calls, Failed};
use crate::commands::attach::far;
use crate::commands::forward_agent::{Served, of_this_computer};

pub(super) async fn serve(two: Two, signs_all: bool) -> Done {
    let host = far::asked();
    let Served { serving, how, host } = match of_this_computer(host, signs_all) {
        Ok(served) => served,
        Err(why) => {
            error!("{why}");
            return Ok(ExitCode::FAILURE);
        }
    };
    let socket = two.socket.clone();
    let all = async {
        let mut link = two.link;
        // Only looks up who asks.
        let mut looks = Two {
            link: back(&socket).await?,
            json: false,
            socket: socket.clone(),
        };
        outln!("Serving your ssh-agent to panes on {host}; {how}; Ctrl-C stops");
        loop {
            let (calls, over) = Calls::over(link);
            if let Failed::Refused(why) = answer_all(&calls, &mut looks, &serving, &host).await {
                error!("{why}");
                return Ok(ExitCode::FAILURE);
            }
            if let Ok(why) = over.await
                && !why.is_lost()
            {
                return Err(why.into());
            }
            warn!("lost the phux connection; panes get no agent until it is back");
            link = back(&socket).await?;
            looks.link = back(&socket).await?;
            info!("reconnected; serving again");
        }
    };
    tokio::select! {
        done = all => done,
        _ = tokio::signal::ctrl_c() => Ok(ExitCode::SUCCESS),
    }
}

/// Until the server is away, or takes no agent.
async fn answer_all(
    calls: &Calls,
    looks: &mut Two,
    serving: &Arc<AgentServing>,
    host: &str,
) -> Failed {
    loop {
        let asked = match calls.read(SSH_NEXT, &json!({})).bytes().await {
            Ok(asked) if asked.is_empty() => continue,
            Ok(asked) => asked,
            Err(why) => return why,
        };
        let Some(asked) = read_ssh_asked(&asked) else {
            return Failed::nonsense("that is no request for an ssh-agent");
        };
        let request = AgentRequest {
            id: asked.id,
            pane: pane_of(looks, &asked).await,
            message: asked.message.to_vec(),
        };
        let (calls, serving, host) = (calls.clone(), serving.clone(), host.to_owned());
        tokio::spawn(async move { answer(&calls, &serving, &host, request).await });
    }
}

async fn pane_of(looks: &mut Two, asked: &SshAsked) -> Option<ResourceId> {
    let key = BlockKey::from_bytes(asked.block?);
    let found = looks.block(&format!("^{key}")).await.ok()?;
    Some(ResourceId::local(found.alias.0))
}

async fn answer(calls: &Calls, serving: &Arc<AgentServing>, host: &str, request: AgentRequest) {
    let id = request.id;
    let (done, answered) = oneshot::channel();
    serving.handle(request, move |answer| drop(done.send(answer)));
    let Ok(answer) = answered.await else {
        return;
    };
    if let Some(key) = answer.signed_unasked {
        info!("{host}: signed with {key}");
    }
    if let Some(why) = answer.refused {
        warn!("{why}");
    }
    let args = wire::Opaque::new(SSH_AGENT, ssh_replied_bytes(id, &answer.message));
    if let Err(Failed::Refused(_)) = calls.call_with(SSH_REPLY, args).get::<()>().await {
        warn!("{host}: the server had stopped waiting for that answer");
    }
}
