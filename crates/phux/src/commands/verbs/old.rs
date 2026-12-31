//! What `phux` says of a 1.x server: of one that still runs beside a 2.0 one,
//! and of what the 2.0 one took over from it.

use std::collections::BTreeSet;
use std::io::IsTerminal as _;
use std::path::Path;

use phux_client::blocks::Runs;
use phux_config::socket::{LINE_ONE_SOCKET, default_socket_path};
use phux_protocol::text::is_unseen;
use phux_server::migrate::{Along, Newer};
use phux_server::server::{Came, Old, is_begun, newer, session_names};
use serde_json::{Value, json};

use crate::commands::attach::far;
use crate::commands::diagnostics::server_pid;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::own_program::{self, FAR_WAY};
use crate::commands::update::handoff::{typed, typed_at};
use crate::commands::{service, sh_quote};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// So many tabs are named after an update.
const NAMED: usize = 20;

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
        if own_program::reaches(&old.socket) {
            hint!(
                "to look at it: `{}`; to end it and them: `{}`",
                typed_at(&old.socket, "attach"),
                typed_at(&old.socket, "server stop")
            );
        } else {
            hint!("{FAR_WAY}");
        }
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
    let is_reached = own_program::reaches(&old.socket);
    Some(on_card(&old, Came::to(socket).as_ref(), is_reached))
}

/// The first line is its title.
fn on_card(old: &Old, came: Option<&Came>, is_reached: bool) -> String {
    let came = came.map_or_else(String::new, |came| {
        format!("\nTheir names, tabs and folders {}.", outcome(came))
    });
    let ways = if is_reached {
        format!(
            "To see them:\n  {}\nTo end it and them:\n  {}",
            typed_at(&old.socket, "attach"),
            typed_at(&old.socket, "server stop")
        )
    } else {
        "To see them, with phux 1.x:\n  phux channel stable\nTo come back here:\n  phux channel blood"
            .to_owned()
    };
    format!(
        "The phux from before 2.0 still runs\nUntil they end, {} stay in it.{came}\n\n{ways}",
        kept(old)
    )
}

/// `socket` is the place of a 1.x server, and none runs.
pub(super) fn no_line_two(socket: &Path) -> Refusal {
    let message = format!("no server running at {}", socket.display());
    let remedy = format!(
        "a socket called `{LINE_ONE_SOCKET}` is one of phux 1.x; leave it out, or name another"
    );
    Refusal::new(codes::NO_SERVER, message, remedy, EXIT_FAILURE)
}

/// The server on that computer speaks 1.x.
pub(super) fn there(computer: Option<&str>) -> Refusal {
    let whose = computer.map_or_else(|| "this server".to_owned(), |name| format!("'{name}'"));
    let message = format!("{whose} runs phux 1.x, and this computer 2.0");
    let remedy = if computer.is_some() {
        "run `phux update` there; until then `phux attach --ssh USER@HOST` goes to it"
    } else {
        "run `phux update` there"
    };
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// The server that was asked is of 2.0 too, and could not read a request that
/// has something newer in it, such as a new option.
pub(super) fn older() -> Refusal {
    older_at(far::asked().as_deref())
}

/// The same of the server on that computer, or with none of the one here.
pub(super) fn older_at(computer: Option<&str>) -> Refusal {
    let (whose, remedy) = computer.map_or_else(
        || {
            (
                "the server".to_owned(),
                "`phux upgrade` replaces it, and what runs in it goes on",
            )
        },
        |name| (format!("phux on '{name}'"), "run `phux update` there"),
    );
    let message = format!(
        "{whose} is older than this phux and does not know all that was asked, so nothing was done"
    );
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
        None => {
            let message = format!("no server running at {}", socket.display());
            if let Some(failed) = service::failed(socket) {
                let why = failed.why.map_or_default(|why| format!(": {why}"));
                let unit = failed.unit;
                let message = format!("{message}; its service {unit} failed{why}");
                let looks = format!(
                    "`journalctl --user -u {unit}` and `phux service logs` say more; {starts}"
                );
                (message, looks)
            } else {
                let remedy = far::by_number().map_or(starts, str::to_owned);
                (message, remedy)
            }
        }
        Some(old) => {
            let remedy = if own_program::reaches(&old.socket) {
                let ls = typed_at(&old.socket, "ls");
                format!("`{ls}` lists what runs there; {starts}")
            } else {
                format!("{FAR_WAY}; {starts}")
            };
            (words(&old, server_pid(&old.socket), None), remedy)
        }
    };
    Refusal::new(codes::NO_SERVER, message, remedy, EXIT_FAILURE)
}

/// After an update, while a 1.x server runs.
pub(crate) fn after_update() -> Option<String> {
    let socket = default_socket_path();
    if Runs::at(&socket).is_other() {
        return None;
    }
    let old = Old::beside(&socket)?;
    let goes_on = if own_program::reaches(&old.socket) {
        let attach = typed_at(&old.socket, "attach");
        format!("\nTo go on with them:     {attach}")
    } else {
        String::new()
    };
    let runs = words(&old, server_pid(&old.socket), None);
    let (opens, lacks) = if is_begun(&socket) {
        let opens = "opens the 2.0 server that you have, with all that is in it";
        let lacks = lacks(&newer(&socket), session_names(&socket), &socket);
        (opens, lacks)
    } else {
        let opens = "starts a new server with your sessions, their tabs and folders";
        (opens, String::new())
    };
    Some(format!(
        "\nThis is phux 2.0. In a new terminal `phux` {opens}.\n\
         Nothing was ended: {runs}.{lacks}{goes_on}\n\
         To go back to phux 1.x: phux channel stable (your 1.x sessions are as you left them, and \
         what you make in 2.0 stays in 2.0)"
    ))
}

/// What only 1.x has, each with the command that opens as much in the 2.0
/// server on `socket`, which `has` these sessions. It changes nothing there.
fn lacks(newer: &[Newer], mut has: BTreeSet<String>, socket: &Path) -> String {
    let opens = |tab| opens_too(tab, &mut has, socket);
    let opens: Vec<_> = newer.iter().filter_map(opens).collect();
    if opens.is_empty() {
        return String::new();
    }
    let more = match opens.len().saturating_sub(NAMED) {
        0 => String::new(),
        more => format!("\n  and {more} more"),
    };
    format!(
        "\nOnly in phux 1.x. For a new shell in the same folder in 2.0:\n  {}{more}",
        opens[..opens.len().min(NAMED)].join("\n  ")
    )
}

/// A program may have said what is in them, so nothing that would hide what
/// the command is gets on the screen. It names the server: in a pane of the old
/// one it would go there.
fn opens_too(tab: &Newer, has: &mut BTreeSet<String>, socket: &Path) -> Option<String> {
    let is_text = |text: &&str| !text.contains(is_unseen);
    let name = Some(tab.session.as_str()).filter(is_text)?;
    let verb = if has.insert(name.to_owned()) {
        "new --json -s"
    } else {
        "spawn --session"
    };
    let folder = tab.folder.as_deref().and_then(Path::to_str).filter(is_text);
    let folder = folder.map_or_else(String::new, |dir| format!(" -c {}", sh_quote(dir)));
    let words = format!("{verb} {}{folder}", sh_quote(name));
    Some(typed(socket, false, &words))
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

    /// As the server says it, which knows nothing of the option.
    #[test]
    fn an_older_server_of_2_0_is_named_as_that() {
        let failed = phux_protocol::v2::server::Failed {
            request_id: Some(1),
            code: phux_protocol::wire::frame::ErrorCode::Unsupported,
            message: "this build does not know a field in Op".to_owned(),
            refusal: None,
            outcome: None,
            operation: None,
        };
        let why = phux_client::blocks::LinkError::Refused(failed.into());
        assert!(why.to_string().contains("older than this phux"), "{why}");
        let refusal = Refusal::from(why);
        assert_eq!(refusal.err.code, codes::UNSUPPORTED_SERVER);
        assert!(refusal.err.message.contains("older than this phux"));
        assert_ne!(refusal.err.remedy, "");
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
        let tab = |session: &str, folder: Option<&str>| Newer {
            session: session.to_owned(),
            folder: folder.map(Into::into),
        };
        let lacks = |newer: &[Newer]| {
            let has = BTreeSet::from(["web".to_owned()]);
            lacks(newer, has, Path::new("/run/phux2.sock"))
        };
        assert_eq!(lacks(&[]), "");
        let said = lacks(&[
            tab("api", Some("/home/me/my api")),
            tab("api", None),
            tab("web", Some("/tmp/\u{1b}[2J")),
            tab("\u{202e}bew", None),
        ]);
        let commands: Vec<_> = said.lines().skip(2).map(str::trim).collect();
        assert_eq!(
            commands,
            [
                "phux --socket /run/phux2.sock new --json -s 'api' -c '/home/me/my api'",
                "phux --socket /run/phux2.sock spawn --session 'api'",
                "phux --socket /run/phux2.sock spawn --session 'web'",
            ]
        );
        let many = lacks(&vec![tab("web", None); NAMED + 2]);
        assert!(many.ends_with("\n  and 2 more"), "{many}");
    }

    #[test]
    fn a_card_has_what_came_and_the_commands_to_copy() -> serde_json::Result<()> {
        let mut old = old(Some((30, 4)));
        assert_eq!(
            on_card(&old, None, true),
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
        let card = on_card(&old, Some(&some), true);
        assert!(card.contains(
            "\nTheir names, tabs and folders came along when 2.0 began, but not 2 panes on other \
             computers and 1 document or page.\n\n"
        ));
        assert!(
            card.contains("--socket '/run/my own/phux.sock' attach"),
            "{card}"
        );
        let none = read(json!({ "why": "it is damaged" }))?;
        let far = on_card(&old, Some(&none), false);
        assert!(far.contains("did not come along: it is damaged."));
        assert!(far.contains("\n  phux channel stable\n"), "{far}");
        assert!(!far.contains("--socket"), "nothing gets there: {far}");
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
