//! What `phux` says of a 1.x server: of one that still runs beside a 2.0 one,
//! and of what the 2.0 one took over from it.

use std::io::IsTerminal as _;
use std::path::Path;

use phux_server::migrate::Along;
use phux_server::server2::{Came, Old};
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

/// What came along from it, for a document. Null when there was nothing.
pub(super) fn came(socket: &Path) -> Value {
    Came::to(socket).map_or(Value::Null, |came| {
        json!({
            "sessions": came.along.sessions,
            "tabs": came.along.tabs,
            "panes": came.along.panes,
            "left": { "elsewhere": came.along.elsewhere, "others": came.along.others },
            "why_nothing": came.why,
        })
    })
}

/// Say it to a person, beside what they asked for. Of a server that is gone
/// they hear once.
pub(super) fn say(socket: &Path) {
    let came = Came::to(socket);
    // A script is no person, and would hear it each time.
    let is_new = came.as_ref().is_some_and(|came| !came.is_said) && std::io::stderr().is_terminal();
    if let Some(old) = Old::beside(socket) {
        warn!("{}", words(&old, server_pid(&old.socket), came.as_ref()));
        let at = old.socket.display();
        hint!(
            "to look at it: `phux --socket {at} attach`; to end it and them: `phux --socket {at} \
             server stop`"
        );
    } else if let Some(came) = came.as_ref().filter(|_| is_new) {
        info!("{}", alone(came));
    }
    if let Some(came) = came.filter(|_| is_new) {
        if came.why.is_some() {
            hint!("to try again: `phux server stop`, then `phux server restore --from-1x`");
        }
        came.say(socket);
    }
}

fn many(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

fn words(old: &Old, pid: Option<i32>, came: Option<&Came>) -> String {
    let pid = pid.map_or_else(String::new, |pid| format!(" (pid {pid})"));
    let kept = old.kept.map_or_else(
        || "its programs".to_owned(),
        |(panes, sessions)| {
            let (panes, sessions) = (
                many(panes as usize, "pane"),
                many(sessions as usize, "session"),
            );
            format!("{panes} in {sessions}")
        },
    );
    let came = came.map_or_else(String::new, |came| {
        let what = came.why.as_ref().map_or_else(
            || format!("came along{}", left(&came.along)),
            |why| format!("did not come along: {why}"),
        );
        format!("; their names, tabs and folders {what}")
    });
    format!("a phux 1.x server still runs here{pid}. {kept} stay in it until they end{came}")
}

/// The same when that server is gone.
fn alone(came: &Came) -> String {
    let along = &came.along;
    came.why.as_ref().map_or_else(
        || {
            format!(
                "{} of phux 1.x came along, with {} and {}{}",
                many(along.sessions, "session"),
                many(along.tabs, "tab"),
                many(along.panes, "pane"),
                left(along)
            )
        },
        |why| format!("your sessions of phux 1.x did not come along: {why}"),
    )
}

/// What did not come, after what did.
fn left(along: &Along) -> String {
    let parts = [
        (
            along.elsewhere,
            "pane on another computer",
            "panes on other computers",
        ),
        (along.others, "document or page", "documents or pages"),
    ];
    let parts = parts.iter().filter(|(count, ..)| *count > 0);
    let parts: Vec<_> = parts
        .map(|(count, one, more)| format!("{count} {}", if *count == 1 { one } else { more }))
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    format!(", but not {}", parts.join(" and "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old(kept: Option<(u32, u32)>) -> Old {
        Old {
            socket: "/run/phux.sock".into(),
            kept,
        }
    }

    fn came(along: Along) -> serde_json::Result<Came> {
        read(json!({ "along": along }))
    }

    /// As the server wrote it down.
    fn read(came: Value) -> serde_json::Result<Came> {
        serde_json::from_value(came)
    }

    #[test]
    fn it_says_what_is_left_there() -> serde_json::Result<()> {
        assert_eq!(
            words(&old(Some((3, 1))), Some(7), None),
            "a phux 1.x server still runs here (pid 7). 3 panes in 1 session stay in it until they end"
        );
        assert!(words(&old(None), None, None).contains("its programs stay"));
        let some = came(Along {
            elsewhere: 2,
            others: 1,
            ..Along::default()
        })?;
        assert!(words(&old(None), None, Some(&some)).ends_with(
            "until they end; their names, tabs and folders came along, but not 2 panes on other \
             computers and 1 document or page"
        ));
        Ok(())
    }

    #[test]
    fn it_says_what_came_from_one_that_is_gone() -> serde_json::Result<()> {
        let all = came(Along {
            sessions: 12,
            tabs: 30,
            panes: 1,
            ..Along::default()
        })?;
        assert_eq!(
            alone(&all),
            "12 sessions of phux 1.x came along, with 30 tabs and 1 pane"
        );
        let none = read(json!({ "why": "it is damaged" }))?;
        assert!(alone(&none).ends_with("did not come along: it is damaged"));
        Ok(())
    }
}
