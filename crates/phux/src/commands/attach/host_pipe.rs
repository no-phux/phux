//! `phux host-pipe`: a registered host's server behind a socket that a client
//! listens on, as the Blood desktop app does: it only speaks to sockets, and
//! routes, pins, tokens and keys stay in this process.
//!
//! It calls at once, and says in one line whether it reached the server:
//! empty when it did, and the frames follow, or else `sign-in WHY`, `refused
//! WHY` or `lost WHY`. It carries one connection and ends with it. ssh may
//! find out only later that it cannot get there; the line then comes in
//! place of the server's first frame.
//!
//! A client that comes back by itself starts nothing there. It asks for that
//! when a person opens the computer.
//!
//! Without a socket it only opens the way, from a terminal in which ssh may
//! ask. The way stays open a while for the pipes that come after it.

use std::path::Path;
use std::process::ExitCode;

use phux_client::attach::AttachError;
use phux_client::attach::{Dial, NoServer};
use phux_client_runtime::Target;
use phux_client_runtime::connection::{NO_SERVER, ssh_batch_control_options, ssh_program};
use phux_client_runtime::session::Session;
use tokio::io::AsyncWriteExt as _;
use tokio::net::UnixStream;

use super::far::none_runs;
use super::lost::Lost;

pub(crate) fn run(host: &str, socket: Option<&Path>, no_server: NoServer) -> ExitCode {
    let runtime = match crate::commands::cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    let Some(socket) = socket else {
        return runtime.block_on(sign_in(host));
    };
    let said = runtime.block_on(async {
        let near = std::os::unix::net::UnixStream::connect(socket)?;
        near.set_nonblocking(true)?;
        let mut last = UnixStream::from_std(near.try_clone()?)?;
        let why = match reach(host, no_server).await {
            Ok((dial, beside, session)) => {
                last.write_all(b"\n").await?;
                let ended = session.relay(UnixStream::from_std(near)?, beside).await;
                match ended.failure {
                    Some(failure) if !ended.answered => {
                        told(host, &dial, AttachError::from(failure))
                    }
                    _ => return Ok(()),
                }
            }
            Err(why) => why,
        };
        last.write_all(format!("{why}\n").as_bytes()).await
    });
    if let Err(why) = said {
        error!("host-pipe: {}: {why}", socket.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn sign_in(host: &str) -> ExitCode {
    let dial = match resolve(host) {
        Ok(target) => plan(&target).await,
        Err(why) => Err(why),
    };
    let failed = match dial {
        Ok(Dial::Ssh { destination, .. }) => tokio::process::Command::new(ssh_program())
            .args(ssh_batch_control_options())
            .args(["-f", "-N", "--", &destination])
            .status()
            .await
            .map_or_else(
                |why| Some(why.to_string()),
                |status| (!status.success()).then(|| "ssh could not sign in".to_owned()),
            ),
        Ok(dial) => Box::pin(Session::dial(&dial))
            .await
            .err()
            .map(|why| why.to_string()),
        Err(why) => Some(why),
    };
    failed.map_or(ExitCode::SUCCESS, |why| {
        error!("{host}: {why}");
        ExitCode::FAILURE
    })
}

/// The name may have been typed in a window, where no shell has read it.
fn resolve(host: &str) -> Result<Target, String> {
    plain(host)?;
    super::far::target(host)
}

async fn plan(target: &Target) -> Result<Dial, String> {
    let dial = target.plan().await?;
    if let Dial::Ssh { destination, .. } = &dial {
        plain(destination)?;
    }
    Ok(dial)
}

/// Refuse what ssh could read as an option, or a `ProxyCommand` with `%h` or
/// `%r` in it could hand to a shell.
fn plain(name: &str) -> Result<(), String> {
    let rest = name.strip_prefix("ssh://").unwrap_or(name);
    let option = rest.split('@').any(|part| part.starts_with('-'));
    let shell = |c: char| c.is_control() || c.is_whitespace() || "'`\"$\\;&<>|(){}*?!".contains(c);
    if rest.is_empty() || option || rest.contains(shell) {
        return Err(format!(
            "{} is not the name or address of a computer",
            crate::output::quoted(name)
        ));
    }
    Ok(())
}

/// A connection on which nothing was said yet, and where a 2.0 server is while a
/// 1.x one has its port; or the line that says why there is none.
async fn reach(host: &str, no_server: NoServer) -> Result<(Dial, Option<Target>, Session), String> {
    let target = resolve(host).map_err(|why| line("refused", &why))?;
    let dial = plan(&target).await.map_err(|why| line("lost", &why))?;
    let dial = dial.without_a_server(no_server);
    let beside = target.beside_old();
    match Box::pin(Session::dial_or_beside(&dial, beside.as_ref())).await {
        Ok(session) => Ok((dial, beside, session)),
        Err(failure) => Err(told(host, &dial, AttachError::from(failure))),
    }
}

fn told(host: &str, dial: &Dial, failure: AttachError) -> String {
    let said = failure.to_string();
    if said.contains(NO_SERVER) {
        return format!("lost {}", none_runs(host, &said));
    }
    match Lost::of(dial, failure) {
        Some(Lost::HostKey(why)) => line("sign-in", &why),
        // ssh's own last line; hints for a terminal are before it.
        Some(Lost::SignIn(why)) => line("sign-in", why.lines().last().unwrap_or_default()),
        Some(Lost::Refused(why)) => line("refused", &why.to_string()),
        _ => line("lost", &said),
    }
}

/// What ssh says has several lines, and the person reads it as one.
fn line(how: &str, why: &str) -> String {
    let words: Vec<&str> = why.split_whitespace().collect();
    format!("{how} {}", words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ssh() -> Dial {
        Dial::Ssh {
            destination: "box".into(),
            remote_phux: "phux".into(),
            no_server: NoServer::Start,
            askpass: None,
        }
    }

    #[test]
    fn a_name_is_no_option_and_no_command() {
        for good in [
            "box",
            "me@box",
            "ssh://me@box:2222",
            "fd7a::1",
            "[::1]:22",
            "a-b_c.d",
        ] {
            assert_eq!(plain(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            "ssh://",
            "-oProxyCommand=id",
            "ssh://-oProxyCommand=id",
            "me@-F/tmp/x",
            "ssh://-l@box",
            "a;id",
            "$(id)",
            "`id`",
            "a|id",
            "a b",
            "a\nb",
            "a'b",
        ] {
            assert!(plain(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_what_a_person_can_mend_asks_for_one() {
        let denied = "a hint\nme@box: Permission denied (publickey,password).";
        let said = told("box", &ssh(), AttachError::Connect(denied.into()));
        assert_eq!(
            said,
            "sign-in me@box: Permission denied (publickey,password)."
        );
        let away = AttachError::Unreachable("no route to host".into());
        assert!(told("box", &ssh(), away).starts_with("lost "));
    }
}
