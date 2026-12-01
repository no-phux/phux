//! One JSON share request and the reply line it produces.
//!
//! The connection loop lives in the parent. This module only turns a
//! request line into a reply, and it reads the live view again for every
//! call. `enabled = false` answers `unavailable` and lists nothing.

use serde::{Deserialize, Serialize};

use super::access::{allows, probe_scope, valid_share_name};
use super::{Decision, Principal, ShareDoor, ShareView, authority, share_is_active};
use crate::workload::ReloadingWorkloadRegistry;

pub(super) fn answer(
    line: &[u8],
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    door: &ShareDoor,
) -> String {
    let Ok(text) = std::str::from_utf8(line) else {
        return reply(&Response::bad("bad request"));
    };
    let text = text.trim_end_matches(['\r', '\n']);
    if text.is_empty() || text.contains('\n') {
        return reply(&Response::bad("bad request"));
    }
    let request: Request = match serde_json::from_str(text) {
        Ok(request) => request,
        Err(_) => return reply(&Response::bad("bad request")),
    };
    if !door.view().enabled {
        return reply(&Response::bad("unavailable"));
    }
    // TODO(#3146): `journal::collect` has no scope filter and returns every
    // actor_credential. Pass its rows to `feed::filter_changes` instead of
    // the empty list. An empty list changes no reply.
    if !super::feed::retained(registry, principal, door).is_empty() {
        return reply(&Response::bad("not_yet_available"));
    }
    let response = match request.op.as_str() {
        "ping" => ping(registry, principal, &door.view()),
        "ls" => ls(registry, principal, &door.view()),
        // TODO(S04): read and write call the share store. Until that crate
        // is wired, an authorized call is not_yet_available, never a success.
        "read" => pending(registry, principal, door, &request, false, "S04"),
        "write" => write(registry, principal, door, request.share, request.path),
        // TODO(S05): edit is a mutation; grep is a read.
        "edit" => pending(registry, principal, door, &request, true, "S05"),
        "grep" => pending(registry, principal, door, &request, false, "S05"),
        // TODO(S06): changes.
        "changes" => pending(registry, principal, door, &request, false, "S06"),
        _ => Response::bad("bad request"),
    };
    reply(&response)
}

fn ping(registry: &ReloadingWorkloadRegistry, principal: &Principal, view: &ShareView) -> Response {
    if share_is_active(registry, principal, view) {
        Response::ok("ping")
    } else {
        Response::bad("unauthorized")
    }
}

fn ls(registry: &ReloadingWorkloadRegistry, principal: &Principal, view: &ShareView) -> Response {
    if !share_is_active(registry, principal, view) {
        return Response::bad("unauthorized");
    }
    let shares = authority(registry, principal, view)
        .into_iter()
        .map(|grant| Listed {
            name: grant.share,
            prefix: grant.prefix,
            access: if grant.write { "rw" } else { "ro" }.to_owned(),
        })
        .collect();
    Response {
        ok: true,
        op: Some("ls"),
        shares: Some(shares),
        committed: None,
        error: None,
    }
}

fn write(
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    door: &ShareDoor,
    share: Option<String>,
    path: Option<String>,
) -> Response {
    let Some(share) = share.filter(|share| valid_share_name(share)) else {
        return Response::bad("bad request");
    };
    let path = path.unwrap_or_default();
    if probe_scope(&share, &path).is_err() {
        return Response::bad("bad request");
    }
    let decision = door.decide(|view| {
        if !share_is_active(registry, principal, view) {
            return Decision::Refused;
        }
        let grants = authority(registry, principal, view);
        if grants.iter().all(|grant| grant.share != share) {
            return Decision::Missing;
        }
        if allows(&grants, &share, &path, true) {
            // TODO(S04): audit the actor when the store commits. Do not
            // count a commit that did not happen.
            Decision::Pending
        } else {
            Decision::Denied
        }
    });
    match decision {
        Decision::Commit | Decision::Pending => Response::bad("not_yet_available"),
        Decision::Refused => Response::bad("commit refused"),
        Decision::Denied => Response::bad("forbidden"),
        Decision::Missing => Response::bad("not found"),
    }
}

/// An authorized read-shaped call whose store op is not on this branch.
fn pending(
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    door: &ShareDoor,
    request: &Request,
    write: bool,
    _slice: &str,
) -> Response {
    let Some(share) = request
        .share
        .clone()
        .filter(|share| valid_share_name(share))
    else {
        return Response::bad("bad request");
    };
    let path = request.path.clone().unwrap_or_default();
    if probe_scope(&share, &path).is_err() {
        return Response::bad("bad request");
    }
    let view = door.view();
    if !share_is_active(registry, principal, &view) {
        return Response::bad("unauthorized");
    }
    let grants = authority(registry, principal, &view);
    if grants.iter().all(|grant| grant.share != share) {
        return Response::bad("not found");
    }
    if allows(&grants, &share, &path, write) {
        Response::bad("not_yet_available")
    } else {
        Response::bad("forbidden")
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    #[serde(default)]
    share: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Serialize)]
struct Listed {
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    prefix: String,
    access: String,
}

#[derive(Debug, Serialize)]
struct Response {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    op: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shares: Option<Vec<Listed>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    committed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
}

impl Response {
    const fn ok(op: &'static str) -> Self {
        Self {
            ok: true,
            op: Some(op),
            shares: None,
            committed: None,
            error: None,
        }
    }

    const fn bad(error: &'static str) -> Self {
        Self {
            ok: false,
            op: None,
            shares: None,
            committed: None,
            error: Some(error),
        }
    }
}

fn reply(response: &Response) -> String {
    let mut line = serde_json::to_string(response)
        .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"bad request\"}".to_owned());
    line.push('\n');
    line
}
