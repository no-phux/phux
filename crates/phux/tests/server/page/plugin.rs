//! Web pages come from a plugin, which can be off, and another one can take its
//! place. Documents need none.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use super::*;
use crate::cli::Said;

const OFF: &str = "[builtin-plugins]\nbrowser = false\n";

fn with(config: &str) -> Server {
    let home = tempfile::tempdir().unwrap();
    configure(home.path(), config).unwrap();
    let server = Server::at(home);
    session(&mut Client::new(&server.socket()), "work");
    server
}

fn show(server: &Server, what: &str) -> Said {
    phux(server, &["show", "--json", "--session", "work", what])
}

fn plan(server: &Server) -> String {
    let plan = server.home.path().join("plan.md");
    fs::write(&plan, "# One").unwrap();
    plan.display().to_string()
}

/// Who made each block that is no terminal, and whether it runs.
fn tiles(server: &Server) -> Vec<(String, String)> {
    let all = phux(server, &["ls", "--json"]).json();
    let all = all["blocks"].as_array().unwrap().iter();
    let word = |one: &Value, name: &str| one[name].as_str().unwrap().to_owned();
    let all = all.map(|one| (word(one, "creator"), word(one, "state")));
    all.filter(|(creator, _)| creator != "phux.terminal")
        .collect()
}

fn are(server: &Server, wanted: &[(&str, &str)]) {
    let own = |(creator, state): &(&str, &str)| ((*creator).to_owned(), (*state).to_owned());
    let wanted: Vec<_> = wanted.iter().map(own).collect();
    until("the tiles", || (tiles(server) == wanted).then_some(()));
}

#[test]
fn without_the_plugin_an_address_is_refused_and_a_document_shown() {
    let server = with(OFF);
    let html = server.home.path().join("a.html");
    fs::write(&html, "<p>a").unwrap();
    for (what, named) in [
        ("a.invalid", "https"),
        (html.to_str().unwrap(), "text/html"),
    ] {
        let said = show(&server, what);
        assert_ne!(said.code, Some(0));
        assert!(said.err.contains("nothing here opens"), "{said:?}");
        assert!(said.err.contains(named), "{said:?}");
        assert!(said.err.contains("plugin enable browser"), "{said:?}");
    }
    assert_eq!(show(&server, &plan(&server)).code, Some(0));
    are(&server, &[("sh.phux.document", "running")]);
}

/// Its program is started for an address, in its folder and with its variables.
#[test]
fn a_plugin_of_the_person_takes_the_place_of_the_one_that_ships() {
    let server = with("");
    let folder = server.home.path().join("web");
    fs::create_dir(&folder).unwrap();
    let manifest = "id = \"acme.web\"\nname = \"Web\"\nversion = \"0.1.0\"\n\
        min_phux_version = \"0.1.0\"\n[[creators]]\nname = \"acme.web\"\n\
        command = [\"./run\"]\nopens = [{ flavor = \"site\", schemes = [\"https\"] }]\n";
    fs::write(folder.join("phux-plugin.toml"), manifest).unwrap();
    let run = folder.join("run");
    fs::write(&run, "#!/bin/sh\necho \"$PHUX_PLUGIN_ID\" > ran\n").unwrap();
    fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
    let config = "[[plugins]]\nmanifest = \"web/phux-plugin.toml\"\nenabled = true\n";
    let config = config.replace("web/", &format!("{}/", folder.display()));
    configure(server.home.path(), &config).unwrap();
    assert_eq!(phux(&server, &["config", "reload"]).code, Some(0));

    until("the other one is asked", || {
        let said = show(&server, "a.invalid");
        said.err.contains("acme.web").then_some(())
    });
    assert_eq!(fs::read(folder.join("ran")).unwrap(), b"acme.web\n");
}

/// An older command line still says the name of the program that had both.
#[test]
fn a_document_by_its_older_name_is_a_document() {
    let server = with(OFF);
    let named = json!({"name": "old"});
    let old = phux_client::blocks::opening("sh.phux.page", "document", &named).unwrap();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "older");
    made(&client.done(&Request::open_tab(session, None, &OpenTab::of(old))));
    are(&server, &[("sh.phux.document", "running")]);
}

#[test]
#[ignore = "needs a browser, named by CHROME"]
fn pages_come_back_when_the_plugin_is_on_again() {
    let mut server = with(&shown_by_chrome());
    show(&server, &site()).ok();
    show(&server, &plan(&server)).ok();
    are(
        &server,
        &[("sh.phux.page", "running"), ("sh.phux.document", "running")],
    );
    let off = [("sh.phux.page", "down"), ("sh.phux.document", "running")];
    let on = off.map(|(creator, _)| (creator, "running"));
    phux(&server, &["plugin", "disable", "browser"]).ok();
    are(&server, &off);
    phux(&server, &["plugin", "enable", "browser"]).ok();
    are(&server, &on);
    phux(&server, &["plugin", "disable", "browser"]).ok();
    are(&server, &off);
    assert!(server.end().success());
    server.again();
    are(&server, &off);
    phux(&server, &["plugin", "enable", "browser"]).ok();
    are(&server, &on);
}
