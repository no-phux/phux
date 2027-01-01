//! What kind of server runs on a socket, which only its answer says.

use std::path::Path;
use std::time::{Duration, Instant};

use phux_config::socket::{is_line_one, is_line_two};

use super::line::Line;
use super::link::LinkError;
use crate::explain::server_pid;

/// How long one may take to say what it is.
const SAYS_WITHIN: Duration = Duration::from_secs(5);
/// One that hung up may be on its way out, with the next one behind it.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// What this user has running on a socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runs {
    /// Nothing that is this user's, so a 2.0 server may start there.
    Nothing,
    /// A 2.0 server, or a later one.
    Two,
    /// This process, which is a 1.x server or none of phux.
    Other(i32),
}

impl Runs {
    /// Of the two usual names each belongs to one kind, so nobody is asked
    /// there; the 2.0 one is also [`Self::Two`] while no server is up. On any
    /// other socket the process is asked, and one that does not say that it is
    /// a 2.0 server is none.
    #[must_use]
    pub fn at(socket: &Path) -> Self {
        if is_line_two(socket) {
            return Self::Two;
        }
        let until = Instant::now() + SAYS_WITHIN;
        loop {
            let Some(pid) = server_pid(socket) else {
                return Self::Nothing;
            };
            if is_line_one(socket) {
                return Self::Other(pid);
            }
            match says(socket, until) {
                Ok(()) | Err(LinkError::Newer | LinkError::Refused(_)) => return Self::Two,
                Err(why) if why.is_lost() && Instant::now() < until => {
                    std::thread::sleep(LOOK_AGAIN);
                }
                Err(_) => return Self::Other(pid),
            }
        }
    }

    /// Whether someone is there who does not speak 2.0.
    #[must_use]
    pub const fn is_other(self) -> bool {
        matches!(self, Self::Other(_))
    }
}

/// On a thread of its own, since some who ask are in a runtime already.
fn says(socket: &Path, until: Instant) -> Result<(), LinkError> {
    let greet = async {
        let left = until.saturating_duration_since(Instant::now());
        let line = tokio::time::timeout(left, Line::connect(socket, "phux")).await;
        line.map_err(|_| LinkError::Silent(SAYS_WITHIN))?.map(drop)
    };
    let asks = || {
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        runtime.enable_all().build()?.block_on(greet)
    };
    std::thread::scope(|all| all.spawn(asks).join())
        .unwrap_or_else(|_| Err(LinkError::Nonsense("nobody asked".to_owned())))
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn a_name_of_ones_own_says_nothing_until_someone_answers() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let at = |name: &str| dir.path().join(name);
        assert_eq!(Runs::at(&at("phux2.sock")), Runs::Two);
        assert_eq!(Runs::at(&at("phux.sock")), Runs::Nothing);
        assert_eq!(Runs::at(&at("s")), Runs::Nothing);
        let me = i32::try_from(std::process::id()).unwrap();
        let _old = UnixListener::bind(at("phux.sock"))?;
        assert_eq!(Runs::at(&at("phux.sock")), Runs::Other(me), "not asked");
        Ok(())
    }

    #[test]
    fn who_talks_of_something_else_is_no_server() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("s");
        let web = UnixListener::bind(&socket)?;
        std::thread::spawn(move || {
            for call in web.incoming().flatten() {
                let mut call = call;
                let _ = call.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
                std::mem::forget(call);
            }
        });
        let me = i32::try_from(std::process::id()).unwrap();
        assert_eq!(Runs::at(&socket), Runs::Other(me));
        Ok(())
    }
}
