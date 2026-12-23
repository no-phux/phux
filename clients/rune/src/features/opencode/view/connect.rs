//! Endpoint lookup, forwarding, and incoming stream folding for OpenCode panes.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use opencode_kit::client::Incoming;
use phux_client_runtime::Client;
use phux_client_runtime::control::EndpointError;
use phux_protocol::agent_endpoint::{EndpointAnswer, EndpointRefusalCode, loopback_http};

use crate::desk::Desk;
use crate::features::opencode::live::{Target, credential};
use crate::features::opencode::state::OpenCode;
use crate::features::opencode::why::Why;

pub(super) fn drain(oc: &mut OpenCode, now: Instant) -> bool {
    let mut changed = false;
    let mut rereads = Vec::new();
    for (heard, on, generation) in oc.live.drain(now) {
        let (folded, reread) = fold(oc, heard, &on, generation);
        changed |= folded;
        if let Some(session) = reread {
            rereads.push(session);
        }
    }
    for session in rereads {
        oc.live.retry_loading(&session);
    }
    changed
}

/// Send each ask that is due to the phux server; each answer comes back
/// on a worker and wakes the window. Nothing is sent to a server that
/// doesn't advertise the request or whose source is not qualified.
pub(super) fn ask(desk: &mut Desk, client: Option<&Arc<Client>>, now: Instant) -> bool {
    if !desk.opencode_source_qualified() {
        return false;
    }
    let oc = &mut desk.features.opencode;
    let asks = oc.live.due(now);
    let changed = !asks.is_empty();
    for (id, number) in asks {
        let Some(client) = client else {
            oc.live.stop(&id, Why::NotConnected, now);
            continue;
        };
        let answer = oc.live.answerer(id.clone(), number);
        let call = client.with_control(|control| control.agent_session_endpoint(id.clone()));
        let call = match call {
            Ok(call) => call,
            Err(error) => {
                answer(Err(error));
                continue;
            }
        };
        let waker = oc.waker.clone();
        let asked = std::thread::Builder::new()
            .name("opencode-endpoint".to_owned())
            .spawn(move || {
                answer(pollster::block_on(call));
                if let Some(waker) = waker {
                    waker();
                }
            });
        if asked.is_err() {
            // No thread to wait on: ask again after the backoff.
            oc.live.stop(&id, Why::NotConnected, now);
        }
    }
    changed
}

/// Connect to each answer that came in, or stop its pane with why not.
/// True when one came in.
pub(super) fn settle(desk: &mut Desk, now: Instant) -> bool {
    let answers = desk.features.opencode.live.answers();
    let heard = !answers.is_empty();
    for answer in answers {
        let target = target(desk, answer.result);
        let oc = &mut desk.features.opencode;
        match target {
            Ok(target) => {
                let waker = oc.waker.clone();
                oc.live.connect(&answer.id, target, waker.as_ref());
            }
            Err(why) => oc.live.stop(&answer.id, why, now),
        }
    }
    heard
}

/// Extract the unbracketed normalized host from a `loopback_http` origin.
fn loopback_host(url: &str) -> Option<&str> {
    let authority = url.strip_prefix("http://")?;
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, _) = bracketed.split_once(']')?;
        Some(host)
    } else {
        authority.rsplit_once(':').map(|(host, _)| host)
    }
}

/// Where this window reaches the endpoint in `result`: its loopback URL
/// when the server is this machine, else a forward of its exact loopback host
/// and port here.
fn target(desk: &mut Desk, result: Result<EndpointAnswer, EndpointError>) -> Result<Target, Why> {
    let endpoint = match result.map_err(|error| Why::from_error(&error))? {
        EndpointAnswer::Endpoint(endpoint) => endpoint,
        EndpointAnswer::Refused(refusal) => return Err(Why::Refused(refusal.code)),
    };
    // The server checked; a window that connects to it checks again.
    let Some((url, port)) = loopback_http(&endpoint.url).filter(|(_, p)| *p == endpoint.port)
    else {
        return Err(Why::Refused(EndpointRefusalCode::NotLoopback));
    };
    let Some(host) = loopback_host(&url) else {
        return Err(Why::Refused(EndpointRefusalCode::NotLoopback));
    };
    let secret = credential(endpoint.auth)?;
    let remote = desk.machines.current.is_some();
    let url = if remote {
        let here = desk
            .forward_loopback_host(host, port)
            .map_err(Why::Forward)?;
        format!("http://{here}")
    } else {
        url
    };
    Ok(Target {
        url,
        secret,
        remote,
    })
}

fn fold(
    oc: &mut OpenCode,
    heard: Incoming,
    on: &HashSet<String>,
    generation: u64,
) -> (bool, Option<String>) {
    let exclude_msg = match &heard {
        Incoming::PromptAccepted { id, .. } => Some(id.as_str()),
        _ => None,
    };
    let sessions = &oc.sessions;
    let busy = |id: &str| OpenCode::transcript_busy_excluding(sessions, id, exclude_msg);
    let wrote = oc.compose.hear(&heard, generation, busy);
    let mut reread = None;
    let changed = match heard {
        Incoming::Messages { session, messages } => {
            on.contains(&session) && oc.merge(session, messages)
        }
        Incoming::Info(info) => {
            let renamed = oc.titles.get(info.id.as_str()).map(String::as_str) != Some(&*info.title);
            oc.titles.insert(info.id.into(), info.title.into());
            renamed
        }
        Incoming::Event { ty, data } => {
            let (applied, needs_reread) = oc.apply(&ty, &data, on);
            reread = needs_reread;
            applied
        }
        Incoming::Delta(delta) => oc.apply_delta(&delta, on),
        Incoming::StepStreamed(step) => oc.apply_step_streamed(&step, on),
        Incoming::PartLifecycle(part) => oc.apply_part_lifecycle(&part, on),
        Incoming::ToolProgress {
            session_id,
            assistant_message_id,
            id,
            raw_metadata,
            mut prepared,
            ..
        } => oc.apply_tool_progress(
            &session_id,
            &assistant_message_id,
            &id,
            raw_metadata.as_deref(),
            &mut prepared,
            on,
        ),
        Incoming::ToolEvent(event) => oc.apply_tool_event(event.as_ref(), on),
        Incoming::SendFailed { session, id, .. } => wrote && oc.remove_local_user(&session, &id),
        Incoming::Status(message) => {
            if let Some(active) = oc.active.clone() {
                oc.compose.status.insert(active, message);
                true
            } else {
                false
            }
        }
        Incoming::StreamDown(_) | Incoming::Unanswered(_) => {
            oc.mark_gapped(on);
            true
        }
        Incoming::Opened | Incoming::Reconnected | Incoming::Failed(_) => true,
        _ => false,
    };
    (wrote | changed, reread)
}

#[cfg(test)]
mod tests {
    use super::loopback_host;

    #[test]
    fn loopback_host_preserves_exact_normalized_address() {
        assert_eq!(loopback_host("http://127.0.0.1:4096"), Some("127.0.0.1"));
        assert_eq!(loopback_host("http://[::1]:4096"), Some("::1"));
        assert_eq!(loopback_host("http://localhost:4096"), Some("localhost"));
        assert_eq!(loopback_host("http://127.0.0.2:4096"), Some("127.0.0.2"));
    }
}
