//! `phux host-pipe`: a registered host's server behind a socket that a client
//! listens on, as the Blood desktop app does: it only speaks to sockets, and
//! routes, pins, tokens and keys stay in this process.
//!
//! It calls at once, and says in one line whether it reached the server:
//! empty when it did, and the frames follow, or else `sign-in WHY`, `refused
//! WHY` or `lost WHY`. It carries one connection and ends with it.

use std::path::Path;
use std::process::ExitCode;

use phux_client::attach::AttachError;
use phux_client::attach::Dial;
use phux_client_runtime::Target;
use phux_client_runtime::session::Session;
use tokio::io::AsyncWriteExt as _;
use tokio::net::UnixStream;

use super::reconnect::{ProbeAttempt, verdict};

pub(crate) fn run(host: &str, socket: &Path) -> ExitCode {
    let runtime = match crate::commands::cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    let said = runtime.block_on(async {
        let mut near = UnixStream::connect(socket).await?;
        match reach(host).await {
            Ok(session) => {
                near.write_all(b"\n").await?;
                session.relay(near).await;
                Ok(())
            }
            Err(why) => near.write_all(format!("{why}\n").as_bytes()).await,
        }
    });
    if let Err(why) = said {
        error!("host-pipe: {}: {why}", socket.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// A connection on which nothing was said yet, or the line that says why not.
async fn reach(host: &str) -> Result<Session, String> {
    let target = Target::resolve(host, None).map_err(|why| line("refused", &why))?;
    let dial = target.plan().await.map_err(|why| line("lost", &why))?;
    Box::pin(Session::dial(&dial))
        .await
        .map_err(|failure| told(&dial, AttachError::from(failure)))
}

fn told(dial: &Dial, failure: AttachError) -> String {
    let said = failure.to_string();
    match verdict(dial, failure) {
        ProbeAttempt::HostKey(why) | ProbeAttempt::SignIn(why) => line("sign-in", &why),
        ProbeAttempt::Refused(why) => line("refused", &why.to_string()),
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
            askpass: None,
        }
    }

    #[test]
    fn only_what_a_person_can_mend_asks_for_one() {
        let denied = "me@box: Permission denied\n(publickey,password).";
        let said = told(&ssh(), AttachError::Connect(denied.into()));
        assert!(said.starts_with("sign-in "), "{said}");
        assert!(!said.contains('\n'), "{said}");
        let away = AttachError::Unreachable("no route to host".into());
        assert!(told(&ssh(), away).starts_with("lost "));
    }
}
