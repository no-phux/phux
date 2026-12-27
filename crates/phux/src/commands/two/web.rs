//! `phux web`: the client in a browser on this computer.
//!
//! This process is the door. It gives out the page, and for each page makes a
//! connection to the server of its own. The server tells who asks by the
//! process that connects, so a page may do what whoever started this may do,
//! and no more: started in a pane, it asks from that pane. That holds because
//! this never leaves its terminal and never hands its connection on.

mod browser;
mod door;
mod page;

use std::io::{self, IsTerminal as _};
use std::net::Ipv4Addr;
use std::process::ExitCode;

use phux_client::blocks::Asker;
use phux_config::machine_policy::MachinePolicy;
use tokio::net::TcpListener;

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes};
use crate::commands::WebArgs;
use browser::Browser;
use door::Door;
use page::Page;

pub(super) async fn run(two: Two, args: WebArgs) -> Done {
    may_run(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        MachinePolicy::read().websocket_origins().is_some(),
    )?;
    let page = Page::here().map_err(|why| {
        let hint = "a released phux has it; in a checkout, `bun tools/main.ts web-app build DIR` \
                    makes one, and PHUX_WEB_PAGE=DIR names it";
        Refusal::new(codes::CLI_ERROR, why, hint, EXIT_FAILURE)
    })?;
    let secret = secret()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, args.port.unwrap_or(0))).await;
    let listener = listener.map_err(|why| no_port(args.port, &why))?;
    let port = listener
        .local_addr()
        .map_err(|why| no_port(args.port, &why))?;
    let host = port.to_string();
    let address = address(&host, args.session.as_deref(), &secret);

    outln!("{address}");
    info!("whoever has this address can use phux as you, on this computer, until Ctrl-C");
    let is_outside = matches!(two.link.asker(), Asker::NoBlock { .. });
    if !is_outside {
        info!("this runs in a pane, so the page can't agree to what only a person may");
    }
    let browser = (is_outside && !args.no_open)
        .then(|| Browser::open(&address))
        .flatten();
    let door = Door::new(two.socket.clone(), host, secret, page, browser);
    // The door makes connections of its own.
    drop(two);
    tokio::select! {
        why = door.serve(listener) => Err(no_port(args.port, &why)),
        _ = tokio::signal::ctrl_c() => Ok(ExitCode::SUCCESS),
    }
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
    fn each_secret_is_new_and_whole() {
        let (one, other) = (secret().unwrap(), secret().unwrap());
        assert_ne!(one, other);
        assert_eq!(one.len(), 64);
        assert!(one.bytes().all(|byte| byte.is_ascii_hexdigit()));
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
