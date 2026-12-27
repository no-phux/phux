//! What `phux` says of a 1.x server: of one that still runs beside a 2.0 one,
//! and of what the 2.0 one took over from it.

use std::io::IsTerminal as _;
use std::path::Path;

<<<<<<< HEAD
use phux_config::socket::{LINE_ONE_SOCKET, LINE_TWO_SOCKET, default_socket_path, is_line_two};
use phux_server::migrate::Along;
use phux_server::server2::{Came, Old};
||||||| bde7d2f5b
use phux_config::socket::{LINE_ONE_SOCKET, default_socket_path, is_line_two};
use phux_server::migrate::Along;
use phux_server::server2::{Came, Old};
=======
use phux_config::socket::{LINE_ONE_SOCKET, default_socket_path, is_line_two};
use phux_server::migrate::{Along, Newer};
use phux_server::server2::{Came, Old, is_begun, newer};
>>>>>>> origin/bloodtui/switch-d
use serde_json::{Value, json};

use crate::commands::diagnostics::server_pid;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::sh_quote;
use crate::commands::update::handoff::typed_at;
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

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
        hint!(
            "to look at it: `{}`; to end it and them: `{}`",
            typed_at(&old.socket, "attach"),
            typed_at(&old.socket, "server stop")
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

/// The same for the screen of an attach, which covers what was said before it.
/// Once for each such server; one that can't be named by its process is not.
pub(super) fn card(socket: &Path) -> Option<String> {
    let pid = server_pid(&socket.with_file_name(LINE_ONE_SOCKET))?.to_string();
    let told = phux_config::instance::state_dir().join("told-of-old");
    if std::fs::read_to_string(&told).is_ok_and(|known| known == pid) {
        return None;
    }
    let old = Old::beside(socket)?;
    // Told again and again is worse than not at all.
    std::fs::write(&told, pid).ok()?;
    Some(on_card(&old, Came::to(socket).as_ref()))
}

/// The first line is its title.
fn on_card(old: &Old, came: Option<&Came>) -> String {
    let came = came.map_or_else(String::new, |came| {
        format!("\nTheir names, tabs and folders {}.", outcome(came))
    });
    format!(
        "The phux from before 2.0 still runs\nUntil they end, {} stay in it.{came}\n\n\
         To see them:\n  {}\nTo end it and them:\n  {}",
        kept(old),
        typed_at(&old.socket, "attach"),
        typed_at(&old.socket, "server stop")
    )
}

/// `socket` is none of a 2.0 server, and none of a 1.x one that runs.
pub(super) fn no_line_two(socket: &Path) -> Refusal {
    let message = format!("no server running at {}", socket.display());
    let remedy = format!("the socket of a phux server is called `{LINE_TWO_SOCKET}`");
    Refusal::new(codes::NO_SERVER, message, remedy, EXIT_FAILURE)
}

/// The server on that computer speaks 1.x.
pub(super) fn there(computer: Option<&str>) -> Refusal {
    let whose = computer.map_or_else(|| "this server".to_owned(), |name| format!("'{name}'"));
    let message = format!("{whose} runs phux 1.x, and this computer 2.0");
    let remedy = "run `phux update` there";
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// Nobody listens on a socket.
pub(super) fn is_nobody(why: &std::io::Error) -> bool {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    matches!(why.kind(), NotFound | ConnectionRefused)
}

/// No 2.0 server answers on `socket`. Who had a 1.x one is told where their
/// programs are.
pub(super) fn none_answers(socket: &Path) -> Refusal {
    let ensure = typed_at(socket, "server --ensure");
    let starts = format!("`{ensure}` starts a 2.0 server");
    let (message, remedy) = match Old::beside(socket) {
        None => (format!("no server running at {}", socket.display()), starts),
        Some(old) => {
            let ls = typed_at(&old.socket, "ls");
            let remedy = format!("`{ls}` lists what runs there; {starts}");
            (words(&old, server_pid(&old.socket), None), remedy)
        }
    };
    Refusal::new(codes::NO_SERVER, message, remedy, EXIT_FAILURE)
}

/// After an update, while a 1.x server runs.
pub(crate) fn after_update() -> Option<String> {
    let socket = default_socket_path();
    if !is_line_two(&socket) {
        return None;
    }
    let old = Old::beside(&socket)?;
    let at = old.socket.display();
    let runs = words(&old, server_pid(&old.socket), None);
    let (opens, lacks) = if is_begun(&socket) {
        let opens = "opens the 2.0 server that you have, with all that is in it";
        (opens, lacks(&newer(&socket)))
    } else {
        let opens = "starts a new server with your sessions, their tabs and folders";
        (opens, String::new())
    };
    Some(format!(
        "\nThis is phux 2.0. `phux` {opens}.\n\
         Nothing was ended: {runs}.{lacks}\n\
         To go on with them:     phux --socket {at} attach\n\
         To go back to phux 1.x: phux channel stable (your 1.x sessions are as you left them, and \
         what you make in 2.0 stays in 2.0)"
    ))
}

/// What was made in 1.x since, each with the command that opens as much in 2.0.
/// They change nothing that is there.
fn lacks(newer: &[Newer]) -> String {
    let opens: Vec<_> = newer.iter().filter_map(opens_too).collect();
    if opens.is_empty() {
        return String::new();
    }
    format!(
        "\nMade in phux 1.x after 2.0 began, so not in it. For a new shell in the same folder there:\n  {}",
        opens.join("\n  ")
    )
}

/// A program may have said what is in them, so nothing but text gets on the
/// screen.
fn opens_too(tab: &Newer) -> Option<String> {
    let is_text = |text: &&str| !text.contains(char::is_control);
    let name = Some(tab.session.as_str()).filter(is_text).map(sh_quote)?;
    let verb = if tab.is_first {
        "new --json -s"
    } else {
        "spawn --session"
    };
    let folder = tab.folder.as_deref().and_then(Path::to_str).filter(is_text);
    let folder = folder.map_or_else(String::new, |dir| format!(" -c {}", sh_quote(dir)));
    Some(format!("phux {verb} {name}{folder}"))
}

fn many(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

fn words(old: &Old, pid: Option<i32>, came: Option<&Came>) -> String {
    let pid = pid.map_or_else(String::new, |pid| format!(" (pid {pid})"));
    let kept = kept(old);
    let came = came.map_or_else(String::new, |came| {
        format!("; their names, tabs and folders {}", outcome(came))
    });
    format!("a phux 1.x server still runs here{pid}. {kept} stay in it until they end{came}")
}

fn outcome(came: &Came) -> String {
    came.why.as_ref().map_or_else(
        || format!("came along when 2.0 began{}", left(&came.along)),
        |why| format!("did not come along: {why}"),
    )
}

fn kept(old: &Old) -> String {
    old.kept.map_or_else(
        || "its programs".to_owned(),
        |(panes, sessions)| {
            let (panes, sessions) = (
                many(panes as usize, "pane"),
                many(sessions as usize, "session"),
            );
            format!("{panes} in {sessions}")
        },
    )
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
            "until they end; their names, tabs and folders came along when 2.0 began, but not 2 panes on other \
             computers and 1 document or page"
        ));
        Ok(())
    }

    #[test]
    fn what_is_newer_there_has_a_command_that_opens_it_here() {
        let tab = |session: &str, is_first, folder: Option<&str>| Newer {
            session: session.to_owned(),
            is_first,
            folder: folder.map(Into::into),
        };
        assert_eq!(lacks(&[]), "");
        let said = lacks(&[
            tab("api", true, Some("/home/me/my api")),
            tab("api", false, None),
            tab("web", false, Some("/tmp/\u{1b}[2J")),
            tab("\u{1b}[2J", true, None),
        ]);
        let commands: Vec<_> = said.lines().skip(2).map(str::trim).collect();
        assert_eq!(
            commands,
            [
                "phux new --json -s 'api' -c '/home/me/my api'",
                "phux spawn --session 'api'",
                "phux spawn --session 'web'",
            ]
        );
    }

    #[test]
    fn a_card_has_what_came_and_the_commands_to_copy() -> serde_json::Result<()> {
        let mut old = old(Some((30, 4)));
        assert_eq!(
            on_card(&old, None),
            "The phux from before 2.0 still runs\nUntil they end, 30 panes in 4 sessions stay in it.\n\n\
             To see them:\n  phux --socket /run/phux.sock attach\n\
             To end it and them:\n  phux --socket /run/phux.sock server stop"
        );
        old.socket = "/run/my own/phux.sock".into();
        let some = came(Along {
            elsewhere: 2,
            others: 1,
            ..Along::default()
        })?;
        let card = on_card(&old, Some(&some));
        assert!(card.contains(
            "\nTheir names, tabs and folders came along when 2.0 began, but not 2 panes on other \
             computers and 1 document or page.\n\n"
        ));
        assert!(
            card.contains("--socket '/run/my own/phux.sock' attach"),
            "{card}"
        );
        let none = read(json!({ "why": "it is damaged" }))?;
        assert!(on_card(&old, Some(&none)).contains("did not come along: it is damaged."));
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
