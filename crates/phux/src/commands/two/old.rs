//! What `phux` says of a 1.x server that still runs beside a 2.0 one.

use std::path::Path;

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
    let many = |count: u32, what: &str| match count {
        1 => format!("1 {what}"),
        count => format!("{count} {what}s"),
    };
    let pid = pid.map_or_else(String::new, |pid| format!(" (pid {pid})"));
    let kept = old.kept.map_or_else(
        || "its programs".to_owned(),
        |(panes, sessions)| format!("{} in {}", many(panes, "pane"), many(sessions, "session")),
    );
    format!("a phux 1.x server still runs here{pid}. {kept} stay in it until they end")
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
    }
}
