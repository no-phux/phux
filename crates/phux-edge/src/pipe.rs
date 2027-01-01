//! The way from a program here to the server of another computer, which needs no
//! server here. Routes, pins, tokens and keys stay in this process; the program
//! has a socket, where the frames are.
//!
//! It calls at once, and says in one line whether it reached the server:
//! empty when it did, and the frames follow, or else `sign-in WHY`, `refused
//! WHY` or `lost WHY`. It carries one connection and ends with it. ssh may
//! find out only later that it cannot get there; the line then comes in
//! place of the server's first frame.

use std::io;
use std::os::unix::net::UnixStream as Near;

use phux_client_runtime::connection::{
    Final, NO_SERVER, none_runs, ssh_batch_control_options, ssh_program,
};
use phux_client_runtime::dial::{Dial, NoServer};
use phux_client_runtime::session::{Session, SessionError};
use phux_client_runtime::{Target, TlsClientIdentity, Transport};
use phux_config::toml_registry::reject_duplicate_names;
use tokio::io::AsyncWriteExt as _;
use tokio::net::UnixStream;

/// Carry the connection of `near` to the server of `host`.
///
/// # Errors
///
/// `near` can't be told how it went.
pub async fn carry(host: &str, near: Near, no_server: NoServer) -> io::Result<()> {
    over(host, reach(host, no_server), near).await
}

/// The same, over a dial that was planned, or the reason why there is none.
///
/// # Errors
///
/// As [`carry`].
pub async fn carry_dial(host: &str, dial: Result<Dial, String>, near: Near) -> io::Result<()> {
    let reached = async {
        let dial = dial.map_err(|why| line("refused", &why))?;
        if let Dial::Ssh { destination, .. } = &dial {
            plain(destination).map_err(|why| line("refused", &why))?;
        }
        match Box::pin(Session::dial(&dial)).await {
            Ok(session) => Ok((dial, None, session)),
            Err(failure) => Err(told(host, &dial, &failure)),
        }
    };
    over(host, reached, near).await
}

/// A connection on which nothing was said yet, how it was dialed, and where else
/// there may be a 2.0 server.
type Reached = (Dial, Option<Target>, Session);

async fn over(
    host: &str,
    reached: impl Future<Output = Result<Reached, String>>,
    near: Near,
) -> io::Result<()> {
    near.set_nonblocking(true)?;
    let mut last = UnixStream::from_std(near.try_clone()?)?;
    let why = match reached.await {
        Ok((dial, beside, session)) => {
            last.write_all(b"\n").await?;
            let ended = session.relay(UnixStream::from_std(near)?, beside).await;
            match ended.failure {
                Some(failure) if !ended.answered => told(host, &dial, &failure),
                _ => return Ok(()),
            }
        }
        Err(why) => why,
    };
    last.write_all(format!("{why}\n").as_bytes()).await
}

/// Only open the way to `host`, from a terminal in which ssh may ask. It stays
/// open a while for whoever comes after it.
///
/// # Errors
///
/// Why it is not open, for a person.
pub async fn sign_in(host: &str) -> Result<(), String> {
    match plan(&resolve(host)?).await? {
        Dial::Ssh { destination, .. } => {
            let signed_in = tokio::process::Command::new(ssh_program())
                .args(ssh_batch_control_options())
                .args(["-f", "-N", "--", &destination])
                .status()
                .await
                .map_err(|why| why.to_string())?;
            if !signed_in.success() {
                return Err("ssh could not sign in".to_owned());
            }
        }
        dial => {
            let session = Box::pin(Session::dial(&dial)).await;
            session.map_err(|why| why.to_string())?;
        }
    }
    Ok(())
}

/// Where `computer` is reached: through the server here, or as it was added.
///
/// # Errors
///
/// Nobody knows it, or what it is reached with can't be read.
pub fn target(computer: &str) -> Result<Target, String> {
    if let Some(linked) = linked(computer) {
        return Ok(linked);
    }
    let mut target = Target::resolve(computer, None)?;
    // One without a certificate of its own is shown that of the environment.
    if matches!(target.transport, Transport::Quic(_) | Transport::Ws(_))
        && target.client_identity == TlsClientIdentity::None
    {
        target.client_identity =
            phux_dial::tls::client_identity_from_env().map_err(|why| why.to_string())?;
    }
    Ok(target)
}

/// The way to `computer` through the server here, when it has linked it
/// (`[[satellites]]`) and passes connections on, which the server does.
#[must_use]
pub fn linked(computer: &str) -> Option<Target> {
    let socket = phux_config::socket::default_socket_path();
    all_linked()
        .iter()
        .any(|name| name == computer)
        .then(|| Target::uds(socket).behind(computer.to_owned()))
}

/// The names of all of them.
#[must_use]
pub fn all_linked() -> Vec<String> {
    let all = phux_config::loader::load().map_or_else(|_| Vec::new(), |config| config.satellites);
    if reject_duplicate_names(all.iter().map(|one| one.name.as_str()), "satellite").is_err() {
        return Vec::new();
    }
    let all = all.into_iter().filter(|one| one.enabled);
    all.map(|one| one.name).collect()
}

/// The name may have been typed in a window, where no shell has read it.
fn resolve(host: &str) -> Result<Target, String> {
    plain(host)?;
    target(host)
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
            phux_protocol::text::quoted(name)
        ));
    }
    Ok(())
}

/// A connection on which nothing was said yet, and where a 2.0 server is while a
/// 1.x one has its port; or the line that says why there is none.
async fn reach(host: &str, no_server: NoServer) -> Result<Reached, String> {
    let target = resolve(host).map_err(|why| line("refused", &why))?;
    let dial = plan(&target).await.map_err(|why| line("lost", &why))?;
    let dial = dial.without_a_server(no_server);
    match Box::pin(Session::dial(&dial)).await {
        Ok(session) => Ok((dial, target.beside_old(), session)),
        Err(failure) => Err(told(host, &dial, &failure)),
    }
}

fn told(host: &str, dial: &Dial, failure: &SessionError) -> String {
    let said = failure.to_string();
    if said.contains(NO_SERVER) {
        return format!("lost {}", none_runs(host, &said));
    }
    match dial.is_final(failure) {
        Some(Final::HostKey(remedy)) => line("sign-in", &remedy),
        // ssh's own last line; hints for a terminal are before it.
        Some(Final::SignIn) => line("sign-in", said.lines().last().unwrap_or_default()),
        Some(Final::Refused) => line("refused", &said),
        None => line("lost", &said),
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
        let said = told("box", &ssh(), &SessionError::Connect(denied.into()));
        assert_eq!(
            said,
            "sign-in me@box: Permission denied (publickey,password)."
        );
        let away = SessionError::Unreachable("no route to host".into());
        assert!(told("box", &ssh(), &away).starts_with("lost "));
    }
}
