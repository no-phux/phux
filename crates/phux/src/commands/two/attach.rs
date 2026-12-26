//! `phux attach` and `phux new` with the terminal UI, on a 2.0 server.

use std::process::ExitCode;
use std::time::Duration;

use phux_tui::attach::driver::blocks::{Left, run as show};

use super::{Done, EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE, LIST, Refusal, Two, codes, without};
use crate::commands::AttachArgs;
use crate::output::quoted;

/// How long a server that goes away is waited for.
const AWAY: Duration = Duration::from_secs(30);
/// The session of a server that has none.
const FIRST: &str = "main";

pub(super) async fn run(mut two: Two, args: AttachArgs) -> Done {
    without(&[
        ("--viewer", args.viewer),
        ("--take", args.take),
        ("--lock-size", args.lock_size),
        ("--rec", args.rec.rec.is_some()),
    ])?;
    let name = match args.session {
        Some(name) => two.known_session(&name).await?.session.name.clone(),
        None => two.only_session().await?,
    };
    two.show_session(&name).await
}

/// For one who names nothing at all.
pub(super) async fn alone(mut two: Two, rec: bool) -> Done {
    without(&[("--rec", rec)])?;
    let name = two.only_session().await?;
    two.show_session(&name).await
}

impl Two {
    /// The session for one who names none.
    pub(super) async fn only_session(&mut self) -> Result<String, Refusal> {
        let host = self.link.host().await?;
        let here = host.sessions.iter().filter(|line| line.host == host.host);
        // The intake is there before anyone made a session.
        let mut here = here.filter(|line| line.session.key != host.intake || line.blocks > 0);
        match (here.next(), here.next()) {
            (None, _) => Ok(FIRST.to_owned()),
            (Some(one), None) => Ok(one.session.name.clone()),
            (Some(_), Some(_)) => {
                let message = "there are several sessions; name one";
                Err(Refusal::new(
                    codes::AMBIGUOUS_TARGET,
                    message,
                    LIST,
                    EXIT_USAGE,
                ))
            }
        }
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

    /// Show a session, made with a shell if there is none, until the person
    /// leaves.
    pub(super) async fn show_session(mut self, name: &str) -> Done {
        self.check_outside().await?;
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
