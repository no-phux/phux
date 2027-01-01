//! The server, and who is connected to it.

use serde_json::{Map, Value, json};

use super::line::{Line, core, find, sessions};
use crate::host::{ApiError, Args};
use crate::rex::args;

pub(super) fn client_id(client: u32) -> String {
    format!("client:{client}")
}

pub(super) async fn status(line: &mut Line) -> Result<Value, ApiError> {
    let host = line.host().await?;
    let mut status = Map::new();
    if let Some(pid) = line.link().await?.server_pid() {
        status.insert("pid".into(), pid.into());
    }
    let socket = line.socket().display().to_string();
    status.insert("instance_id".into(), host.server.to_string().into());
    status.insert("session_count".into(), sessions(&host).count().into());
    status.insert(
        "listeners".into(),
        json!([{
            "endpoint": format!("unix://{socket}"),
            "addresses": [socket],
            "transport": "unix",
            "admission": "peer_credentials",
            "primary": true,
        }]),
    );
    Ok(Value::Object(status))
}

/// Everyone who is connected, or who shows one session.
pub(super) async fn clients(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let host = line.host().await?;
    let session = args::optional(args, "session_id")?;
    let session = session.map(|query| find(&host, query)).transpose()?;
    let session = session.map(|session| session.key);
    let there = host.clients.iter();
    let there = there.filter(|one| session.is_none() || one.session == session);
    let mut clients = Vec::new();
    for one in there {
        let shows = one.session.map(|key| core(&key)).transpose()?;
        let mut client = json!({
            "client_id": client_id(one.client.id),
            "info": { "name": one.client.name },
            "connection_state": "connected",
        });
        if let Some(session) = shows {
            client["session_id"] = super::ids::session(session).into();
        }
        clients.push(client);
    }
    Ok(json!({ "clients": clients }))
}

/// Taken, and shown nowhere.
pub(super) fn set_label(args: &Args) -> Result<Value, ApiError> {
    args::text(args, "label")?;
    Ok(json!({}))
}
