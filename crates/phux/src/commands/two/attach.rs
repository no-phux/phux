//! `phux attach` and `phux new` with the terminal UI, on a 2.0 server.

use std::cmp::Reverse;
use std::process::ExitCode;
use std::time::Duration;

#[cfg(feature = "blood-tui")]
use phux_client::attach::{AttachEnd, AttachError, Dial};
use phux_protocol::v2 as wire;
use phux_protocol::wire::frame::{AttachTarget, RolePolicy};
use phux_tui::attach::driver::blocks::{Left, run as show};
use phux_tui::attach::hosts::{AttachOrigin, set_attach_origin};
use phux_tui::attach::{attach_role, set_attach_role};

use super::{Done, EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE, Refusal, Two, codes, without};
use crate::commands::attach::far::asked_at;
#[cfg(feature = "blood-tui")]
use crate::commands::attach::{attach_in_blood, finalize_recording, report_attach_end};
use crate::commands::attach_cli::{declare_size_lock, declared_attach_role, plan_rec};
use crate::commands::rec::RecordSpec;
use crate::commands::{AttachArgs, RecOpts};
use crate::output::quoted;

/// How long a server that goes away is waited for.
const AWAY: Duration = Duration::from_secs(30);
/// The session of a server that has none.
const FIRST: &str = "main";

pub(super) async fn run(two: Two, args: AttachArgs) -> Done {
    set_attach_role(declared_attach_role(args.viewer, args.take));
    look(two, args.session, args.lock_size, &args.rec).await
}

/// For one who names nothing at all.
pub(super) async fn alone(two: Two, rec: &RecOpts) -> Done {
    look(two, None, false, rec).await
}

async fn look(mut two: Two, session: Option<String>, lock_size: bool, rec: &RecOpts) -> Done {
    drop(declare_size_lock(lock_size));
    let rec = match plan_rec(rec) {
        Ok(rec) => rec,
        // It has said why.
        Err(code) => return Ok(code),
    };
    let target = two.target(session).await?;
    two.present(target, rec.as_ref(), lock_size).await
}

/// A session on another computer.
pub(super) async fn there(
    mut two: Two,
    computer: &str,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> Done {
    set_attach_origin(AttachOrigin::Remote(computer.to_owned()));
    let target = two.target(session).await?;
    two.present(target, rec, false).await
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

impl Two {
    async fn target(&mut self, session: Option<String>) -> Result<AttachTarget, Refusal> {
        let Some(name) = session else {
            return Ok(AttachTarget::Last);
        };
        let Some(known) = self.session(&name).await? else {
            return Err(not_found(&name, asked_at(&self.socket)));
        };
        Ok(AttachTarget::ByName(known.session.name.clone()))
    }

    /// The session for one who names none: the one they were shown last.
    pub(super) async fn last_session(&mut self) -> Result<String, Refusal> {
        let host = self.host().await?;
        let last = shown_last(&host);
        Ok(last.map_or_else(|| FIRST.to_owned(), |session| session.name.clone()))
    }

    /// Refuse to show a session inside a block of the same server.
    pub(super) async fn check_outside(&mut self) -> Result<(), Refusal> {
        let Some(own) = self.own_block().await? else {
            return Ok(());
        };
        let message = format!("this is already in @{} of that server", own.alias.0);
        let remedy = "switch sessions with the switcher there, or run this elsewhere";
        Err(Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_USAGE))
    }

    /// Show a session until the person leaves.
    pub(super) async fn present(
        mut self,
        target: AttachTarget,
        rec: Option<&RecordSpec>,
        lock_size: bool,
    ) -> Done {
        self.check_outside().await?;
        #[cfg(feature = "blood-tui")]
        {
            // That UI has a connection of its own.
            let Self { link, json, socket } = self;
            drop(link);
            let card = || super::old::card(&socket);
            let dial = Dial::uds(&socket);
            if let Some(end) = attach_in_blood(&dial, &target, rec, card).await {
                finalize_recording(rec);
                return over(end);
            }
            let link = super::connect(&socket).await?;
            self = Self { link, json, socket };
        }
        without(&[
            ("--viewer", attach_role() == RolePolicy::VIEWER, ""),
            ("--take", attach_role() == RolePolicy::TAKEOVER, ""),
            ("--lock-size", lock_size, ""),
            (
                "--rec",
                rec.is_some(),
                "`phux rec --help` says how to record a block",
            ),
        ])?;
        let name = match target {
            AttachTarget::ByName(name) => name,
            _ => self.last_session().await?,
        };
        self.show_in_rust(&name).await
    }

    /// Show a session, made with a shell if there is none, in the Rust UI.
    async fn show_in_rust(self, name: &str) -> Done {
        // The UI has a connection of its own, which it opens again when the
        // server comes back.
        let Self { socket, link, .. } = self;
        drop(link);
        let left = Box::pin(show(&socket, name, AWAY))
            .await
            .map_err(|why| Refusal::new(codes::CLI_ERROR, why.to_string(), "", EXIT_FAILURE))?;
        let name = quoted(name);
        match left {
            Left::Detached => info!("detached from {name}; it goes on"),
            Left::Empty => info!("nothing is left in {name}"),
            Left::Ended => info!("{name} has ended"),
            Left::Told => {}
            Left::NoServer | Left::Away => {
                let message = format!("the server is away; the tabs and panes of {name} are kept");
                let remedy = "start it, and attach again";
                let code = codes::SERVER_DISCONNECTED;
                return Err(Refusal::new(code, message, remedy, EXIT_UNREACHABLE));
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// How the Blood UI ended.
#[cfg(feature = "blood-tui")]
fn over(end: Result<AttachEnd, AttachError>) -> Done {
    match end {
        Ok(end) => {
            report_attach_end(end);
            Ok(ExitCode::SUCCESS)
        }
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

/// The session of this host that a person was shown last. Of those that nobody
/// was shown it is the oldest.
pub(super) fn shown_last(host: &wire::HostView) -> Option<&wire::Session> {
    let here = host.sessions.iter().filter(|line| line.host == host.host);
    // The intake is there before anyone made a session.
    let here = here.filter(|line| line.session.key != host.intake || line.blocks > 0);
    let last = here.max_by_key(|line| (line.shown_at, Reverse(line.session.created)));
    last.map(|line| &line.session)
}
