//! What a client asks about the folder a terminal is in, and about its
//! machine: the 1.x commands of the same names, as methods that only read.

use bytes::Bytes;
use phux_core::block::Opaque;
use phux_protocol::checkout::CheckoutRequest;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{
    CHECKOUT, COMMAND_JSON, FILE, FileAsked, FolderAsked, GET_FILE, GET_SCREEN, LIST_DIRECTORY,
    PATH_QUERY, PathsAsked, REPLY, ScreenAsked, file_bytes, reply_bytes,
};
use phux_protocol::wire::frame::FrameKind;
use phux_resource::creator::{Call, CallFailed, Effect, Local, MethodSpec, Need, Repeat};
use phux_terminal_api::actor::{ScreenRequest, TerminalHandle};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{named, no_such_method};
use crate::about;
use crate::runtime::{directory, path_search};

/// A little more than the work behind each of them allows itself.
const WITHIN_MS: u32 = 100_000;

type Answered = Result<Opaque, CallFailed>;

pub(super) fn methods() -> Vec<MethodSpec> {
    // Whoever may type there could run the same in it, and nobody else may.
    let need = Need::of(&[Verb::Input]);
    vec![
        method(CHECKOUT, need.clone()),
        method(GET_FILE, need),
        method(GET_SCREEN, Need::of(&[Verb::Observe])),
    ]
}

/// Those that are about no terminal, but the host all of them run on. They
/// take the same as in 1.x.
pub(super) fn host_methods() -> Vec<MethodSpec> {
    let need = Need::of(&[Verb::Inventory]);
    [LIST_DIRECTORY, PATH_QUERY]
        .map(|name| method(name, need.clone()))
        .into()
}

fn method(name: &str, need: Need) -> MethodSpec {
    MethodSpec {
        name: named(name),
        effect: Effect::Read,
        need,
        drives: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: WITHIN_MS,
    }
}

/// Whether this is one of [`methods`].
pub(super) fn is_one(call: &Call) -> bool {
    [CHECKOUT, GET_FILE, GET_SCREEN].contains(&call.method.as_str())
}

pub(super) fn answer(terminal: TerminalHandle, call: Call) -> Local<Answered> {
    Box::pin(async move {
        match call.method.as_str() {
            CHECKOUT => checkout(&terminal, asked(&call)?).await,
            GET_FILE => file(asked(&call)?).await,
            GET_SCREEN => screen(&terminal, asked(&call)?).await,
            _ => Err(no_such_method(&call)),
        }
    })
}

pub(super) fn answer_host(call: Call) -> Local<Answered> {
    Box::pin(async move {
        match call.method.as_str() {
            LIST_DIRECTORY => {
                let ask: FolderAsked = asked(&call)?;
                let result = directory::list_request(ask.path).await;
                Ok(reply(&FrameKind::DirectoryListing {
                    request_id: 0,
                    result,
                }))
            }
            PATH_QUERY => {
                let ask: PathsAsked = asked(&call)?;
                let result = path_search::search(ask.root, ask.query, ask.recursive).await;
                Ok(reply(&FrameKind::PathResults {
                    request_id: 0,
                    result,
                }))
            }
            _ => Err(no_such_method(&call)),
        }
    })
}

fn reply(message: &FrameKind) -> Opaque {
    opaque(REPLY, reply_bytes(message))
}

fn refused(why: impl Into<String>) -> CallFailed {
    CallFailed::Refused { why: why.into() }
}

fn asked<T: DeserializeOwned>(call: &Call) -> Result<T, CallFailed> {
    if &*call.args.format != COMMAND_JSON {
        return Err(refused(format!(
            "{} is asked in {COMMAND_JSON}",
            call.method
        )));
    }
    serde_json::from_slice(&call.args.bytes).map_err(|why| refused(why.to_string()))
}

fn opaque(format: &str, bytes: Bytes) -> Opaque {
    Opaque {
        format: format.into(),
        bytes,
    }
}

fn said(answer: &impl Serialize) -> Answered {
    let json = serde_json::to_vec(answer);
    let json = json.map_err(|why| CallFailed::Failed {
        why: why.to_string(),
    })?;
    Ok(opaque(COMMAND_JSON, json.into()))
}

async fn checkout(terminal: &TerminalHandle, request: CheckoutRequest) -> Answered {
    if request.mutates() {
        return Err(refused("that changes the checkout, and this only reads it"));
    }
    said(&about::checkout::of_terminal(terminal, request).await)
}

async fn file(ask: FileAsked) -> Answered {
    let chunk = about::file::read(ask.path, ask.offset, ask.max_bytes).await;
    let chunk = chunk.map_err(|(_, why)| CallFailed::Failed { why })?;
    Ok(opaque(FILE, file_bytes(&chunk)))
}

async fn screen(terminal: &TerminalHandle, ask: ScreenAsked) -> Answered {
    let refuse = |(_, why)| refused(why);
    about::screen::check_format(ask.format).map_err(refuse)?;
    let reply = about::screen::ask(terminal, GET_SCREEN, |reply| ScreenRequest {
        pane: 0,
        scrollback: ask.scrollback,
        cells: ask.cells,
        format: ask.format,
        reply,
    });
    let json = about::screen::json(reply.await.map_err(refuse)?).map_err(refuse)?;
    Ok(opaque(COMMAND_JSON, json.into()))
}

#[cfg(test)]
mod tests {
    use phux_protocol::kinds::{Verb, Verbs};
    use phux_protocol::wire::frame::ErrorCode;

    use super::{GET_SCREEN, host_methods, methods};
    use crate::server2::calls::may_use;

    /// Whoever only looks gets no file and no Git, which reach further than
    /// the screen they see.
    #[test]
    fn only_who_may_type_reads_files_and_git() {
        let looks = Verbs::of(&[Verb::Inventory, Verb::Observe]);
        let types = looks.union(Verbs::of(&[Verb::Input]));
        for spec in methods() {
            if spec.name.as_str() == GET_SCREEN {
                assert!(may_use(&spec, looks).is_ok());
                continue;
            }
            let no = may_use(&spec, looks).map_err(|no| no.code);
            assert_eq!(no, Err(ErrorCode::PermissionDenied), "{}", spec.name);
            assert!(may_use(&spec, types).is_ok(), "{}", spec.name);
        }
    }

    /// As in 1.x, folders are for whoever sees what the host has.
    #[test]
    fn only_who_sees_the_host_lists_its_folders() {
        for spec in host_methods() {
            let no = may_use(&spec, Verbs::of(&[Verb::Observe])).map_err(|no| no.code);
            assert_eq!(no, Err(ErrorCode::PermissionDenied), "{}", spec.name);
            assert!(may_use(&spec, Verbs::of(&[Verb::Inventory])).is_ok());
        }
    }
}
