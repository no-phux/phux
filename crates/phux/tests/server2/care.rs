//! What a person looks at and changes of the server itself.

use std::fs;
use std::path::Path;

use crate::cli::{phux, shows};
use crate::person::configure;
use crate::server::Server;

/// A shell that says who it is.
fn shell(home: &Path, name: &str) {
    let path = home.join(name);
    fs::write(&path, format!("#!/bin/sh\necho I am {name}\nexec cat\n")).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(&path, mode).unwrap();
    let text = format!("[defaults]\nshell = \"{}\"\n", path.display());
    configure(home, &text).unwrap();
}

fn opened(server: &Server, args: &[&str]) -> String {
    let made = phux(server, args).json();
    format!("@{}", made["terminal_id"])
}

#[test]
fn a_config_that_is_read_again_counts_for_what_starts_next() {
    let home = tempfile::tempdir().unwrap();
    shell(home.path(), "one");
    let server = Server::at(home);
    let first = opened(&server, &["new", "--json", "-s", "work"]);
    shows(&server, &first, "I am one");

    shell(server.home.path(), "two");
    let said = phux(&server, &["config", "reload"]).out;
    assert!(said.contains("applied it (changed: defaults)"), "{said}");
    assert!(said.contains("clients take it up when they attach"));
    let next = opened(&server, &["spawn", "--json", "--session", "work"]);
    shows(&server, &next, "I am two");
    let screen = phux(&server, &["snapshot", &first]).out;
    assert!(!screen.contains("two"), "what runs is as it was: {screen}");

    let again = phux(&server, &["config", "reload", "--json"]).json();
    assert_eq!(again["changed"].as_array().unwrap().len(), 0);
}

#[test]
fn what_only_counts_at_the_start_is_named() {
    let server = Server::new();
    configure(server.home.path(), "[forward]\nagent = true\n").unwrap();
    let said = phux(&server, &["config", "reload", "--json"]).json();
    assert_eq!(said["applied"], false);
    assert_eq!(
        said["not_applied"][0],
        "forward is read when the server starts"
    );
}

/// The server judges by itself: whoever asks need not have looked.
#[test]
fn a_broken_config_changes_nothing() {
    let home = tempfile::tempdir().unwrap();
    shell(home.path(), "one");
    let server = Server::at(home);
    let ask = || {
        let args = phux_protocol::v2::Opaque::new(phux_protocol::v2::host::JSON, "{}");
        let mut client = crate::client::Client::new(&server.socket());
        {
            use phux_protocol::v2::Target;
            let id = phux_core::OperationId::from_bytes([9; 16]);
            client.call(
                Target::Host,
                phux_protocol::v2::host::RELOAD,
                args,
                id,
                false,
            )
        }
    };
    configure(server.home.path(), "[defaults\n").unwrap();
    assert_ne!(phux(&server, &["config", "reload"]).code, Some(0));
    ask().expect_err("a server takes no broken config");
    let first = opened(&server, &["new", "--json", "-s", "work"]);
    shows(&server, &first, "I am one");
}

#[test]
fn doctor_finds_a_server_that_answers() {
    let server = Server::new();
    phux(&server, &["new", "--json", "-s", "work"]).out;
    let said = phux(&server, &["doctor", "--json"]).json();
    let checks = said["checks"].as_array().unwrap();
    let of = |name| checks.iter().find(|check| check["name"] == name);
    let answers = of("server").unwrap();
    assert_eq!(answers["status"], "pass", "{answers}");
    let detail = answers["detail"].as_str().unwrap();
    assert!(detail.contains("(1 session, 1 block)"), "{detail}");
    // A check that asks a 1.x server would find a fault that is none.
    let wrong = checks.iter().filter(|check| check["status"] == "fail");
    assert_eq!(wrong.count(), 0, "{checks:?}");
}
