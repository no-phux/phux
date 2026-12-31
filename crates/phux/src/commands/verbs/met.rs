//! Meeting a server, and what a person is told when it was not met.

use std::io;
use std::path::Path;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_client::contract::socket_denied_remedy;
use phux_config::socket::{ANOTHER_PATH, not_a_socket};
use phux_core::SessionKey;
use tokio::time::error::Elapsed;
use tokio::time::{Instant, sleep, timeout};

use super::{BACK_WITHIN, LOOK_AGAIN, Server, answers_within, connect, greeted, old};
use crate::commands::attach::far;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::update::handoff::typed_at;
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE};

/// How long another computer may be away: longer than an upgrade or a restart
/// takes, of the server there or of the one here that it is linked to.
const FAR_BACK_WITHIN: Duration = Duration::from_secs(60);
/// Between two tries to reach it. While a computer that joined this one is
/// away, the server here says so at once.
const PAUSE: Duration = Duration::from_millis(500);

impl Server {
    /// Connect once more, after the server was replaced, and watch what was
    /// watched. Where a verb waits for something, another computer may first
    /// have to come back; whoever has less time may drop this.
    pub(super) async fn again(&mut self) -> Result<(), Refusal> {
        let watched = self.link.watched();
        self.link = self.reached(self.back_by()).await?;
        if let Some(session) = watched {
            self.keep(session).await?;
        }
        Ok(())
    }

    /// Keep the records of the session with this key. Each server that answers
    /// may be replaced before it has said them.
    pub(super) async fn keep(&mut self, session: SessionKey) -> Result<(), Refusal> {
        let until = self.back_by();
        loop {
            match self.link.watch(session).await {
                Err(why) if why.is_lost() && Instant::now() < until => {
                    sleep(LOOK_AGAIN).await;
                    self.link = self.reached(until).await?;
                }
                watched => return Ok(watched?),
            }
        }
    }

    fn back_by(&self) -> Instant {
        let most = if self.is_patient() {
            FAR_BACK_WITHIN
        } else {
            BACK_WITHIN
        };
        Instant::now() + most
    }

    fn is_patient(&self) -> bool {
        self.waits && far::is_way(&self.socket)
    }

    /// The server that answers now, or until then where that is waited for.
    async fn reached(&self, until: Instant) -> Result<Link, Refusal> {
        while self.is_patient() && Instant::now() < until {
            let within = answers_within();
            match timeout(within, Box::pin(greeted(&self.socket))).await {
                Ok(Ok(link)) => return Ok(link.answers_within(within)),
                Err(_) | Ok(Err(LinkError::Io(_) | LinkError::Over(_) | LinkError::Silent(_))) => {
                    sleep(PAUSE).await;
                }
                // Its socket goes when the way is given up for good. What is
                // wrong is said below.
                Ok(Err(_)) => break,
            }
        }
        Box::pin(connect(&self.socket)).await
    }
}

pub(super) async fn connect_within(socket: &Path, within: Duration) -> Result<Link, Refusal> {
    let met = match tokio::time::timeout(within, greeted(socket)).await {
        Ok(Err(why)) if why.is_lost() && far::is_old(socket).await => Ok(Err(LinkError::Old)),
        met => met,
    };
    judged(socket, within, met)
}

/// What a person is told when a server was not met.
pub(super) fn judged(
    socket: &Path,
    within: Duration,
    met: Result<Result<Link, LinkError>, Elapsed>,
) -> Result<Link, Refusal> {
    let why = match met {
        Ok(Ok(link)) => return Ok(link.answers_within(within)),
        Ok(Err(LinkError::Old)) => old::there(far::asked_at(socket).or_else(far::asked).as_deref()),
        Ok(Err(why @ LinkError::Newer)) => why.into(),
        Ok(Err(why @ LinkError::NotLetIn(_))) => {
            far::asked_at(socket).map_or_else(|| why.into(), |asked| far::not_let_in(&asked))
        }
        Ok(Err(LinkError::Unreached(_))) if let Some(what) = not_a_socket(socket) => {
            Refusal::new(codes::NO_SERVER, what, ANOTHER_PATH, EXIT_FAILURE)
        }
        Ok(Err(LinkError::Unreached(why))) if old::is_nobody(&why) && !far::is_way(socket) => {
            old::none_answers(socket)
        }
        // One runs there, as far as this can tell.
        Ok(Err(LinkError::Unreached(why))) if why.kind() == io::ErrorKind::PermissionDenied => {
            let forbids = "a sandbox may forbid it: allow this socket there, or run phux outside";
            let remedy = socket_denied_remedy(&why, socket).unwrap_or_else(|| forbids.to_owned());
            let message = format!("phux may not open the socket {}: {why}", socket.display());
            Refusal::new(codes::TRANSPORT, message, remedy, EXIT_FAILURE)
        }
        // A 1.x phux is never started in its place.
        Ok(Err(why)) => Refusal::new(
            codes::NO_SERVER,
            format!("no phux 2.0 server answers at {}: {why}", socket.display()),
            look(socket),
            EXIT_FAILURE,
        ),
        Err(_) => Refusal::new(
            codes::TIMEOUT,
            {
                let server = far::asked_at(socket).map_or_else(
                    || format!("the server at {}", socket.display()),
                    |asked| format!("the computer '{asked}'"),
                );
                format!("{server} did not answer within {} s", within.as_secs_f64())
            },
            look(socket),
            EXIT_UNREACHABLE,
        ),
    };
    Err(why)
}

/// What finds out why a server that is there is not met.
fn look(socket: &Path) -> String {
    if far::is_way(socket) {
        return "`phux host ls` says how each computer is".to_owned();
    }
    let doctor = typed_at(socket, "doctor");
    format!("`{doctor}` looks for what is wrong")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It is there, and to repair the way to it would not help.
    #[test]
    fn a_key_that_is_taken_back_late_is_told_from_a_server_that_is_gone() {
        let socket = Path::new("/nowhere/taken-back.sock");
        far::way_of_test(socket, "box");
        let met = Ok(Err(LinkError::NotLetIn("it is revoked".to_owned())));
        let refusal = judged(socket, Duration::ZERO, met).unwrap_err();
        let said = refusal.err.message;
        assert!(said.contains("doesn't take this computer's key"), "{said}");
        assert!(said.contains("'box'"), "{said}");
    }

    /// The socket of the way there is phux's own, and gone with the command.
    #[tokio::test]
    async fn a_computer_that_is_silent_is_named() {
        let socket = Path::new("/nowhere/silent.sock");
        far::way_of_test(socket, "box");
        let late = tokio::time::timeout(Duration::ZERO, std::future::pending::<()>()).await;
        let met = Err(late.unwrap_err());
        let refusal = judged(socket, Duration::from_secs(10), met).unwrap_err();
        let said = refusal.err.message;
        assert_eq!(said, "the computer 'box' did not answer within 10 s");
    }
}
