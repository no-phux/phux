//! `phux worktree`. Git's half, and which session a worktree
//! has, are the same on every server.

use std::path::Path;
use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client::session::DIRECTORY;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::SessionLifetime;
use phux_core::block::CloseTarget;
use phux_core::session::Attrs;
use phux_protocol::ids::SessionId;
use phux_protocol::wire::frame::AttachTarget;
use phux_protocol::wire::info::SessionInfo;

use super::open::{attrs_at, is_taken, opening};
use super::{Done, Refusal, Server, codes, done, there};
use crate::commands::attach::interactive_tty_preflight;
use crate::commands::worktree::emit_binding;

/// The session a worktree is to have.
pub(crate) struct Wanted<'a> {
    pub(crate) name: &'a str,
    pub(crate) path: &'a Path,
    pub(crate) branch: Option<&'a str>,
    pub(crate) command: Vec<String>,
    /// Show it in this terminal.
    pub(crate) attach: bool,
    pub(crate) json: bool,
    /// One that is there is taken, not refused.
    pub(crate) open: bool,
}

/// Make or find that session.
pub(crate) fn bind(socket: &Path, want: Wanted<'_>) -> ExitCode {
    match there(socket.to_owned(), true) {
        Ok((runtime, server)) => done(runtime, server, |server| bound(server, want)),
        Err(code) => code,
    }
}

async fn bound(mut server: Server, want: Wanted<'_>) -> Done {
    if want.attach {
        if let Err(code) = interactive_tty_preflight() {
            return Ok(code);
        }
        server.check_outside().await?;
    }
    let new = if want.open && server.session(want.name).await?.is_some() {
        None
    } else {
        make(&mut server, &want).await?
    };
    if want.attach {
        let target = AttachTarget::ByName(want.name.to_owned());
        return server.present(target, None).await;
    }
    let name = want.name;
    let id = match new {
        Some(id) => id,
        None if want.json => server.block(name).await?.alias.0.into(),
        None => {
            outln!("Session {name} is already open. Next: `phux attach {name}`.");
            return Ok(ExitCode::SUCCESS);
        }
    };
    Ok(emit_binding(want.json, want.branch, want.path, name, id))
}

/// The number of its first block. `None` when somebody else made the session
/// in the meantime, and that is as good.
async fn make(server: &mut Server, want: &Wanted<'_>) -> Result<Option<u64>, Refusal> {
    let path = want.path.canonicalize();
    let path = path.unwrap_or_else(|_| want.path.to_owned());
    let tab = OpenTab::of(opening(
        want.command.clone(),
        Some(path.clone()),
        vec![],
        None,
    )?);
    let attrs = Attrs {
        directory: Some(path.clone()),
        ..attrs_at(&path)
    };
    let lifetime = SessionLifetime::Persistent;
    let create = Request::create_session(want.name.to_owned(), lifetime, attrs, &[tab]);
    match server.make(None, &create).await {
        // Whoever looks at it sees what became of its program.
        Ok(_) if want.attach => Ok(None),
        Ok(applied) => match server.made(&applied).await {
            Ok(made) => Ok(made.terminal_id),
            Err(why) => Err(kept(why, want, &path)),
        },
        Err(why) if want.open && is_taken(&why) => Ok(None),
        Err(why) => Err(why.into()),
    }
}

/// Name what a program that did not start leaves behind, if this made it.
fn kept(mut why: Refusal, want: &Wanted<'_>, path: &Path) -> Refusal {
    if !want.open && why.err.code == codes::SPAWN_FAILED {
        let path = phux_core::escape_command(&[path.display().to_string()]);
        why.err.remedy = format!(
            "the worktree and its session {} are kept: `phux worktree remove {path}` takes both \
             away",
            want.name
        );
    }
    why
}

/// The sessions there, with what they recorded of where they were made.
/// `None` when no server says.
pub(crate) fn sessions(socket: &Path) -> Option<Vec<SessionInfo>> {
    let (runtime, server) = there(socket.to_owned(), false).ok()?;
    let read = async |mut server: Server| {
        let host = server.host().await?;
        let here = host.sessions.iter().filter(|line| line.host == host.host);
        (1..)
            .zip(here)
            .map(|(id, line)| {
                let attrs: Attrs = same(&line.session.attrs)?;
                let info = SessionInfo::new(SessionId::new(id), &line.session.name);
                Ok(info.with_attrs(recorded(&attrs)))
            })
            .collect::<Result<Vec<_>, LinkError>>()
            .map_err(Refusal::from)
    };
    server
        .and_then(|server| runtime.block_on(read(server)))
        .ok()
}

fn recorded(attrs: &Attrs) -> Vec<(String, String)> {
    let directory = attrs.directory.as_ref().and_then(|path| path.to_str());
    let directory = directory.map(|path| (DIRECTORY.to_owned(), path.to_owned()));
    let repository = attrs.repository.as_ref();
    let repository = repository.map_or_else(Vec::new, |repository| repository.to_attrs());
    directory.into_iter().chain(repository).collect()
}

/// End the session called `name`.
pub(crate) fn close(name: &str, socket: &Path) -> Result<(), String> {
    let (runtime, server) =
        there(socket.to_owned(), false).map_err(|_| "no async runtime".to_owned())?;
    let close = async |mut server: Server| {
        let line = server.known_session(name).await?;
        let key = same(&line.session.key).map_err(LinkError::from)?;
        let close = Request::close(CloseTarget::Session(key), 0);
        server.link.done(&close).await?;
        Ok::<_, Refusal>(())
    };
    let closed = server.and_then(|server| runtime.block_on(close(server)));
    closed.map_err(|why| why.err.message)
}
