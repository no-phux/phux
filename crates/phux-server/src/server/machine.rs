//! What a client asks of the machine this server runs on: the methods of
//! [`phux_protocol::v2::host`]. The 1.x server answers the same with the same
//! code.

use std::path::PathBuf;
use std::sync::LazyLock;

use bytes::Bytes;
use phux_config::instance::running_executable;
use phux_core::block::{BlockKey, Opaque};
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::v2::forward;
use phux_protocol::v2::host::{
    AGENTS, APPROVALS, APPROVE, AUDIT, AWAKE, AWAY, ApproveAsked, Audited, CHECKLIST, CHECKOUT,
    COMPUTERS, CheckoutAsked, FILE, FOLDER, FileAsked, FolderAsked, JSON, KEEP_AWAKE,
    KeepAwakeAsked, LISTENERS, PATHS, PERMISSIONS, PIECE, PUT, PathsAsked, RELOAD, REPLY, RETURNS,
    REVIEW, ReviewAsked, SEARCH, SSH_AGENT, SSH_NEXT, SSH_REPLY, SearchAsked, UPGRADE,
    UpgradeAsked, piece_bytes, read_ssh_replied, reply_bytes,
};
use phux_protocol::v2::host::{clipboard, one_attach as attach, unseen};
use phux_protocol::wire::frame::FrameKind;
use phux_resource::creator::{CallFailed, Effect, MethodSpec, Need, Repeat};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use super::again;
use super::approvals;
use super::clipboard as clipboards;
use super::forwards;
use super::host::Host;
use super::keys;
use super::one_attach;
use super::search;
use super::settings;
use super::terminal::named;
use crate::about;
use crate::creators::Method;
use crate::keep_awake;
use crate::runtime::{checklist, directory, path_search};
use crate::ssh_agent::Brokers as _;

/// A little more than the work behind each of them allows itself.
const WITHIN_MS: u32 = 100_000;

/// Those that do more than read.
const WRITES: [&str; 15] = [
    APPROVE,
    AWAY,
    KEEP_AWAKE,
    PUT,
    SSH_REPLY,
    clipboard::COPY,
    clipboard::PASTE,
    clipboard::REPLY,
    forward::ANNOUNCE,
    forward::CLOSE,
    forward::LISTEN,
    forward::OPEN,
    forward::STOP,
    forward::WRITE,
    unseen::MARK,
];

pub(super) type Answered = Result<Opaque, CallFailed>;

/// Whoever has the right to type could run the same in a shell, and nobody else
/// reads more of the machine than what its blocks show. The search and the
/// clipboard take nothing by themselves: they ask for each block that they are
/// about. Only who may do everything replaces the server, makes it read the
/// config again, or reads the command line of a block, which may hold a secret, and
/// what macOS lets the programs here read.
/// What is about approvals, and what a phone hears while it is away, takes no verb: it is for the owner alone ([`is_owners`]).
static METHODS: LazyLock<Vec<MethodSpec>> = LazyLock::new(|| {
    let method = |(name, need)| MethodSpec {
        name: named(name),
        effect: if WRITES.contains(&name) {
            Effect::Write
        } else {
            Effect::Read
        },
        need: Need::of(need),
        drives: false,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: WITHIN_MS,
    };
    let whole = |name, effect, repeat| MethodSpec {
        effect,
        need: Need {
            verbs: Verbs::ALL,
            class: None,
        },
        repeat,
        ..method((name, &[][..]))
    };
    let types = [
        AGENTS,
        CHECKLIST,
        CHECKOUT,
        FILE,
        FOLDER,
        KEEP_AWAKE,
        LISTENERS,
        PATHS,
        PUT,
        SSH_NEXT,
        SSH_REPLY,
        forward::ANNOUNCE,
        forward::CLOSE,
        forward::LISTEN,
        forward::NEXT,
        forward::OPEN,
        forward::STOP,
    ];
    let types = types.map(|name| (name, &[Verb::Input][..]));
    let looks = [
        (AWAKE, &[Verb::Observe][..]),
        (forward::LIST, &[Verb::Inventory]),
        (unseen::MARK, &[Verb::Bind]),
    ];
    // Whoever is at the other end may take as long as it likes.
    let carries = [forward::READ, forward::WRITE].map(|name| MethodSpec {
        timeout_ms: u32::MAX,
        ..method((name, &[Verb::Input][..]))
    });
    let others = [
        APPROVALS,
        APPROVE,
        AWAY,
        SEARCH,
        clipboard::COPY,
        clipboard::NEXT,
        clipboard::PASTE,
        clipboard::REPLY,
    ];
    let others = others.map(|name| (name, &[][..]));
    let reads = types
        .into_iter()
        .chain(looks)
        .chain(others)
        .map(method)
        .chain(carries);
    let wholes = [
        whole(RELOAD, Effect::Write, Repeat::Safe),
        whole(COMPUTERS, Effect::Read, Repeat::Safe),
        whole(AUDIT, Effect::Read, Repeat::Safe),
        whole(PERMISSIONS, Effect::Read, Repeat::Safe),
        whole(RETURNS, Effect::Write, Repeat::Safe),
        whole(REVIEW, Effect::Read, Repeat::Safe),
        whole(UPGRADE, Effect::Write, Repeat::Once),
        whole(attach::OPEN, Effect::Write, Repeat::Once),
    ];
    reads.chain(wholes).collect()
});

pub(super) fn method(name: &str) -> Option<&'static MethodSpec> {
    METHODS.iter().find(|method| method.name == *name)
}

/// Whether only the owner may ask it, here or on a device of their own.
pub(super) fn is_owners(name: &str) -> bool {
    [APPROVALS, APPROVE, AWAY].contains(&name)
}

/// Whether it asks for the right to type into the block that it is about, and
/// so takes none on the whole computer.
pub(super) fn is_about_a_block(name: &str) -> bool {
    [clipboard::COPY, clipboard::PASTE, clipboard::REPLY].contains(&name)
}

/// Whether it waits for something that may never come. A server that goes owes
/// no answer to it.
pub(super) fn waits_for_news(name: &str) -> bool {
    [APPROVALS, SSH_NEXT, clipboard::NEXT].contains(&name)
}

/// `client` asks it.
pub(super) async fn answer(host: Host, client: u32, call: Method) -> Answered {
    match call.name.as_str() {
        AGENTS => agents(&host).await,
        CHECKLIST => {
            let at = host.with(|server, _| server.at.clone());
            let list = checklist::run(running_executable(), Some(&at)).await;
            json(&list.map_err(|why| CallFailed::Failed { why })?)
        }
        AWAKE => json(&host.with(|server, _| server.awake.held.clone())),
        LISTENERS => json(&host.with(|server, _| server.reached_at.read())),
        SSH_NEXT => {
            lends_keys(&host)?;
            Ok(opaque(SSH_AGENT, keys::next(&host, client).await))
        }
        SSH_REPLY => ssh_answered(&host, client, &call),
        KEEP_AWAKE => {
            let ask: KeepAwakeAsked = asked(&call)?;
            let mode = serde_json::from_value(ask.mode.into());
            let mode = mode.map_err(|_| refused("off, while-agents-work or always"))?;
            host.with(|server, _| server.awake.asked = Some(mode));
            keep_awake::nudge();
            json(&())
        }
        APPROVALS => json(&approvals::list(&host, asked(&call)?).await),
        APPROVE => {
            let ask: ApproveAsked = asked(&call)?;
            json(&approvals::decide(&host, client, &ask).await?)
        }
        AWAY => {
            let ask = asked(&call)?;
            json(&host.with(|server, _| server.goes_away(client, ask))?)
        }
        SEARCH => {
            let ask: SearchAsked = asked(&call)?;
            if !ask.is_valid() {
                return Err(refused("a search is for a short text on one line"));
            }
            json(&search::page(&host, client, &ask).await)
        }
        COMPUTERS => {
            let links = host.with(|server, _| server.links.clone());
            let links = links.ok_or_else(|| refused("the server ends"))?;
            json(&links.list(&host).await.map_err(refused)?)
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
        AUDIT => json(&Audited {
            failures: crate::audit::write_failures(),
        }),
        PERMISSIONS => permissions().await,
        REVIEW => {
            let ask: ReviewAsked = asked(&call)?;
            json(&again::read(&host, client, ask).await?)
        }
        RELOAD => json(&settings::reload(&host).await.map_err(refused)?),
        RETURNS => {
            host.with(|server, _| server.returns = Some(Instant::now()));
            json(&())
        }
        UPGRADE => {
            let ask: UpgradeAsked = asked(&call)?;
            let door = host.with(|server, _| server.door.clone());
            json(&door.ask(ask).await.map_err(refused)?)
        }
        attach::OPEN => one_attach::open(&host, client, &asked(&call)?),
        clipboard::COPY => {
            let ask: clipboard::Copied = asked(&call)?;
            json(&clipboards::ask(&host, client, ask.block, Some(ask.text)).await?)
        }
        clipboard::PASTE => {
            let ask: clipboard::Paste = asked(&call)?;
            json(&clipboards::ask(&host, client, ask.block, None).await?)
        }
        clipboard::NEXT => json(&clipboards::next(&host, client).await),
        clipboard::REPLY => json(&clipboards::reply(&host, client, asked(&call)?)?),
        unseen::MARK => mark_unseen(&host, client, &asked(&call)?),
        PUT => super::put::answer(&host, client, &call).await,
        name if name.starts_with(forward::FORWARDS) => forwards::answer(&host, client, &call).await,
        other => Err(refused(format!("no method {other}"))),
    }
}

pub(super) fn refused(why: impl Into<String>) -> CallFailed {
    CallFailed::Refused { why: why.into() }
}

pub(super) fn asked<T: DeserializeOwned>(call: &Method) -> Result<T, CallFailed> {
    if &*call.args.format != JSON {
        return Err(refused(format!("{} is asked in {JSON}", call.name)));
    }
    serde_json::from_slice(&call.args.bytes).map_err(|why| refused(why.to_string()))
}

fn mark_unseen(host: &Host, client: u32, ask: &unseen::Asked) -> Answered {
    host.with(|server, now| {
        let one = server.clients.get(&client);
        let one = one.ok_or_else(|| refused("that client is gone"))?;
        if !one.viewer().is_person() {
            return Err(refused("only a person has marks for what they did not see"));
        }
        let keys = ask.blocks.iter();
        let keys: Vec<_> = keys
            .map(|key| BlockKey::from_bytes(*key.as_bytes()))
            .collect();
        if keys.iter().any(|key| server.known.block(*key).is_none()) {
            return Err(refused("that block does not exist"));
        }
        let news = server
            .live
            .mark_unseen(&server.known, &one.viewer(), &keys, now);
        server.announce(&news);
        json(&())
    })
}

/// Whether the person's config lets programs here use a client's ssh keys.
fn lends_keys(host: &Host) -> Result<(), CallFailed> {
    if host.broker(|broker| broker.socket.is_some()) {
        return Ok(());
    }
    Err(refused(
        "this server does not forward ssh-agents: set `[forward] agent = true` there",
    ))
}

fn ssh_answered(host: &Host, client: u32, call: &Method) -> Answered {
    lends_keys(host)?;
    let (id, message) = ssh_replied(call)?;
    if !host.broker(|broker| broker.reply(client, id, message)) {
        return Err(refused(format!("no ssh-agent request {id} waits for you")));
    }
    json(&())
}

fn ssh_replied(call: &Method) -> Result<(u64, Vec<u8>), CallFailed> {
    let replied = Some(&call.args).filter(|args| &*args.format == SSH_AGENT);
    let replied = replied.and_then(|args| read_ssh_replied(&args.bytes));
    replied.ok_or_else(|| {
        refused(format!(
            "{SSH_REPLY} takes a request's number and an answer"
        ))
    })
}

pub(super) fn opaque(format: &str, bytes: Bytes) -> Opaque {
    Opaque {
        format: format.into(),
        bytes,
    }
}

pub(super) fn json(answer: &impl Serialize) -> Answered {
    let json = serde_json::to_vec(answer).map_err(|why| CallFailed::Failed {
        why: why.to_string(),
    })?;
    Ok(opaque(JSON, json.into()))
}

pub(super) fn reply(message: &FrameKind) -> Opaque {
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
    let shell = host.with(|server, _| server.settings.now().shell);
    let found = about::agents::installed(&shell, false).await;
    json(&found.ok_or_else(|| CallFailed::Failed {
        why: "the shell did not say what it would run".to_owned(),
    })?)
}

async fn permissions() -> Answered {
    let held = about::privacy::status().await;
    json(&held.map_err(|why| CallFailed::Failed { why: why.into() })?)
}

async fn file(ask: FileAsked) -> Answered {
    let chunk = about::file::read(ask.path, ask.offset, ask.max_bytes).await;
    let chunk = chunk.map_err(|(_, why)| CallFailed::Failed { why })?;
    Ok(opaque(PIECE, piece_bytes(&chunk)))
}

#[cfg(test)]
mod tests {
    use phux_protocol::kinds::Verb;
    use phux_resource::creator::{Effect, Repeat};

    use super::{PUT, method};

    /// Who only looks is refused by the declared need, as for the other
    /// methods that change something.
    #[test]
    fn who_only_looks_may_not_put() {
        let Some(spec) = method(PUT) else {
            panic!("it is not declared");
        };
        assert_eq!(spec.effect, Effect::Write);
        assert_eq!(spec.repeat, Repeat::Safe);
        assert!(spec.need.verbs.contains(Verb::Input));
        assert!(!spec.need.verbs.contains(Verb::Observe));
    }
}
