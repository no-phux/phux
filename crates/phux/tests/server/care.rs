//! What a person looks at and changes of the server itself.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use phux_core::OperationId;
use phux_protocol::v2::host::{JSON, RELOAD};
use phux_protocol::v2::{Change, DataAt, Opaque, Target, ToClient};
use phux_protocol::wire::frame::CONFIG_RELOAD_KEY;
use serde_json::json;

use crate::cli::{phux, shows};
use crate::client::Client;
use crate::person::configure;
use crate::server::Server;

/// A shell that says who it is.
fn shell(home: &Path, name: &str) {
    let path = home.join(name);
    fs::write(&path, format!("#!/bin/sh\necho I am {name}\nexec cat\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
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
    shell(home.path(), "sh-one");
    let server = Server::at(home);
    let first = opened(&server, &["new", "--json", "-s", "work"]);
    shows(&server, &first, "I am sh-one");

    shell(server.home.path(), "sh-two");
    let said = phux(&server, &["config", "reload"]).out;
    assert!(said.contains("applied it (changed: defaults)"), "{said}");
    assert!(said.contains("attached clients are reloading"));
    let next = opened(&server, &["spawn", "--json", "--session", "work"]);
    shows(&server, &next, "I am sh-two");
    let screen = phux(&server, &["snapshot", &first]).out;
    assert!(
        !screen.contains("sh-two"),
        "what runs is as it was: {screen}"
    );

    let again = phux(&server, &["config", "reload", "--json"]).json();
    assert_eq!(again["changed"].as_array().unwrap().len(), 0);
}

/// Its key is the server's own, so no plugin can make a client read again.
#[test]
fn who_is_attached_hears_that_the_config_was_read_again() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    crate::life::session(&mut client, "work");
    assert_eq!(phux(&server, &["config", "reload"]).code, Some(0));
    let end = std::time::Instant::now() + crate::server::SOON;
    loop {
        assert!(std::time::Instant::now() < end, "nothing says so");
        if let ToClient::EventSent(sent) = client.hear()
            && let Some(Change::Data { at, key, .. }) = sent.event.change.known()
        {
            assert_eq!((*at, key.as_str()), (DataAt::Host, CONFIG_RELOAD_KEY));
            break;
        }
    }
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
    shell(home.path(), "sh-one");
    let server = Server::at(home);
    configure(server.home.path(), "[defaults\n").unwrap();
    assert_ne!(phux(&server, &["config", "reload"]).code, Some(0));
    let id = OperationId::from_bytes([9; 16]);
    Client::new(&server.socket())
        .call(Target::Host, RELOAD, Opaque::new(JSON, "{}"), id, false)
        .expect_err("a server takes no broken config");
    let first = opened(&server, &["new", "--json", "-s", "work"]);
    shows(&server, &first, "I am sh-one");
}

/// The server and its edge each read the settings. What one of them can't go by,
/// neither does.
#[test]
fn settings_that_the_edge_refuses_change_nothing_either() {
    const SESSION: &str = "[defaults]\nattach-session = \"mine\"\n";
    let server = Server::new();
    // The edge is there once it has answered.
    phux(&server, &["config", "reload"]).ok();
    let broken = format!("{SESSION}[voice]\nenabled = true\n");
    configure(server.home.path(), &broken).unwrap();
    let checked = phux(&server, &["config", "check"]);
    assert_eq!(checked.code, Some(1), "{checked:?}");
    assert!(checked.out.contains("voice.enabled"), "{checked:?}");
    let id = OperationId::from_bytes([8; 16]);
    Client::new(&server.socket())
        .call(Target::Host, RELOAD, Opaque::new(JSON, "{}"), id, false)
        .expect_err("a server takes no settings that it would not start with");
    // So the session is news to it still, once they are right.
    configure(server.home.path(), SESSION).unwrap();
    let taken = phux(&server, &["config", "reload", "--json"]).json();
    assert!(taken.to_string().contains("defaults"), "{taken}");
}

#[test]
fn doctor_names_what_knows_only_the_old_phux() {
    let server = Server::new();
    let plugins = server.home.path().join(".claude/plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    let old = json!({ "plugins": { "phux@phux": [{ "version": "0.9.0" }] } });
    std::fs::write(plugins.join("installed_plugins.json"), old.to_string()).unwrap();
    let said = phux(&server, &["doctor", "--json"]).json();
    let checks = said["checks"].as_array().unwrap();
    let old = checks
        .iter()
        .find(|check| check["name"] == "too-old-for-2.0");
    let old = old.unwrap();
    assert_eq!(old["status"], "warn");
    assert_eq!(old["hint"], "`claude plugin update phux@phux`");
}

#[test]
fn doctor_finds_a_server_that_answers() {
    let server = Server::new();
    opened(&server, &["new", "--json", "-s", "work"]);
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
