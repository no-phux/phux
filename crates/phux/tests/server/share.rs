//! `phux share`: a folder that is a block, and who may do what with its files.

use std::error::Error;
use std::path::PathBuf;
use std::process::Child;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::box_there::Any;
use crate::cli::{Said, phux, phux_command};
use crate::devices::dials;
use crate::line::Computer;
use crate::mcp::Mcp;
use crate::paired;
use crate::phone::Paired;
use crate::server::{Server, until};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// Where a folder may be shared. A Mac's own temporary folder is in `/private`,
/// which never is; beside this program is a folder of whoever builds it.
pub fn place() -> Tested<TempDir> {
    if !cfg!(target_os = "macos") {
        return Ok(tempfile::tempdir()?);
    }
    let program = std::env::current_exe()?;
    Ok(tempfile::tempdir_in(program.parent().ok_or("no folder")?)?)
}

/// A server that shares `notes`, which has one file, and where that is.
fn with_notes() -> Tested<(Server, PathBuf, TempDir)> {
    let (server, place) = (Server::new(), place()?);
    let folder = place.path().join("notes");
    std::fs::create_dir(&folder)?;
    std::fs::write(folder.join("plan.md"), "one\ntwo\n")?;
    share(&server, &["create", folder.to_str().ok_or("no text")?]).ok();
    Ok((server, folder, place))
}

fn share(server: &Server, args: &[&str]) -> Said {
    phux(server, &[&["share"], args].concat())
}

fn json_of(server: &Server, args: &[&str]) -> Value {
    share(server, &[&["--json"], args].concat()).json()
}

fn writes(server: &Server, text: &str, args: &[&str]) -> Said {
    let mut command = phux_command(server.home.path(), &server.socket());
    command.args(["share", "write", "--json"]).args(args);
    let output = paired::output_with_stdin(command, text.as_bytes());
    Said {
        code: output.status.code(),
        out: String::from_utf8_lossy(&output.stdout).into_owned(),
        err: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A day with a shared folder, as a person and an agent have it.
#[test]
fn two_work_in_one_folder() -> Tested {
    let (server, folder, _place) = with_notes()?;
    assert_eq!(share(&server, &["ls", "notes"]).out, "plan.md\n");
    assert_eq!(
        share(&server, &["read", "notes", "plan.md"]).out,
        "one\ntwo\n"
    );
    let second = json_of(&server, &["read", "notes", "plan.md", "--line", "2"]);
    assert_eq!(second["text"], "two\n");
    let seen = second["version"].as_str().ok_or("no version")?;

    // The other one was faster.
    writes(
        &server,
        "one\ntwo\nthree\n",
        &["notes", "plan.md", "--base", seen],
    )
    .ok();
    let late = writes(&server, "mine\n", &["notes", "plan.md", "--base", seen]);
    assert_eq!(late.refusal().1.as_deref(), Some("version_differs"));
    let absent = writes(&server, "mine\n", &["notes", "plan.md", "--if-absent"]);
    assert_eq!(absent.refusal().1.as_deref(), Some("version_differs"));
    share(
        &server,
        &["edit", "notes", "plan.md", "--old", "two", "--new", "2"],
    )
    .ok();
    assert_eq!(
        std::fs::read_to_string(folder.join("plan.md"))?,
        "one\n2\nthree\n"
    );

    writes(&server, "a three\n", &["notes", "deep/er/more.txt"]).ok();
    let found = share(&server, &["grep", "notes", "thr.e"]);
    assert_eq!(found.out, "deep/er/more.txt:1:a three\nplan.md:3:three\n");
    let none = share(&server, &["grep", "notes", "thr.e", "--fixed"]);
    assert_eq!((none.code, none.out.as_str()), (Some(1), ""));

    share(&server, &["mv", "notes", "plan.md", "done.md"]).ok();
    share(&server, &["rm", "notes", "done.md"]).ok();
    assert!(!folder.join("done.md").exists());
    assert_eq!(share(&server, &["ls", "notes"]).out, "deep/\n");
    share(&server, &["restore", "notes", "done.md"]).ok();
    assert_eq!(
        std::fs::read_to_string(folder.join("done.md"))?,
        "one\n2\nthree\n"
    );

    // What another program does is told as well.
    let next = json_of(&server, &["changes", "notes"])["next"].to_string();
    std::fs::write(folder.join("outside.md"), "hello")?;
    let news = ["changes", "notes", "--after", &next, "--wait", "30s"];
    let news = json_of(&server, &news);
    assert_eq!(news["changes"][0]["path"], "outside.md", "{news}");
    assert_eq!(news["changes"][0]["what"], "created", "{news}");
    assert_eq!(news["missed"], json!(false));
    Ok(())
}

#[test]
fn no_path_leaves_a_share() -> Tested {
    let (server, folder, _place) = with_notes()?;
    let secret = folder.with_file_name("secret");
    std::fs::write(&secret, "secret")?;
    std::os::unix::fs::symlink(&secret, folder.join("link"))?;
    std::fs::hard_link(&secret, folder.join("hard"))?;
    std::fs::create_dir(folder.join(".git"))?;
    std::fs::write(folder.join(".git/config"), "secret")?;
    let whole = secret.to_str().ok_or("no text")?;
    for path in [
        "../secret",
        whole,
        "link",
        "hard",
        ".git/config",
        ".GIT/config",
    ] {
        let read = share(&server, &["read", "notes", path, "--json"]);
        read.refusal();
        writes(&server, "mine", &["notes", path]).refusal();
        share(&server, &["rm", "notes", path, "--json"]).refusal();
        assert!(!read.err.contains("\"secret\""), "{read:?}");
    }
    assert_eq!(std::fs::read_to_string(&secret)?, "secret");
    let found = share(&server, &["grep", "notes", "secret"]);
    assert_eq!(found.out, "", "{found:?}");
    // A terminal of that name is no share.
    phux(&server, &["new", "--json", "-s", "work", "--", "cat"]).ok();
    let no_share = share(&server, &["ls", "@2", "--json"]);
    assert_eq!(no_share.refusal().0, "no_such_target");
    Ok(())
}

/// The real server, which starts again what ended with the one before.
#[test]
fn a_share_goes_on_after_the_server_was_away() -> Tested {
    let (here, place) = (Computer::new()?, place()?);
    let folder = place.path().join("notes");
    let away = folder.with_file_name("away");
    std::fs::create_dir(&folder)?;
    std::fs::write(folder.join("plan.md"), "one\ntwo\n")?;
    let path = folder.to_str().ok_or("no text")?;
    let ls = || here.phux(&["share", "ls", "notes"]).ok();
    let is_there = || ls().filter(|said| said.code == Some(0)).map(drop);
    let crash = |mut server: Child| -> Tested<Child> {
        server.kill()?;
        server.wait()?;
        here.starts(&["--no-seed"])
    };
    let server = here.starts(&["--no-seed"])?;
    here.does(&["share", "create", path])?;
    let server = crash(server)?;
    until("the share again", is_there);
    here.phux(&["share", "create", path, "--json"])?.refusal();

    std::fs::rename(&folder, &away)?;
    let server = crash(server)?;
    until("a share without its folder", || {
        ls().filter(|said| said.err.contains("`phux relaunch`"))
    });
    std::fs::rename(&away, &folder)?;
    // The server itself may be trying it at that moment, and find the folder.
    until("the share with its folder", || {
        let _ = here.phux(&["relaunch", "notes"]);
        is_there()
    });

    // To end it takes nothing away.
    here.does(&["kill", "--yes", "notes"])?;
    assert_ne!(ls().ok_or("no answer")?.code, Some(0));
    assert_eq!(
        std::fs::read_to_string(folder.join("plan.md"))?,
        "one\ntwo\n"
    );
    here.stops()?;
    let mut server = server;
    server.wait()?;
    Ok(())
}

#[test]
fn a_share_of_one_file_has_that_file_alone() -> Tested {
    let (server, folder, _place) = with_notes()?;
    std::fs::write(folder.join("other.md"), "other")?;
    let file = folder.join("plan.md");
    let file = file.to_str().ok_or("no text")?;
    share(&server, &["create", file, "--name", "plan"]).ok();
    assert_eq!(share(&server, &["ls", "plan"]).out, "plan.md\n");
    share(&server, &["read", "plan", "other.md", "--json"]).refusal();
    writes(&server, "new", &["plan", "new.md"]).refusal();
    writes(&server, "better\n", &["plan", "plan.md"]).ok();
    assert_eq!(std::fs::read_to_string(file)?, "better\n");
    Ok(())
}

/// The command that the help names ends a share, and the one that doesn't end
/// it names that command too.
#[test]
fn the_help_says_what_ends_a_share() -> Tested {
    let (server, folder, _place) = with_notes()?;
    let help = share(&server, &["--help"]).out;
    assert!(help.contains("`phux kill SHARE`"), "{help}");
    assert!(!help.contains("phux rm"), "{help}");

    let kept = phux(&server, &["rm", "--yes", "--json", "notes"]);
    assert_eq!(kept.refusal().1.as_deref(), Some("still_running"));
    let said: Value = serde_json::from_str(&kept.err)?;
    let remedy = "`phux kill notes` ends the share; the folder on disk stays as it is";
    assert_eq!(said["remedy"], remedy);

    phux(&server, &["kill", "--yes", "notes"]).ok();
    share(&server, &["ls", "notes", "--json"]).refusal();
    assert_eq!(
        std::fs::read_to_string(folder.join("plan.md"))?,
        "one\ntwo\n"
    );
    Ok(())
}

/// Whether phux here dials the other computer, or the server here is linked.
#[test]
fn a_share_of_another_computer_is_worked_in_from_here() -> Tested {
    for reaches in [Any::adds, Any::links] {
        let (near, far) = (Any::start(2), Any::start(2));
        let place = place()?;
        let folder = place.path().join("notes");
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join("a.md"), "one")?;
        far.does(&["share", "create", folder.to_str().ok_or("no text")?]);
        let shown = far.does(&["resource", "show", "notes", "--json"]);
        let shown: Value = serde_json::from_str(&shown)?;
        let at = format!("box/{}", shown["resource"].as_str().ok_or("no number")?);
        reaches(&near, &far);

        let read = || {
            let said = near.says(&["share", "read", "box/notes", "a.md"]);
            (said.code == Some(0)).then_some(said.out)
        };
        assert_eq!(until("the share there", read), "one");
        near.does(&["share", "edit", &at, "a.md", "--old", "one", "--new", "two"]);
        assert_eq!(std::fs::read_to_string(folder.join("a.md"))?, "two");
        let link = ["share", "link", &at, "--host", "box.test:7443"];
        assert_ne!(near.says(&link).code, Some(0));
    }
    Ok(())
}

/// The key of a block, in the words of a grant.
fn key_of(here: &Computer, name: &str) -> Tested<String> {
    let shown = here.phux(&["resource", "show", name, "--json"])?.json();
    let key = shown["block"]["id"].as_str().ok_or("no key")?;
    Ok(key.to_owned())
}

/// Two folders, and the key of the first.
fn two_shares(here: &Computer, place: &TempDir) -> Tested<String> {
    for name in ["notes", "private"] {
        let folder = place.path().join(name);
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join("a.md"), name)?;
        let folder = folder.to_str().ok_or("no text")?;
        here.does(&["share", "create", folder])?;
    }
    key_of(here, "notes")
}

#[test]
fn a_guest_has_the_share_they_were_given() -> Tested {
    for (verbs, writes) in [("observe", false), ("observe,input", true)] {
        let place = place()?;
        let scope = |here: &Computer| Ok(format!("{verbs}@resource:{}", two_shares(here, &place)?));
        let mut paired = Paired::at(Computer::socket, scope)?;
        let here = &paired.here;
        let config = here.home.path().join(".config/phux/config.toml");
        dials(
            &config,
            "near",
            &format!("quic://{}", paired.quic),
            &paired.trust,
        )?;
        let read = here.phux(&["share", "read", "near/notes", "a.md"])?;
        assert_eq!(read.out, "notes", "{verbs}: {read:?}");
        for private in [
            &["ls", "near/private"][..],
            &["read", "near/private", "a.md"],
        ] {
            let said = here.phux(&[&["share", "--json"], private].concat())?;
            assert_eq!(said.refusal().0, "no_such_target", "{verbs}");
        }
        // A change goes to another computer by number alone.
        let at = here.phux(&["resource", "show", "notes", "--json"])?.json();
        let at = format!("near/{}", at["resource"].as_str().ok_or("no number")?);
        let edits = [
            "share", "edit", &at, "a.md", "--old", "notes", "--new", "ours",
        ];
        let said = here.phux(&edits)?;
        assert_eq!(said.code == Some(0), writes, "{verbs}: {said:?}");
        let ends = here.phux(&["kill", "--yes", &at])?;
        assert_ne!(ends.code, Some(0), "{verbs}: {ends:?}");
        let there = std::fs::read_to_string(place.path().join("notes/a.md"))?;
        assert_eq!(there, if writes { "ours" } else { "notes" });
        paired.here.stops()?;
        paired.server.wait()?;
    }
    Ok(())
}

/// A link names the one block, and goes with it.
#[test]
fn a_link_ends_with_its_share() -> Tested {
    let place = place()?;
    let scope = |here: &Computer| Ok(format!("observe@resource:{}", two_shares(here, &place)?));
    let mut paired = Paired::at(Computer::socket, scope)?;
    let here = &paired.here;
    let made = here.phux(&[
        "share",
        "link",
        "notes",
        "--host",
        "box.test:7443",
        "--json",
    ])?;
    let made = made.json();
    let id = made["credential_id"].as_str().ok_or("no id")?;
    let link = made["link"].as_str().ok_or("no link")?;
    assert!(link.contains("url=wss://box.test:7443"), "{link}");
    let is_there = || {
        let listed = here.phux(&["pair", "ls", "--json"]).ok()?;
        let listed = listed.json();
        let all = listed["credentials"].as_array()?.iter();
        let found = all.clone().find(|one| one["id"] == id);
        Some(found.is_some_and(|one| one["revoked"] == false))
    };
    assert_eq!(is_there(), Some(true));
    // A session shows more than a block, so it is not guessed which is meant.
    here.does(&["new", "--json", "-s", "notes", "--", "cat"])?;
    let both = here.phux(&[
        "share",
        "link",
        "notes",
        "--host",
        "box.test:7443",
        "--json",
    ])?;
    assert_eq!(both.refusal().0, "ambiguous_target");
    // For its files the share is meant, which has some.
    assert_eq!(here.phux(&["share", "ls", "notes"])?.out, "a.md\n");
    let cat = here.phux(&["resource", "show", "notes", "--json"])?.json();
    here.does(&[
        "kill",
        "--yes",
        cat["resource"].as_str().ok_or("no number")?,
    ])?;
    here.does(&["share", "link", "shares", "--host", "box.test:7443"])?;

    let block = here.phux(&["resource", "show", "@2", "--json"])?;
    assert!(block.out.contains("notes"), "{block:?}");
    here.does(&["kill", "--yes", "@2"])?;
    until("the link to end", || {
        (is_there() == Some(false)).then_some(())
    });
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// Two agents hand a file over, and neither writes over the other.
#[test]
fn agents_work_in_a_share() {
    let (server, place) = (Server::new(), place().unwrap());
    let mut mcp = Mcp::on(&server);
    let folder = place.path().join("notes");
    let create = ["share", "create", folder.to_str().unwrap()];
    phux(&server, &create).ok();
    let write = |more: Value| {
        let mut args = json!({ "name": "notes", "path": "a.md" });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        args
    };
    let new = json!({ "text": "-one\ntwo\n", "if_absent": true });
    let first = mcp.does("phux_share_write", &write(new.clone()));
    mcp.refuses("phux_share_write", &write(new));
    let file = json!({ "name": "notes", "path": "a.md" });
    let read = mcp.does("phux_share_read", &file);
    assert_eq!(read["text"], "-one\ntwo\n");
    assert_eq!(read["version"], first["version"]);
    let edit = json!({ "old": "two", "new": "2", "base": first["version"] });
    mcp.does("phux_share_edit", &write(edit.clone()));
    mcp.refuses("phux_share_edit", &write(edit));
    let late = json!({ "text": "mine", "base": first["version"] });
    mcp.refuses("phux_share_write", &write(late));
    let found = mcp.does(
        "phux_share_grep",
        &json!({ "name": "notes", "pattern": "^2" }),
    );
    assert_eq!(found["hits"][0]["line"], 2);
    let listed = mcp.does("phux_share_ls", &json!({ "name": "notes" }));
    assert_eq!(listed["entries"][0]["name"], "a.md");
    mcp.does("phux_share_rm", &file);
    let changes = mcp.does("phux_share_changes", &json!({ "name": "notes" }));
    let changes = changes["changes"].as_array().unwrap();
    let what: Vec<_> = changes.iter().map(|one| one["what"].as_str()).collect();
    assert_eq!(what, ["created", "written", "removed"].map(Some));
}
