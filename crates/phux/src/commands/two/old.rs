//! What `phux` says of a 1.x server that still runs beside a 2.0 one.

use std::path::Path;

#[cfg(feature = "blood-tui")]
use phux_config::socket::LINE_ONE_SOCKET;
use phux_server::server2::Old;
use serde_json::{Value, json};

use crate::commands::diagnostics::server_pid;

/// For a document. Null when there is none.
pub(super) fn document(socket: &Path) -> Value {
    Old::beside(socket).map_or(Value::Null, |old| {
        json!({
            "socket": old.socket.display().to_string(),
            "pid": server_pid(&old.socket),
            "panes": old.kept.map(|(panes, _)| panes),
            "sessions": old.kept.map(|(_, sessions)| sessions),
        })
    })
}

/// The same for the screen of an attach, which covers what was said before it.
/// Once for each such server; one that can't be named by its process is not.
#[cfg(feature = "blood-tui")]
pub(super) fn card(socket: &Path) -> Option<String> {
    let pid = server_pid(&socket.with_file_name(LINE_ONE_SOCKET))?.to_string();
    let told = phux_config::instance::state_dir().join("told-of-old");
    if std::fs::read_to_string(&told).is_ok_and(|known| known == pid) {
        return None;
    }
    let old = Old::beside(socket)?;
    // Told again and again is worse than not at all.
    std::fs::write(&told, pid).ok()?;
    Some(on_card(&old))
}

#[cfg(feature = "blood-tui")]
fn on_card(old: &Old) -> String {
    let phux = format!("phux --socket {}", old.socket.display());
    format!(
        "The phux from before still runs\n{} stay in it until they end.\n\n\
         To see them:\n  {phux} attach\nTo end it and them:\n  {phux} server stop",
        kept(old)
    )
}

/// Say it to a person, beside what they asked for.
pub(super) fn say(socket: &Path) {
    if let Some(old) = Old::beside(socket) {
        warn!("{}", words(&old, server_pid(&old.socket)));
        hint!(
            "to end it and them: `phux --socket {} server stop`",
            old.socket.display()
        );
    }
}

fn words(old: &Old, pid: Option<i32>) -> String {
    let pid = pid.map_or_else(String::new, |pid| format!(" (pid {pid})"));
    let kept = kept(old);
    format!("a phux 1.x server still runs here{pid}. {kept} stay in it until they end")
}

fn kept(old: &Old) -> String {
    let many = |count: u32, what: &str| match count {
        1 => format!("1 {what}"),
        count => format!("{count} {what}s"),
    };
    old.kept.map_or_else(
        || "its programs".to_owned(),
        |(panes, sessions)| format!("{} in {}", many(panes, "pane"), many(sessions, "session")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_left_there() {
        let old = |kept| Old {
            socket: "/run/phux.sock".into(),
            kept,
        };
        assert_eq!(
            words(&old(Some((3, 1))), Some(7)),
            "a phux 1.x server still runs here (pid 7). 3 panes in 1 session stay in it until they end"
        );
        assert!(words(&old(None), None).contains("its programs stay"));
        #[cfg(feature = "blood-tui")]
        assert_eq!(
            on_card(&old(Some((30, 4)))),
            "The phux from before still runs\n30 panes in 4 sessions stay in it until they end.\n\n\
             To see them:\n  phux --socket /run/phux.sock attach\n\
             To end it and them:\n  phux --socket /run/phux.sock server stop"
        );
    }
}
