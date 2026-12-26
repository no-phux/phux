//! What a client asks of the machine this server runs on: the methods of
//! [`phux_protocol::v2::host`]. The 1.x server answers the same with the same
//! code.

use std::path::PathBuf;
use std::sync::LazyLock;

use bytes::Bytes;
use phux_core::block::Opaque;
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::v2::host::{
    AGENTS, CHECKOUT, CheckoutAsked, FILE, FOLDER, FileAsked, FolderAsked, JSON, PATHS, PIECE,
    PathsAsked, REPLY, SEARCH, SearchAsked, UPGRADE, UpgradeAsked, piece_bytes, reply_bytes,
};
use phux_protocol::wire::frame::FrameKind;
use phux_resource::creator::{CallFailed, Effect, MethodSpec, Need, Repeat};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::host::Host;
use super::search;
use super::terminal::named;
use crate::about;
use crate::creators::Method;
use crate::runtime::{directory, path_search};

/// A little more than the work behind each of them allows itself.
const WITHIN_MS: u32 = 100_000;

type Answered = Result<Opaque, CallFailed>;

/// Each that reads takes the right to type, but the search: whoever has it could
/// run the same in a shell, and nobody else reads more of the machine than what
/// its blocks show. Only who may do everything replaces the server.
static METHODS: LazyLock<Vec<MethodSpec>> = LazyLock::new(|| {
    let method = |(name, need)| MethodSpec {
        name: named(name),
        effect: Effect::Read,
        need: Need::of(&[need]),
        drives: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: WITHIN_MS,
    };
    let upgrade = MethodSpec {
        effect: Effect::Write,
        need: Need {
            verbs: Verbs::ALL,
            class: None,
        },
        repeat: Repeat::Once,
        ..method((UPGRADE, Verb::Input))
    };
    let types = [AGENTS, CHECKOUT, FILE, FOLDER, PATHS].map(|name| (name, Verb::Input));
    let looks = [(SEARCH, Verb::Observe)];
    let reads = types.into_iter().chain(looks).map(method);
    reads.chain([upgrade]).collect()
});

pub(super) fn method(name: &str) -> Option<&'static MethodSpec> {
    METHODS.iter().find(|method| method.name == *name)
}

/// `client` asks it.
pub(super) async fn answer(host: Host, client: u32, call: Method) -> Answered {
    match call.name.as_str() {
        AGENTS => agents(&host).await,
        SEARCH => {
            let ask: SearchAsked = asked(&call)?;
            if !ask.is_valid() {
                return Err(refused("a search is for a short text on one line"));
            }
            json(&search::page(&host, client, &ask).await)
        }
        CHECKOUT => checkout(asked(&call)?).await,
        FILE => file(asked(&call)?).await,
        FOLDER => {
            let ask: FolderAsked = asked(&call)?;
            let result = directory::list_request(ask.path).await;
            Ok(reply(&FrameKind::DirectoryListing {
                request_id: 0,
                result,
            }))
        }
        PATHS => {
            let ask: PathsAsked = asked(&call)?;
            let result = path_search::search(ask.root, ask.query, ask.recursive).await;
            Ok(reply(&FrameKind::PathResults {
                request_id: 0,
                result,
            }))
        }
        UPGRADE => {
            let ask: UpgradeAsked = asked(&call)?;
            let door = host.with(|server, _| server.door.clone());
            json(&door.ask(ask).await.map_err(refused)?)
        }
        other => Err(refused(format!("no method {other}"))),
    }
}

fn refused(why: impl Into<String>) -> CallFailed {
    CallFailed::Refused { why: why.into() }
}

fn asked<T: DeserializeOwned>(call: &Method) -> Result<T, CallFailed> {
    if &*call.args.format != JSON {
        return Err(refused(format!("{} is asked in {JSON}", call.name)));
    }
    serde_json::from_slice(&call.args.bytes).map_err(|why| refused(why.to_string()))
}

fn opaque(format: &str, bytes: Bytes) -> Opaque {
    Opaque {
        format: format.into(),
        bytes,
    }
}

fn json(answer: &impl Serialize) -> Answered {
    let json = serde_json::to_vec(answer).map_err(|why| CallFailed::Failed {
        why: why.to_string(),
    })?;
    Ok(opaque(JSON, json.into()))
}

fn reply(message: &FrameKind) -> Opaque {
    opaque(REPLY, reply_bytes(message))
}

async fn checkout(ask: CheckoutAsked) -> Answered {
    if ask.request.mutates() {
        return Err(refused("that changes the checkout, and this only reads it"));
    }
    let folder = PathBuf::from(ask.folder);
    if !folder.is_absolute() {
        return Err(refused("a folder is named by its whole path"));
    }
    json(&about::checkout::of_folder(folder, ask.request).await)
}

async fn agents(host: &Host) -> Answered {
    let shell = host.with(|server, _| server.first.shell.clone());
    let found = about::agents::installed(&shell, false).await;
    json(&found.ok_or_else(|| CallFailed::Failed {
        why: "the shell did not say what it would run".to_owned(),
    })?)
}

async fn file(ask: FileAsked) -> Answered {
    let chunk = about::file::read(ask.path, ask.offset, ask.max_bytes).await;
    let chunk = chunk.map_err(|(_, why)| CallFailed::Failed { why })?;
    Ok(opaque(PIECE, piece_bytes(&chunk)))
}
