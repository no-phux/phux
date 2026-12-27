//! What the client is told of other computers.

use std::ffi::OsString;

use super::super::{asks, far};

/// The name of this computer, for the client. It stands for the socket here
/// also when an added computer has it.
const HERE: &str = "local";

/// What `phux` is run with to be on `session` at `host`. Without a session it is
/// the last one there.
pub(super) fn attach_to(host: &str, session: &str) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["attach".into()];
    if host == HERE {
        let socket = phux_config::socket::default_socket_path();
        args.extend(["--socket".into(), socket.into()]);
    } else {
        args.extend(["--remote".into(), host.into()]);
    }
    if !session.is_empty() {
        args.push(session.into());
    }
    args
}

/// The computers that the person can go to from this one, by a way through the
/// server here, and back.
pub(super) fn others(host: &[OsString]) -> Vec<OsString> {
    let mut names = far::all_linked();
    if let Some(at) = host.get(1).filter(|_| !names.is_empty()) {
        names.retain(|name| at != name.as_str());
        names.push(HERE.to_owned());
    }
    let each = names.into_iter();
    each.flat_map(|name| ["--linked".into(), name.into()])
        .collect()
}

/// What the client is told of a server on another machine: its name, how it
/// is reached, and whether this machine's ssh-agent is served to it.
pub(super) fn host_arguments((label, through): (String, &str)) -> Vec<OsString> {
    let name = asks::computer();
    let forwards_agent = name.is_some_and(|name| {
        phux_config::loader::load().is_ok_and(|config| {
            (config.remote.iter()).any(|entry| entry.name == name && entry.forward_agent)
        })
    });
    let mut args: Vec<OsString> = vec![
        "--host".into(),
        name.map_or(label, str::to_owned).into(),
        "--transport".into(),
        through.into(),
    ];
    if forwards_agent {
        args.push("--agent".into());
    }
    args
}

#[cfg(test)]
mod tests {
    use super::attach_to;

    #[test]
    fn this_computer_is_its_socket_and_another_one_its_name() {
        assert_eq!(attach_to("local", "work")[..2], ["attach", "--socket"]);
        assert_eq!(attach_to("local", "work")[3], "work");
        assert_eq!(
            attach_to("mini", "me"),
            ["attach", "--remote", "mini", "me"]
        );
        assert_eq!(attach_to("mini", ""), ["attach", "--remote", "mini"]);
    }
}
