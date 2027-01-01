//! The first session, for whoever names none.

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::OperationId;
use phux_core::activation::SessionLifetime;
use phux_core::resource::{LaunchSpec, TerminalLaunch};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::SessionRead;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::SHELL;

use crate::client::{Client, rand_bytes, same};
use crate::life::{flavor, options};
use crate::server::{Server, until};

/// The first session is the server's to choose, by the person's config.
#[test]
fn a_session_without_a_name_is_what_the_config_says() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/phux");
    std::fs::create_dir_all(&config).unwrap();
    let text = "[defaults]\nsession-name-template = '${cwd-basename} ${random-name}'\n\
        spawn-on-attach = 'pwd > ran; exec cat'\n";
    std::fs::write(config.join("config.toml"), text).unwrap();
    let place = home.path().join("place");
    std::fs::create_dir(&place).unwrap();
    let server = Server::at(home);
    let mut client = Client::new(&server.socket());
    let ensure = |name: &str| {
        let launch = LaunchSpec::Terminal(TerminalLaunch {
            cwd: Some(place.clone()),
            ..TerminalLaunch::default()
        });
        let shell = Opening::new(flavor(SHELL), options(serde_json::to_vec(&launch).unwrap()));
        let none = same(&serde_json::json!({}));
        let tabs = [OpenTab::of(shell)];
        Request::ensure_session(name.to_owned(), SessionLifetime::Persistent, none, &tabs)
    };
    let operation = OperationId::from_bytes(rand_bytes());
    let made = client.apply(operation, &ensure("")).unwrap();
    let ran = until("it ran there", || {
        std::fs::read_to_string(place.join("ran"))
            .ok()
            .filter(|ran| !ran.is_empty())
    });
    assert!(ran.trim_end().ends_with("/place"), "{ran}");
    // The answer was lost, and it is asked again.
    let again = client.apply(operation, &ensure("")).unwrap();
    assert_eq!(made.session, again.session);
    let all = names(&mut client);
    assert!(all.len() == 1 && all[0].starts_with("place "), "{all:?}");

    // One with a name is only that.
    std::fs::remove_file(place.join("ran")).unwrap();
    client.done(&ensure("mine"));
    assert_eq!(names(&mut client)[0], "mine");
    assert!(!place.join("ran").exists());
}

/// The config can name the session for whoever names none. It is made when it
/// is not there, and wins over the one shown last.
#[test]
fn the_config_names_the_session_for_whoever_names_none() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/phux");
    std::fs::create_dir_all(&config).unwrap();
    let text = "[defaults]\nattach-session = 'scratch'\n";
    std::fs::write(config.join("config.toml"), text).unwrap();
    let server = Server::at(home);
    let mut client = Client::new(&server.socket());
    let ensure = |name: &str| {
        let shell = Opening::new(flavor(SHELL), options(Vec::new()));
        let tabs = [OpenTab::of(shell)];
        let none = same(&serde_json::json!({}));
        Request::ensure_session(name.to_owned(), SessionLifetime::Persistent, none, &tabs)
    };
    client.done(&ensure("work"));
    assert_eq!(client.host_view().opens.as_deref(), Some("scratch"));
    // Another one is there, and is not it.
    assert_eq!(meant(&mut client), None);
    client.done(&ensure(""));
    assert_eq!(names(&mut client), ["scratch", "work"]);
    assert_eq!(meant(&mut client).as_deref(), Some("scratch"));
    client.done(&ensure(""));
    assert_eq!(names(&mut client), ["scratch", "work"]);
}

/// The session that a client gets which reads one and names none.
fn meant(client: &mut Client) -> Option<String> {
    let read = |request_id| {
        let read = SessionRead {
            request_id,
            caller: None,
            session: wire::SessionKey::from_bytes([0; 16]),
            host: None,
            name: Some(String::new()),
            asked_by: None,
        };
        read.into()
    };
    match client.ask(read) {
        Ok(ToClient::SessionViewed(answer)) => Some(answer.view.read().unwrap().session.name),
        Ok(other) => panic!("{other:?}"),
        Err(_) => None,
    }
}

fn names(client: &mut Client) -> Vec<String> {
    let view = client.host_view();
    let lines = view.sessions.iter().filter(|line| line.blocks > 0);
    let mut names: Vec<_> = lines.map(|line| line.session.name.clone()).collect();
    names.sort();
    names
}
