//! `phux attach` and `phux new` with the terminal UI.

use std::cmp::Reverse;
use std::process::ExitCode;

use phux_client::attach::{AttachError, Dial};
use phux_protocol::v2 as wire;
use phux_protocol::v2::words::Target;
use phux_protocol::wire::frame::AttachTarget;

use super::aim::read;
use super::change::Thing;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::attach::asks::Place;
use crate::commands::attach::far::asked_at;
use crate::commands::attach::{asks, attach, finalize_recording};
use crate::commands::attach_cli::{declare_size_lock, declared_attach_role, plan_rec};
use crate::commands::rec::RecordSpec;
use crate::commands::{AttachArgs, RecOpts};

/// The session of a server that has none.
const FIRST: &str = "main";
/// Set by who wants a session inside a block of its own server.
const ALLOW_NESTED: &str = "PHUX_ALLOW_NESTED";

pub(super) async fn run(server: Server, args: AttachArgs) -> Done {
    asks::set_role(declared_attach_role(args.viewer, args.take));
    look(server, args.session, args.lock_size, &args.rec).await
}

/// For one who names nothing at all.
pub(super) async fn alone(server: Server, rec: &RecOpts) -> Done {
    look(server, None, false, rec).await
}

async fn look(mut server: Server, session: Option<String>, lock_size: bool, rec: &RecOpts) -> Done {
    declare_size_lock(lock_size);
    let rec = match plan_rec(rec) {
        Ok(rec) => rec,
        // It has said why.
        Err(code) => return Ok(code),
    };
    let target = server.target(session).await?;
    server.present(target, rec.as_ref()).await
}

/// A session on another computer.
pub(super) async fn there(
    mut server: Server,
    computer: &str,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> Done {
    asks::set_computer(computer);
    let target = server.target(session).await?;
    server.present(target, rec).await
}

/// This computer has no session called `name`.
pub(crate) fn no_session(name: &str) -> Refusal {
    not_found(name, None)
}

fn not_found(name: &str, there: Option<String>) -> Refusal {
    let code = codes::NO_SUCH_TARGET;
    let Some(computer) = there else {
        let message = format!("there is no session or computer called `{name}`");
        let hint = "`phux ls` lists the sessions, `phux host ls` the computers";
        return Refusal::new(code, message, hint, EXIT_FAILURE);
    };
    let message = format!("there is no session called `{name}` on '{computer}'");
    let hint = format!("`phux ls {computer}` lists them");
    Refusal::new(code, message, hint, EXIT_FAILURE)
}

impl Server {
    async fn target(&mut self, session: Option<String>) -> Result<AttachTarget, Refusal> {
        let Some(name) = session else {
            return Ok(AttachTarget::Last);
        };
        if let Some(known) = self.session(&name).await? {
            return Ok(AttachTarget::ByName(known.session.name.clone()));
        }
        self.place_in_session(&name).await
    }

    /// The session that has the block or the tab that `target` means, where the
    /// attach begins.
    async fn place_in_session(&mut self, target: &str) -> Result<AttachTarget, Refusal> {
        let is_name = matches!(read(target)?.target, Target::Named(_));
        let thing = match self.thing(target).await {
            Err(why) if is_name && why.err.code == codes::NO_SUCH_TARGET => {
                return Err(not_found(target, asked_at(&self.socket)));
            }
            thing => thing?,
        };
        // The records of its session were read to find it.
        let view = self.view()?;
        let place = match thing {
            Thing::Session(_) => None,
            Thing::Tab(key) => view.tabs().position(|tab| tab.key == key).map(Place::Tab),
            // The client knows such a tile by its number there, and only once it has the link.
            Thing::Block(key) if view.block(key).is_some_and(|block| block.borrowed) => {
                let why =
                    format!("{target} runs on another computer, and an attach can't begin there");
                let how = format!("`phux attach {}` shows it", view.session().name);
                return Err(Refusal::new(codes::USAGE_ERROR, why, how, EXIT_USAGE));
            }
            Thing::Block(key) => view.block(key).map(|block| Place::Block(block.alias.0)),
        };
        if let Some(place) = place {
            asks::begin_at(place);
        }
        Ok(AttachTarget::ByName(view.session().name.clone()))
    }

    /// The session for one who names none: the one they were shown last.
    pub(super) async fn last_session(&mut self) -> Result<String, Refusal> {
        let host = self.host().await?;
        let last = shown_last(&host);
        Ok(last.map_or_else(|| FIRST.to_owned(), |session| session.name.clone()))
    }

    /// Refuse to show a session inside a block of the same server, unless its
    /// person has said that they want that.
    pub(super) async fn check_outside(&mut self) -> Result<(), Refusal> {
        if std::env::var_os(ALLOW_NESTED).is_some_and(|value| !value.is_empty()) {
            return Ok(());
        }
        let Some(own) = self.own_block().await? else {
            return Ok(());
        };
        let message = format!("this is already in @{} of that server", own.alias.0);
        let remedy = "switch sessions with the switcher there, or run this elsewhere; \
                      PHUX_ALLOW_NESTED=1 shows it all the same";
        Err(Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_USAGE))
    }

    /// Show a session until the person leaves.
    pub(super) async fn present(mut self, target: AttachTarget, rec: Option<&RecordSpec>) -> Done {
        self.check_outside().await?;
        // The client has a connection of its own.
        let Self { link, socket, .. } = self;
        drop(link);
        let shown = attach(&Dial::uds(&socket), &target, rec, super::old::card(&socket)).await;
        finalize_recording(rec);
        match shown {
            Ok(()) => Ok(ExitCode::SUCCESS),
            // It has been said.
            Err(AttachError::Disconnected) => Ok(ExitCode::FAILURE),
            Err(why) => Err(Refusal::new(
                codes::CLI_ERROR,
                why.to_string(),
                super::LIST,
                EXIT_FAILURE,
            )),
        }
    }
}

/// The session of this host that a person was shown last. Of those that nobody
/// was shown it is the oldest.
pub(super) fn shown_last(host: &wire::HostView) -> Option<&wire::Session> {
    let here = host.sessions.iter().filter(|line| line.host == host.host);
    // The intake is there before anyone made a session.
    let here = here.filter(|line| line.session.key != host.intake || line.blocks > 0);
    let last = here.max_by_key(|line| (line.shown_at, Reverse(line.session.created)));
    last.map(|line| &line.session)
}
