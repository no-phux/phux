//! The unfinished 2.0 terminal UI: one session of a 2.0 server on this
//! machine, drawn in the host's terminal.
//!
//! It attaches, draws the tab's blocks, types, resizes, reads back,
//! copies and detaches. The records are [`phux_client::blocks::Link`]'s, what is on
//! screen is [`phux_client_core::blocks::Own`]'s, and every view is an
//! ordinary terminal drawn by the 1.x renderer. The keys are those of the
//! person's own config, and so are the bar, the dialogs and the command
//! palette. There are no menus yet, and popups are not drawn.
//!
//! A server that goes away is waited for, with everything still on screen. A
//! block that does not run says so, and enter starts it again.

mod acts;
mod away;
mod bar;
mod change;
mod commands;
mod copy;
mod draw;
mod face;
mod keys;
mod look;
mod next;
mod note;
mod open;
mod pane;
mod person;
mod picture;
mod point;
mod run;
mod says;
mod sessions;
mod views;

use std::io::{self, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{FlavorRef, Opaque};
use phux_core::{Attrs, LaunchSpec, SessionKey, SessionLifetime, TerminalLaunch};
use phux_protocol::v2::terminal::{CREATOR, OPTIONS, SHELL};

use crate::attach::outcome::AttachError;

/// How an attach came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Left {
    /// The person detached.
    Detached,
    /// The session has nothing left to show.
    Empty,
    /// The host's terminal is gone, or this process was told to end.
    Told,
    /// No server answers there.
    NoServer,
    /// The server went away and did not come back before the person detached
    /// or it was no longer waited for.
    Away,
}

/// Where the session is, and how long a server that went away is waited for.
#[derive(Debug, Clone)]
pub(super) struct Place {
    socket: PathBuf,
    session: SessionKey,
    patience: Duration,
}

fn broken(why: LinkError) -> AttachError {
    match why {
        LinkError::Io(why) => AttachError::Io(why),
        LinkError::Refused(why) => AttachError::Refused(why),
        other => AttachError::Protocol(other.to_string()),
    }
}

/// The person's shell, in this directory.
fn shell(directory: Option<PathBuf>) -> Result<Opening, AttachError> {
    let name = |why| AttachError::Protocol(format!("{why}"));
    let flavor = FlavorRef {
        creator: CREATOR.parse().map_err(name)?,
        flavor: SHELL.parse().map_err(name)?,
        from: None,
        base: None,
    };
    let launch = LaunchSpec::Terminal(TerminalLaunch {
        cwd: directory,
        ..TerminalLaunch::default()
    });
    let options = Opaque {
        format: OPTIONS.into(),
        bytes: serde_json::to_vec(&launch).map_err(io::Error::from)?.into(),
    };
    Ok(Opening::new(flavor, options))
}

/// Watch a session, and give it this tab if it has none.
async fn join(link: &mut Link, key: SessionKey, tab: &OpenTab) -> Result<(), LinkError> {
    link.watch(key).await?;
    let is_empty = |link: &Link| {
        let view = link.mirror().view();
        view.is_none_or(|view| view.tabs().next().is_none())
    };
    if is_empty(link) {
        link.done(&Request::open_tab(key, None, tab)).await?;
        while is_empty(link) {
            link.next().await?;
        }
    }
    Ok(())
}

/// Attach to the session with this name, and make it, with a shell, if there
/// is none. A server that goes away meanwhile is waited for, `patience` at
/// most.
///
/// # Errors
///
/// [`AttachError`]. The host's terminal is as it was before then too.
pub async fn run(socket: &Path, session: &str, patience: Duration) -> Result<Left, AttachError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(AttachError::NotATty);
    }
    let person = person::Person::read();
    let mut link = match Link::connect(socket, "phux").await {
        Ok(link) => link,
        Err(why) if why.is_lost() => return Ok(Left::NoServer),
        Err(why) => return Err(broken(why)),
    };
    let tab = OpenTab::of(shell(std::env::current_dir().ok())?);
    let ensure = Request::ensure_session(
        session.to_owned(),
        SessionLifetime::Persistent,
        Attrs::default(),
        std::slice::from_ref(&tab),
    );
    let done = link.done(&ensure).await.map_err(broken)?;
    let Some(key) = done.session else {
        return Err(AttachError::Protocol("no session was made".to_owned()));
    };
    let key = SessionKey::from_bytes(*key.as_bytes());
    join(&mut link, key, &tab).await.map_err(broken)?;
    let place = Place {
        socket: socket.to_owned(),
        session: key,
        patience,
    };
    let face = face::Face::new(link, place, person)?;
    Box::pin(face.attach()).await
}
