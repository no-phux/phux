use super::*;
use crate::test_support::server::bare_session;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phux-opened-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_folder_is_itself_and_a_file_its_folder() {
    let dir = scratch("folder");
    std::fs::write(dir.join("a.txt"), "").unwrap();
    assert_eq!(folder_of(&dir), Some(dir.clone()));
    assert_eq!(folder_of(&dir.join("a.txt")), Some(dir.clone()));
    assert_eq!(folder_of(&dir.join("missing")), None, "not there");
    assert_eq!(folder_of(Path::new("relative")), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn opened_folders_wait_for_the_servers_sessions() {
    let dir = scratch("wait");
    let mut desk = crate::test_support::window();
    desk.open_files(&[dir.join("nope"), dir.clone()]);
    desk.open_at_folder(At::Session, dir.clone());
    assert_eq!(
        desk.features.opened.folders,
        [(At::Tab, dir.clone()), (At::Session, dir.clone())],
        "the missing one is dropped"
    );
    assert!(!desk.follow_opened(), "no sessions known yet");
    desk.connection.topology = Some(crate::desk::topology(Vec::new(), Vec::new()));
    assert!(desk.follow_opened());
    assert!(desk.features.opened.folders.is_empty());
    assert!(!desk.follow_opened(), "once");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_session_at_a_folder_is_named_after_it_when_free() {
    let mut desk = crate::test_support::window();
    let sessions = vec![bare_session(1, "phux"), bare_session(2, "phux-2")];
    desk.connection.topology = Some(crate::desk::topology(sessions, Vec::new()));
    assert_eq!(desk.fresh_session_name(Some("web")), "web");
    assert_eq!(desk.fresh_session_name(Some("phux")), "phux-3");
    assert_eq!(
        desk.fresh_session_name(Some("a:b")),
        "rune-1",
        "not a selector"
    );
    assert_eq!(desk.fresh_session_name(None), "rune-2");
}

#[test]
fn dock_picks_run_only_their_four_commands() {
    assert_eq!(
        dock_command("phux://dock/new-window"),
        Some(Shortcut::NewWindow)
    );
    assert_eq!(
        dock_command("phux://dock/new-terminal"),
        Some(Shortcut::NewTerminal)
    );
    assert_eq!(
        dock_command("phux://dock/new-session"),
        Some(Shortcut::NewSession)
    );
    assert_eq!(dock_command("phux://dock/inbox"), Some(Shortcut::Inbox));
    for other in [
        "phux://dock/close-session",
        "phux://dock/",
        "phux://session/x",
    ] {
        assert_eq!(dock_command(other), None, "{other}");
    }
}

#[test]
fn the_dock_menu_lists_the_sessions_or_else_the_inbox() {
    let mut desk = crate::test_support::window();
    let titles = |menu: &DockMenu| -> Vec<String> {
        menu.tasks.iter().map(|(title, _)| title.clone()).collect()
    };
    let empty = desk.dock_menu();
    assert_eq!(
        titles(&empty),
        ["New Window", "New Tab", "New Session", "Open Inbox"]
    );
    assert!(empty.sessions.is_empty());

    let sessions = vec![
        bare_session(1, "my work"),
        bare_session(2, crate::desk::quick::SESSION),
    ];
    desk.connection.topology = Some(crate::desk::topology(sessions, Vec::new()));
    let menu = desk.dock_menu();
    assert_eq!(titles(&menu), ["New Window", "New Tab", "New Session"]);
    let link = "phux://session/my%20work".to_owned();
    assert_eq!(
        menu.sessions,
        [("my work".to_owned(), link.clone())],
        "no quick terminal"
    );
    assert_eq!(
        crate::desk::reveal::target(&link),
        Some(Ok(crate::desk::reveal::Link::Session("my work".to_owned())))
    );
}

#[test]
fn the_inbox_pick_shows_the_inbox_and_never_closes_it() {
    let mut desk = crate::test_support::window();
    let mut tx = rune::Tx::default();
    desk.open_from_system("phux://dock/inbox", &mut tx);
    assert!(desk.inbox.open);
    desk.open_from_system("phux://dock/inbox", &mut tx);
    assert!(desk.inbox.open, "still open");
}
