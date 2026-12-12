use super::*;
use crate::keys::Shortcut;
use crate::test_support::server::bare_session;

/// What queued scripts heard, in order.
type Heard = std::sync::Arc<std::sync::Mutex<Vec<Answer>>>;

/// The answers queued scripts hear, gathered, and a reply maker.
fn replies() -> (Heard, impl Fn() -> Reply) {
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = heard.clone();
    let reply = move || -> Reply {
        let sink = sink.clone();
        Box::new(move |result| sink.lock().unwrap().push(result))
    };
    (heard, reply)
}

/// A window connected to an embedded runtime, listing `sessions`.
fn connected(sessions: &[(u32, &str)]) -> Desk {
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(std::sync::Arc::new(phux_client_runtime::Runtime::embedded(
        phux_client_runtime::control::ControlOptions::default(),
    )));
    list(&mut desk, sessions);
    desk
}

fn list(desk: &mut Desk, sessions: &[(u32, &str)]) {
    let sessions = sessions
        .iter()
        .map(|(id, name)| bare_session(*id, name))
        .collect();
    desk.connection.topology = Some(crate::desk::topology(sessions, Vec::new()));
}

fn session(id: u32, name: &str) -> Session {
    Session {
        id: id.to_string(),
        name: name.to_owned(),
    }
}

/// A script that launched the app waits for the server's sessions,
/// then each command is answered: done, or why it couldn't be.
#[test]
fn scripts_wait_for_the_sessions_then_answer() {
    let mut desk = crate::test_support::window();
    let tx = &mut Tx::default();
    let (heard, reply) = replies();
    desk.queue_script(
        Request::Show {
            session: Some("work".to_owned()),
        },
        reply(),
    );
    assert!(!desk.follow_scripts(0.0, tx), "no sessions known yet");
    assert!(heard.lock().unwrap().is_empty(), "still waiting");
    assert_eq!(desk.features.opened.scripts.len(), 1);

    list(&mut desk, &[(1, "work")]);
    assert!(desk.follow_scripts(1.0, tx));
    // The test window has no server connection: the command can't be
    // done, and the script hears so rather than success.
    assert_eq!(
        *heard.lock().unwrap(),
        [Err("phux isn't connected to its server.".to_owned())]
    );
    assert!(desk.features.opened.scripts.is_empty());
    assert!(!desk.follow_scripts(2.0, tx), "once");
}

/// Connected, a command is done or the script hears why not: a session
/// that isn't there, or a tab the window couldn't create.
#[test]
fn a_connected_script_hears_what_failed() {
    let mut desk = connected(&[(1, "work")]);
    let tx = &mut Tx::default();
    let show = |name: &str| Request::Show {
        session: Some(name.to_owned()),
    };
    assert_eq!(
        desk.scripted(&show("work"), tx).unwrap_err(),
        "phux couldn't show session work.",
        "an unattached session cannot be shown"
    );
    assert_eq!(
        desk.scripted(&show("missing"), tx).unwrap_err(),
        "No session is named missing."
    );
    // Nothing attached: the window can't create the tab, and the
    // script hears the window's own error line.
    let run = Request::Run {
        line: "make".to_owned(),
        folder: None,
    };
    assert_eq!(
        desk.scripted(&run, tx).unwrap_err(),
        "The new pane didn't start: that session is gone."
    );
    // A folder here, while the window shows another machine.
    desk.machines.current = Some("other".to_owned());
    let at = Request::NewSession {
        name: None,
        folder: Some(std::env::temp_dir()),
    };
    assert!(desk.scripted(&at, tx).unwrap_err().contains("another host"));
}

/// `perform` runs a palette command the way its menu item does.
#[test]
fn perform_runs_the_palette_command() {
    let mut desk = connected(&[(1, "work")]);
    let tx = &mut Tx::default();
    assert!(!desk.inbox.open);
    let ran = desk.scripted(&Request::Perform(Shortcut::Inbox), tx);
    assert!(matches!(ran, Ok(Ran::Done(None))), "{ran:?}");
    assert!(desk.inbox.open, "the Inbox command ran");
}

/// `new session` answers once the server lists the session it asked
/// for, with that session, so the script can use it straight away; a
/// session never listed is the script's error.
#[test]
fn a_new_session_is_answered_once_it_is_listed() {
    let mut desk = connected(&[(1, "work")]);
    let tx = &mut Tx::default();
    let (heard, reply) = replies();
    let asked = |reply: Reply, clock: f64| Script {
        request: Request::NewSession {
            name: Some("qual-as".to_owned()),
            folder: None,
        },
        reply: Some(reply),
        since: Some(clock),
        creating: Some("qual-as".to_owned()),
        showing: None,
    };
    desk.features.opened.scripts.push(asked(reply(), 0.0));
    assert!(!desk.follow_scripts(1.0, tx));
    assert!(heard.lock().unwrap().is_empty(), "waits for the listing");
    list(&mut desk, &[(1, "work"), (7, "qual-as")]);
    assert!(desk.follow_scripts(2.0, tx));
    assert_eq!(*heard.lock().unwrap(), [Ok(Some(session(7, "qual-as")))]);

    list(&mut desk, &[(1, "work")]);
    desk.features.opened.scripts.push(asked(reply(), 10.0));
    assert!(!desk.follow_scripts(10.0 + PATIENCE - 1.0, tx));
    assert!(desk.follow_scripts(10.0 + PATIENCE, tx));
    assert_eq!(
        heard.lock().unwrap()[1],
        Err("phux asked for session qual-as, but its server never listed it.".to_owned())
    );
}

/// A session the window couldn't ask for is the script's error at once:
/// here the embedded runtime, with no server, refuses the creation.
#[test]
fn a_new_session_the_window_could_not_ask_for_is_an_error() {
    let mut desk = connected(&[(1, "work")]);
    let tx = &mut Tx::default();
    let new = Request::NewSession {
        name: Some("qual-as".to_owned()),
        folder: None,
    };
    let refused = desk.scripted(&new, tx);
    assert!(refused.is_err(), "{refused:?}");
}

#[test]
fn a_script_that_waits_too_long_hears_why() {
    let mut desk = crate::test_support::window();
    let tx = &mut Tx::default();
    let (heard, reply) = replies();
    desk.queue_script(Request::Show { session: None }, reply());
    assert!(!desk.follow_scripts(100.0, tx));
    assert!(!desk.follow_scripts(100.0 + PATIENCE - 1.0, tx));
    assert!(heard.lock().unwrap().is_empty());
    assert!(desk.follow_scripts(100.0 + PATIENCE, tx));
    assert_eq!(
        *heard.lock().unwrap(),
        [Err("phux couldn't reach its server.".to_owned())]
    );
    desk.queue_script(Request::Show { session: None }, reply());
    drop(desk);
    assert_eq!(
        heard.lock().unwrap().last(),
        Some(&Err("phux closed before it could do that.".to_owned())),
        "a window closing answers what waits"
    );
}

/// What scripts read: the sessions the window lists, by id and name,
/// and the one on screen.
#[test]
fn the_script_view_lists_the_sessions() {
    let desk = connected(&[(1, "work"), (2, "play")]);
    let view = desk.script_view();
    let mut names: Vec<_> = view.sessions.iter().map(|s| s.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["play", "work"]);
    assert!(view.sessions.contains(&session(2, "play")));
    assert_eq!(view.current, None, "nothing attached");
    assert_eq!(crate::test_support::window().script_view(), View::default());
}
