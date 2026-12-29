//! A QUIC host that went silent may only have stopped phux: a closed UDP
//! port answers nothing, but TCP to the same port is refused at once by a
//! host that is up. That answer turns "did not answer" into
//! [`NOT_LISTENING`].

use std::time::Duration;

use super::{ConnectionEnd, Target, Transport};
use crate::dial::CHECK_HOST;
use crate::reconnect::NOT_LISTENING;

/// A refusal is one round trip; an unreachable host never answers.
const PROBE: Duration = Duration::from_secs(1);

/// A native client joins this thread on drop. Don't make it wait for
/// the diagnostic TCP connection after a failed QUIC attempt.
pub(super) async fn explain(
    target: &Target,
    end: ConnectionEnd,
    close: &mut tokio::sync::watch::Receiver<bool>,
) -> ConnectionEnd {
    tokio::select! {
        biased;
        () = super::closed(close) => ConnectionEnd::Closed,
        end = diagnose(target, end) => end,
    }
}

/// `end`, reworded when its host answered a TCP probe.
// ponytail: a network that drops UDP but passes TCP also reads as stopped;
// a server-side TCP beacon would tell those apart.
pub(in crate::connection) async fn diagnose(target: &Target, end: ConnectionEnd) -> ConnectionEnd {
    let ConnectionEnd::Dropped(Some(why)) = &end else {
        return end;
    };
    let Transport::Quic(authority) = &target.transport else {
        return end;
    };
    // A relay route's address is the relay's, not the host's.
    if target.tls_server_name.is_some() || !silent(why) {
        return end;
    }
    let Some((host, port)) = authority.rsplit_once(':') else {
        return end;
    };
    let Ok(port) = port.parse() else { return end };
    let probe = tokio::time::timeout(
        PROBE,
        phux_dial::network::tcp("quic", host.trim_matches(['[', ']']), port),
    );
    let up = match probe.await {
        Ok(Ok(_)) => true,
        Ok(Err(error)) => error.kind() == std::io::ErrorKind::ConnectionRefused,
        Err(_) => false,
    };
    if up {
        // It is up: nobody is to check that.
        let why = why.strip_suffix(CHECK_HOST).unwrap_or(why);
        ConnectionEnd::Dropped(Some(format!("{} {NOT_LISTENING} ({why})", target.name)))
    } else {
        end
    }
}

fn silent(why: &str) -> bool {
    let lower = why.to_ascii_lowercase();
    ["did not answer", "timed out"]
        .iter()
        .any(|w| lower.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dial::timed_out;

    fn silence(target: &Target) -> ConnectionEnd {
        ConnectionEnd::Dropped(Some(timed_out(&target.name, Duration::from_secs(15))))
    }

    fn said(end: ConnectionEnd) -> String {
        match end {
            ConnectionEnd::Dropped(Some(why)) => why,
            other => panic!("unexpected end: {other:?}"),
        }
    }

    #[tokio::test]
    async fn close_preempts_the_diagnostic_even_when_the_host_can_answer() {
        let target = Target::quic("127.0.0.1:8788");
        let (_sender, mut close) = tokio::sync::watch::channel(true);
        assert!(matches!(
            explain(&target, silence(&target), &mut close).await,
            ConnectionEnd::Closed
        ));
    }

    #[tokio::test]
    async fn a_refused_tcp_probe_names_the_stopped_server() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("free port")
            .port();
        let mut target = Target::quic(format!("127.0.0.1:{port}"));
        target.name = "mini".to_owned();
        let why = said(diagnose(&target, silence(&target)).await);
        assert_eq!(
            why,
            format!("mini {NOT_LISTENING} (mini did not answer within 15s)")
        );
    }

    #[tokio::test]
    async fn an_unanswered_probe_or_another_failure_keeps_its_words() {
        // TEST-NET-1 never answers, or the route to it is refused outright.
        let mut target = Target::quic("192.0.2.1:8788");
        target.name = "mini".to_owned();
        let why = said(diagnose(&target, silence(&target)).await);
        assert!(!why.contains(NOT_LISTENING), "{why}");
        let closed = ConnectionEnd::Dropped(Some("mini closed the connection".to_owned()));
        assert_eq!(
            said(diagnose(&target, closed).await),
            "mini closed the connection"
        );
    }
}
