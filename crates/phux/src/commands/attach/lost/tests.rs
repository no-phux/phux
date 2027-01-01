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
