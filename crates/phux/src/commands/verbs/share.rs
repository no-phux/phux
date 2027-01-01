//! `phux share`: a folder that is a block of `phux.share`, and its files.

mod certificate;
mod link;
mod made;
mod opens;
mod parts;

use std::borrow::Cow;
use std::io::{IsTerminal as _, Read as _};
use std::path::Path;
use std::process::ExitCode;

use phux_client::blocks::{LinkError, only_one};
use phux_protocol::v2 as wire;
use phux_share::words::{
    self, Base, Done as Did, Edit, Grep, Hits, Listing, MOST_BYTES, Move, News, Remove, Since,
    Version, Write,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

use super::open::named;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, aim, codes};
use crate::commands::attach::far;
use crate::commands::share::{BaseFlag, ShareAction, ShareArgs};
pub(crate) use certificate::{State as CertificateState, state as certificate_state};
pub(crate) use link::{link_to, says_how_it_opens};
use parts::Part;

/// One share, and a file in it.
struct At {
    share: wire::Match,
    path: String,
}

pub(super) async fn run(mut server: Server, args: ShareArgs) -> Done {
    server.json |= args.json;
    match args.action {
        ShareAction::Create {
            path,
            name,
            leave_out,
            here,
        } => made::create(server, &path, name, leave_out, here).await,
        ShareAction::Link { name, ttl, host } => link::link(server, &name, ttl, host).await,
        ShareAction::Ls { name, path } => ls(server, &name, path.unwrap_or_default()).await,
        ShareAction::Read {
            name,
            path,
            offset,
            max_bytes,
            line,
            max_lines,
        } => {
            let part = Part::of((offset, max_bytes), (line, max_lines), server.json);
            read(server, &name, path, part).await
        }
        ShareAction::Grep {
            name,
            pattern,
            path,
            fixed,
            context,
        } => {
            let ask = Grep {
                path: path.unwrap_or_default(),
                pattern,
                fixed,
                context,
            };
            grep(server, &name, &ask).await
        }
        ShareAction::Changes { name, after, wait } => {
            let wait_secs = u32::try_from(wait.secs_ceil()).unwrap_or(u32::MAX);
            changes(server, &name, Since { after, wait_secs }).await
        }
        other => change(server, other).await,
    }
}

/// The verbs that change a file.
async fn change(mut server: Server, action: ShareAction) -> Done {
    match action {
        ShareAction::Write {
            name,
            path,
            from,
            text,
            if_absent,
            base,
            idempotency_key,
        } => {
            let operation = named(idempotency_key.as_deref())?;
            let bytes = bytes(from.as_deref(), text)?;
            let at = server.at(&name, path).await?;
            let base = if if_absent { Base::Absent } else { based(base) };
            let path = at.path.clone();
            let args = words::with_bytes(&Write { path, base }, &bytes);
            let args = args.map_err(|why| LinkError::Nonsense(why.to_string()))?;
            let args = wire::Opaque::new(phux_share::WITH_BYTES, args);
            server
                .changes(at, "wrote", words::WRITE, args, operation)
                .await
        }
        ShareAction::Edit {
            name,
            path,
            old,
            new,
            base,
        } => {
            let at = server.at(&name, path).await?;
            let path = at.path.clone();
            let base = based(base);
            let ask = as_json(&Edit {
                path,
                old,
                new,
                base,
            })?;
            server.changes(at, "edited", words::EDIT, ask, None).await
        }
        ShareAction::Mv {
            name,
            from,
            to,
            base,
        } => {
            let at = server.at(&name, to.clone()).await?;
            let base = based(base);
            let ask = as_json(&Move { from, to, base })?;
            server
                .changes(at, "moved it to", words::MOVE, ask, None)
                .await
        }
        ShareAction::Rm { name, path, base } => {
            let at = server.at(&name, path).await?;
            let path = at.path.clone();
            let base = based(base);
            let ask = as_json(&Remove { path, base })?;
            server
                .changes(at, "removed", words::REMOVE, ask, None)
                .await
        }
        ShareAction::Restore { name, path } => {
            let at = server.at(&name, path).await?;
            let path = at.path.clone();
            let ask = as_json(&words::Path { path })?;
            server
                .changes(at, "restored", words::RESTORE, ask, None)
                .await
        }
        // The others only read, and are done.
        _ => Ok(ExitCode::SUCCESS),
    }
}

fn based(flag: BaseFlag) -> Base {
    flag.base.map_or(Base::Any, Base::Is)
}

fn as_json(value: &impl Serialize) -> Result<wire::Opaque, LinkError> {
    super::agent_log::json(phux_share::JSON, value)
}

/// What to write: `text`, or what is in a file or on standard input.
fn bytes(from: Option<&Path>, text: Option<String>) -> Result<Vec<u8>, Refusal> {
    let mut bytes = Vec::new();
    let most = MOST_BYTES + 1;
    let read = match (text, from) {
        (Some(text), _) => {
            bytes = text.into_bytes();
            Ok(bytes.len())
        }
        (None, Some(from)) => {
            std::fs::File::open(from).and_then(|file| file.take(most).read_to_end(&mut bytes))
        }
        (None, None) => std::io::stdin().take(most).read_to_end(&mut bytes),
    };
    let refused =
        |why: String| Refusal::new(codes::USAGE_ERROR, why, "nothing was sent", EXIT_USAGE);
    read.map_err(|why| {
        let from = from.map_or_else(|| "standard input".into(), Path::to_string_lossy);
        refused(format!("could not read {from}: {why}"))
    })?;
    if bytes.len() as u64 > MOST_BYTES {
        let most = MOST_BYTES / 1024 / 1024;
        return Err(refused(format!("a share takes files up to {most} MiB")));
    }
    Ok(bytes)
}

impl Server {
    /// The share that `target` means. A session of the same name is not meant.
    async fn share(&mut self, target: &str) -> Result<wire::Match, Refusal> {
        let mut found = self.called(target).await?;
        let is_share =
            |one: &wire::Kept<wire::Match>| one.made_by.creator.as_str() == phux_share::CREATOR;
        found.retain(is_share);
        if found.is_empty() {
            let message = format!("there is no share called {target}");
            let makes = "`phux ls shares` lists them, and `phux share create` makes one";
            let remedy = far::by_number().unwrap_or(makes);
            let code = codes::NO_SUCH_TARGET;
            return Err(Refusal::new(code, message, remedy, EXIT_USAGE));
        }
        let one = only_one(&aim::read(target)?, &found).map_err(LinkError::NotOne)?;
        Ok(one.clone())
    }

    async fn at(&mut self, target: &str, path: String) -> Result<At, Refusal> {
        let share = self.share(target).await?;
        Ok(At { share, path })
    }

    async fn reads<T: DeserializeOwned>(
        &mut self,
        target: &str,
        method: &str,
        ask: &impl Serialize,
    ) -> Result<T, Refusal> {
        let read = self.asks(target, method, as_json(ask)?).await?;
        Ok(super::agent_log::read_json(&read)?)
    }

    async fn asks(
        &mut self,
        target: &str,
        method: &str,
        ask: wire::Opaque,
    ) -> Result<wire::Opaque, Refusal> {
        let share = self.share(target).await?;
        match self.link.read_block(share.block, method, ask).await {
            Ok(said) => Ok(said),
            Err(why) => Err(self.or_ended(&share, why).await),
        }
    }

    /// Why a share did not do it: `why`, unless it is not served at all, as
    /// when its folder was away while the server started.
    async fn or_ended(&mut self, share: &wire::Match, why: LinkError) -> Refusal {
        let row = self.row(share).await;
        let Some(row) = row.ok().filter(|row| row.state == "ended") else {
            return why.into();
        };
        let message = format!("{} is not shared at the moment", row.title);
        let remedy = "`phux relaunch` shares it again, once its folder is there";
        Refusal::new(codes::NO_SUCH_TARGET, message, remedy, EXIT_FAILURE)
    }

    /// Change something, and say what became of it. When the connection breaks
    /// it is asked again under the same name, so it is never done twice.
    async fn changes(
        mut self,
        at: At,
        did: &str,
        method: &str,
        ask: wire::Opaque,
        operation: Option<wire::OperationId>,
    ) -> Done {
        let fresh = || wire::OperationId::from_bytes(*Uuid::new_v4().as_bytes());
        let operation = operation.unwrap_or_else(fresh);
        let first = self
            .link
            .call_block_as(operation, at.share.block, method, ask.clone());
        let answer = match first.await {
            Err(why) if why.is_lost() => {
                self.again().await?;
                self.link
                    .call_block_as(operation, at.share.block, method, ask)
                    .await?
            }
            Err(why) => return Err(self.or_ended(&at.share, why).await),
            Ok(answer) => answer,
        };
        let now = match super::agent_log::read_json(&answer)? {
            Did::Done(now) => now,
            Did::Changed(there) => return Err(differs(&at.path, there)),
        };
        if self.json {
            return Ok(crate::output::json(&document(&at.path, now.as_ref())));
        }
        ok!("{did} {}", at.path);
        Ok(ExitCode::SUCCESS)
    }
}

fn document(path: &str, now: Option<&Version>) -> Value {
    let mut said = json!({"schema_version": 1, "path": path});
    if let Some(now) = now {
        said["version"] = json!(now.version);
        said["size"] = json!(now.size);
    }
    said
}

/// Somebody else changed the file, so nothing was done.
fn differs(path: &str, there: Option<Version>) -> Refusal {
    let is = there.map_or_else(
        || "it is not there now".to_owned(),
        |there| format!("it is version {} now", there.version),
    );
    let message = format!("nothing was changed, for {path} is not what you expected: {is}");
    let remedy = "read it again, and give its version with `--base`";
    let refusal = Refusal::new(codes::USAGE_ERROR, message, remedy, EXIT_FAILURE);
    let error = refusal.err.with_cause_code("version_differs");
    Refusal::from_error(error, EXIT_FAILURE)
}

async fn ls(mut server: Server, name: &str, path: String) -> Done {
    let ask = words::Path { path };
    let listing: Listing = server.reads(name, words::LIST, &ask).await?;
    if server.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "path": ask.path,
            "entries": listing.entries,
            "more": listing.more,
        })));
    }
    for one in listing.entries {
        let mark = match one.kind {
            words::Kind::File => "",
            words::Kind::Folder => "/",
            words::Kind::Link => "@",
        };
        outln!("{}{mark}", shown(&one.name));
    }
    if listing.more {
        warn!("there are more than {} names", words::MOST_NAMES);
    }
    Ok(ExitCode::SUCCESS)
}

async fn read(mut server: Server, name: &str, path: String, part: Part) -> Done {
    let ask = as_json(&words::Path { path: path.clone() })?;
    let answer = server.asks(name, words::READ, ask).await?;
    let read = words::split_bytes::<Version>(&answer.bytes);
    let (version, bytes) = read.map_err(LinkError::Nonsense)?;
    if server.json {
        let mut said = document(&path, Some(&version));
        part.describe(bytes, &mut said)?;
        return Ok(crate::output::json(&said));
    }
    crate::output::bytes_now(part.cut(bytes).0);
    Ok(ExitCode::SUCCESS)
}

/// What others wrote, as it goes to standard output. A terminal would do what
/// control characters say, so there they are escapes.
fn shown(text: &str) -> Cow<'_, str> {
    if std::io::stdout().is_terminal() {
        crate::human::escaped(text)
    } else {
        text.into()
    }
}

async fn grep(mut server: Server, name: &str, ask: &Grep) -> Done {
    let found: Hits = server.reads(name, words::GREP, ask).await?;
    if server.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "hits": found.hits,
            "more": found.more,
        })));
    }
    for hit in &found.hits {
        outln!("{}:{}:{}", shown(&hit.path), hit.line, shown(&hit.text));
    }
    if found.more {
        warn!("not everything was searched; name a folder to search less");
    }
    // As grep says it.
    let is_none = found.hits.is_empty();
    Ok(ExitCode::from(u8::from(is_none)))
}

async fn changes(mut server: Server, name: &str, since: Since) -> Done {
    let news: News = server.reads(name, words::CHANGES, &since).await?;
    if server.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "changes": news.changes,
            "next": news.next,
            "missed": news.missed,
        })));
    }
    if news.missed {
        warn!("some changes before these are not kept any more; read the files again");
    }
    for one in &news.changes {
        let what = match one.what {
            words::What::Created => "created",
            words::What::Written => "written",
            words::What::Removed => "removed",
        };
        let by = one.by.as_deref();
        let by = by.map_or_default(|by| format!("  by {}", shown(by)));
        outln!("{} {what} {}{by}", one.number, shown(&one.path));
    }
    info!("`--after {}` asks for what comes next", news.next);
    Ok(ExitCode::SUCCESS)
}
