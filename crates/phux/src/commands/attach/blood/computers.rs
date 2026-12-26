//! What the client is told of other computers.

use std::ffi::OsString;

use phux_tui::attach::hosts;

use super::super::far;

/// The computers that the person can go to from this one, by a way through the
/// server here, and back.
pub(super) fn others(host: &[OsString]) -> Vec<OsString> {
    let mut names = far::all_linked();
    if let Some(at) = host.get(1).filter(|_| !names.is_empty()) {
        names.retain(|name| at != name.as_str());
        names.push(hosts::LOCAL_HOST.to_owned());
    }
    let each = names.into_iter();
    each.flat_map(|name| ["--linked".into(), name.into()])
        .collect()
}

/// What the client is told of a server on another machine: its name, how it
/// is reached, and whether this machine's ssh-agent is served to it.
pub(super) fn host_arguments((label, through): (String, &str)) -> Vec<OsString> {
    let name = match hosts::recorded_origin() {
        Some(hosts::AttachOrigin::Remote(name)) => Some(name),
        _ => None,
    };
    let forwards_agent = name.as_ref().is_some_and(|name| {
        phux_config::loader::load().is_ok_and(|config| {
            (config.remote.iter()).any(|entry| entry.name == *name && entry.forward_agent)
        })
    });
    let mut args: Vec<OsString> = vec![
        "--host".into(),
        name.unwrap_or(label).into(),
        "--transport".into(),
        through.into(),
    ];
    if forwards_agent {
        args.push("--agent".into());
    }
    args
}
