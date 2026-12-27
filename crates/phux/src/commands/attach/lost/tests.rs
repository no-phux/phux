use std::path::Path;

use phux_client::attach::{AttachError, Dial, NoServer};

use super::Lost;

fn ssh() -> Dial {
    Dial::Ssh {
        destination: "box".to_owned(),
        remote_phux: "phux".to_owned(),
        no_server: NoServer::Start,
        askpass: None,
    }
}

/// A try that failed on a host key or a sign-in ends the wait; one that did
/// not reach the host does not, so a network that is down heals by itself.
#[test]
fn an_ssh_refusal_is_final_and_a_network_is_waited_out() {
    let connect = |said: &str| Lost::of(&ssh(), AttachError::Connect(said.to_owned()));
    let denied = "me@box: Permission denied (publickey).";
    let declined = "sign_and_send_pubkey: signing failed for ED25519-SK \"me@mac\" from agent: \
                    agent refused operation";
    for sign_in in [denied, declined] {
        assert!(matches!(connect(sign_in), Some(Lost::SignIn(said)) if said.contains(sign_in)));
    }
    assert!(matches!(
        connect("Host key verification failed."),
        Some(Lost::HostKey(_))
    ));
    for down in [
        "ssh: connect to host box port 22: No route to host",
        "kex_exchange_identification: read: Connection reset by peer",
    ] {
        assert!(connect(down).is_none(), "{down}");
    }
    assert!(Lost::of(&ssh(), AttachError::Disconnected).is_none());
}

#[test]
fn the_person_hears_what_to_do() {
    let here = Dial::uds(Path::new("/run/phux.sock"));
    for (lost, dial, first, remedy) in [
        (
            Lost::SocketGone,
            &here,
            "the server shut down (its socket is gone) and is not restarting",
            "phux doctor",
        ),
        (
            Lost::TimedOut,
            &here,
            "the server did not come back within 10s — it may have crashed",
            "server log: ",
        ),
        (
            Lost::TimedOut,
            &ssh(),
            "the server did not come back within 60s — it may have crashed",
            "phux doctor",
        ),
        (
            Lost::Refused(AttachError::Connect("401".to_owned())),
            &ssh(),
            "the server refused the reconnect: transport connect error: 401",
            "phux host add",
        ),
        (
            Lost::HostKey("remove it with `ssh-keygen -R box`".to_owned()),
            &ssh(),
            "ssh refused the host's key, so phux cannot log in again",
            "ssh-keygen -R box",
        ),
        (
            Lost::SignIn("Permission denied".to_owned()),
            &ssh(),
            "the ssh sign-in was refused or cancelled, so phux stopped trying",
            "attach again",
        ),
    ] {
        let lines = lost.lines(dial);
        assert_eq!(lines[0], first);
        assert!(lines.iter().any(|line| line.contains(remedy)), "{lines:?}");
    }
}
