//! `phux project`: the session of a checkout, from a recipe that a person
//! approved.

use std::fs;

use serde_json::json;

use crate::cli::{Said, phux, shows, with};
use crate::creators::{list_done, register};
use crate::door::Door;
use crate::server::Server;

const RECIPE: &str = "[[tabs]]\nname = \"code\"\npanes = [\n\
    { id = \"a\", command = [\"echo\", \"it-runs\"] },\n\
    { split = { target = \"a\", direction = \"down\" } },\n]\n[[tabs]]\nname = \"shell\"\n";

/// A folder with a recipe.
fn checkout(server: &Server, recipe: &str) -> String {
    let root = server.home.path().join("site");
    fs::create_dir_all(root.join(".phux")).unwrap();
    fs::write(root.join(".phux/project.toml"), recipe).unwrap();
    root.to_str().unwrap().to_owned()
}

fn open(server: &Server, root: &str) -> Said {
    phux(server, &["project", "open", "--json", root])
}

#[test]
fn a_recipe_runs_once_it_is_trusted_and_only_once() {
    let server = Server::new();
    let root = checkout(&server, RECIPE);
    let refused = open(&server, &root);
    assert_eq!(refused.refusal().0, "workspace");
    assert!(!phux(&server, &["ls"]).out.contains("site"));

    phux(&server, &["project", "trust", &root]).ok();
    let made = open(&server, &root).json();
    assert_eq!(
        (&made["session"], &made["created"]),
        (&"site".into(), &true.into())
    );
    shows(&server, &format!("@{}", made["terminal_id"]), "it-runs");
    let all = phux(&server, &["ls", "--json"]).json();
    let sessions = all["sessions"].as_array().unwrap();
    let site = sessions.iter().find(|session| session["name"] == "site");
    assert_eq!(site.unwrap()["members"], 3, "{all}");

    // It is there, so what the recipe says now is not looked at.
    checkout(&server, "no recipe at all");
    let again = open(&server, &root).json();
    assert_eq!(again["created"], false);
    assert_eq!(again["terminal_id"], made["terminal_id"]);
    phux(&server, &["kill", "site", "--yes"]).ok();
    assert_eq!(open(&server, &root).refusal().0, "workspace");
}

/// Whoever opens it at the same time gets the same one.
#[test]
fn two_that_open_it_get_one_session() {
    let server = Server::new();
    let root = checkout(&server, RECIPE);
    phux(&server, &["project", "trust", &root]).ok();
    let made = std::thread::scope(|scope| {
        let opens = [(); 6].map(|()| scope.spawn(|| open(&server, &root).json()));
        opens.map(|one| one.join().unwrap())
    });
    let created = made.iter().filter(|made| made["created"] == true);
    assert_eq!(created.count(), 1);
    assert!(
        made.iter()
            .all(|one| one["terminal_id"] == made[0]["terminal_id"])
    );
}

#[test]
fn a_session_of_that_name_from_elsewhere_is_left_alone() {
    let server = Server::new();
    let root = checkout(&server, "");
    with(&server, "site", &["cat"]);
    assert_eq!(open(&server, &root).refusal().0, "workspace");
}

/// A pane of a recipe may be a block of any creator.
#[test]
fn a_recipe_may_name_any_kind_of_block() {
    let server = Server::new();
    let recipe = "[[tabs]]\npanes = [{ block = \"room\" }]";
    let root = checkout(&server, recipe);
    phux(&server, &["project", "trust", &root]).ok();
    let unknown = open(&server, &root);
    assert!(unknown.err.contains("phux.terminal/shell"), "{unknown:?}");

    // A terminal has `command`, and what that may not set is checked.
    let shell = "[[tabs]]\npanes = [{ block = \"phux.terminal/shell\" }]";
    std::fs::write(format!("{root}/.phux/project.toml"), shell).unwrap();
    phux(&server, &["project", "trust", &root]).ok();
    let shell = open(&server, &root);
    assert!(shell.err.contains("with `command`"), "{shell:?}");
    std::fs::write(format!("{root}/.phux/project.toml"), recipe).unwrap();
    phux(&server, &["project", "trust", &root]).ok();

    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    door.send_line(&list_done(&ready));
    std::thread::scope(|scope| {
        let opened = scope.spawn(|| open(&server, &root));
        let asked = door.until_type("block_start");
        assert_eq!(asked["start"]["flavor"], "room", "{asked}");
        let started = json!({
            "type": "block_started", "generation": asked["generation"],
            "block": asked["start"]["block"]["block"], "run": asked["start"]["run"],
        });
        door.send_line(&started.to_string());
        opened.join().unwrap().ok();
    });
}

#[test]
fn a_session_is_put_under_a_project() {
    let server = Server::new();
    with(&server, "notes", &["cat"]);
    let project = || {
        let all = phux(&server, &["ls", "--json"]).json();
        all["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|one| one["name"] == "notes")
            .unwrap()["project_link"]
            .clone()
    };
    phux(&server, &["project", "link", "notes", "phux"]).ok();
    assert_eq!(project(), "phux");
    phux(&server, &["project", "unlink", "notes"]).ok();
    assert!(project().is_null());
}
