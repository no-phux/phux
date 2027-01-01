//! `phux web`: the client in a browser on this computer.
//!
//! This process is the door. It gives out the page, and for each page makes a
//! connection to the server of its own. The server tells who asks by the
//! process that connects, so a page may do what whoever started this may do,
//! and no more: started in a pane, it asks from that pane. That holds because
//! this ends with its terminal, never hands its connection on, and the door
//! looks again at each page.

mod browser;
mod door;
mod page;

pub use page::Page;

use std::io::{self, IsTerminal as _};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use phux_client::blocks::Asker;
use phux_config::machine_policy::MachinePolicy;
use rustix::termios::tcgetsid;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::sleep;

use super::json_err::{Refusal, codes};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};
use browser::Browser;
use door::{Door, Ended};

/// How long the file for the browser stays when no page comes.
const WAY_IN: Duration = Duration::from_secs(60);
/// How often this looks whether its terminal is still there.
const LOOKS: Duration = Duration::from_millis(500);

/// What a door is opened with.
#[expect(missing_debug_implementations, reason = "a page has megabytes")]
pub struct Web {
    /// The server's.
    pub socket: PathBuf,
    /// Whom the server took this process for.
    pub asker: Asker,
    pub page: Result<Page, &'static str>,
    pub session: Option<String>,
    pub port: Option<u16>,
    /// Whether the browser of this computer may be opened.
    pub opens: bool,
}

/// Open the door, and keep it open until somebody ends this or the terminal is
/// gone.
///
/// # Errors
///
/// There is no terminal, a policy names the pages that may come, or nothing can
/// listen.
pub async fn run(web: Web) -> Result<ExitCode, Refusal> {
    may_run(
        has_terminal() && io::stdout().is_terminal(),
        MachinePolicy::read().websocket_origins().is_some(),
    )?;
    // Before anybody can come in.
    let ends = ends().map_err(|why| {
        let why = format!("waiting for signals: {why}");
        Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE)
    })?;
    let page = web.page.map_err(|why| {
        let hint = "a released phux has it; in a checkout, `bun tools/main.ts web-app build DIR` \
                    makes one, and PHUX_WEB_PAGE=DIR names it";
        Refusal::new(codes::CLI_ERROR, why, hint, EXIT_FAILURE)
    })?;
    let secret = secret()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, web.port.unwrap_or(0))).await;
    let listener = listener.map_err(|why| no_port(web.port, &why))?;
    let port = listener
        .local_addr()
        .map_err(|why| no_port(web.port, &why))?;
    let host = port.to_string();
    let address = address(&host, web.session.as_deref(), &secret);

    outln!("{address}");
    info!("whoever has this address can use phux as you, on this computer, until Ctrl-C");
    let is_outside = matches!(web.asker, Asker::NoBlock { .. });
    if !is_outside {
        info!("this runs in a pane, so the page can't agree to what only a person may");
    }
    let browser = (is_outside && web.opens)
        .then(|| Browser::open(&address))
        .flatten();
    let door = Door::new(web.socket, web.asker, host, secret, page, browser);
    let way = Arc::clone(&door);
    tokio::spawn(async move {
        sleep(WAY_IN).await;
        way.close_way();
    });
    let ended = tokio::select! {
        ended = Arc::clone(&door).serve(listener) => Some(ended),
        () = ends => None,
    };
    door.close_way();
    match ended {
        None => Ok(ExitCode::SUCCESS),
        Some(Ended::Listening(why)) => Err(no_port(web.port, &why)),
        Some(Ended::Another) => Err(Refusal::new(
            codes::PERMISSION_DENIED,
            "what started this has ended, so no page may act for it any more",
            "run `phux web` again",
            EXIT_FAILURE,
        )),
    }
}

/// Whether this process session still has the terminal that is its input.
/// It loses it when the shell ends, and when the terminal closes.
fn has_terminal() -> bool {
    tcgetsid(io::stdin()).is_ok()
}

/// Until somebody ends this, or its terminal is gone. A shell tells its
/// background jobs nothing of that, so this looks.
fn ends() -> io::Result<impl Future<Output = ()>> {
    let mut hangup = signal(SignalKind::hangup())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let terminal = async {
        while has_terminal() {
            sleep(LOOKS).await;
        }
    };
    Ok(async move {
        tokio::select! {
            _ = hangup.recv() => {}
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
            () = terminal => {}
        }
    })
}

/// Only a person at a terminal has it, and it ends with that terminal.
fn may_run(is_at_terminal: bool, names_pages: bool) -> Result<(), Refusal> {
    if !is_at_terminal {
        return Err(Refusal::new(
            codes::USAGE_ERROR,
            "phux web runs at a terminal, and ends with it",
            "run it in one; it is no service",
            EXIT_USAGE,
        ));
    }
    if names_pages {
        return Err(Refusal::new(
            codes::PERMISSION_DENIED,
            "this computer's policy says which web pages may use phux, and this is none of them",
            "`phux policy` shows it",
            EXIT_FAILURE,
        ));
    }
    Ok(())
}

fn no_port(port: Option<u16>, why: &io::Error) -> Refusal {
    let what = port.map_or_else(|| "a port".to_owned(), |port| format!("port {port}"));
    let why = format!("listening on {what}: {why}");
    Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE)
}

/// As long as every other secret of phux, in the form that the page expects.
fn secret() -> Result<String, Refusal> {
    use std::fmt::Write as _;
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|why| {
        let why = format!("no random numbers here: {why}");
        Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE)
    })?;
    Ok(bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// The secret stands behind the `#`, which a browser sends to nobody.
fn address(host: &str, session: Option<&str>, secret: &str) -> String {
    let session = session.map_or_else(String::new, |name| format!("?session={}", escaped(name)));
    format!("http://{host}/{session}#token={secret}")
}

fn escaped(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_keeps_its_secret_behind_the_hash() {
        assert_eq!(
            address("127.0.0.1:9", Some("a b&\"#é"), "00"),
            "http://127.0.0.1:9/?session=a%20b%26%22%23%C3%A9#token=00"
        );
        assert_eq!(
            address("127.0.0.1:9", None, "00"),
            "http://127.0.0.1:9/#token=00"
        );
    }

    #[test]
    fn each_secret_is_new_and_whole() -> Result<(), Refusal> {
        let (one, other) = (secret()?, secret()?);
        assert_ne!(one, other);
        assert_eq!(one.len(), 64);
        assert!(one.bytes().all(|byte| byte.is_ascii_hexdigit()));
        Ok(())
    }

    #[test]
    fn it_is_no_service() {
        assert!(may_run(false, false).is_err());
        assert!(may_run(true, false).is_ok());
        assert!(
            may_run(true, true).is_err(),
            "a policy says which pages may"
        );
    }
}
