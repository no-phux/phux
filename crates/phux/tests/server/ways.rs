//! A computer that the server here has linked. It passes a client's
//! connection on, and the client speaks with the server there.

use std::path::Path;
use std::time::{Duration, Instant};

use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::Hello;
use phux_protocol::v2::server::ToClient;

use crate::box_there::Any;
use crate::client::Client;
use crate::line::Computer;
use crate::looks::{dismissed, not_allowed};
use crate::mission::turn_on;
use crate::server::{SOON, built, until};

/// A server that has linked another.
fn pair() -> (Any, Any) {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    (near, far)
}

fn to(computer: &str) -> ask::To {
    ask::To {
        request_id: 7,
        computer: computer.to_owned(),
    }
}

/// Why no way is given to `computer`.
fn refusal(near: &Any, computer: &str) -> String {
    let mut client = Client::silent(&near.socket());
    client.send(to(computer));
    let why = client.last_words();
    assert!(client.is_over());
    why
}

#[test]
fn a_block_on_a_linked_computer_is_reached() {
    let (near, far) = pair();
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    near.does(&["send-keys", "box/@1", "typed", "Enter"]);
    until("what was typed", || {
        near.does(&["snapshot", "box/@1"])
            .contains("typed")
            .then_some(())
    });
    for list in [&["ls", "box"][..], &["ls", "--remote", "box"]] {
        assert!(near.does(list).contains("work"));
    }
    near.does(&["snapshot", "box/work"]);
    assert_ne!(near.says(&["kill", "box/work", "--yes"]).code, Some(0));
    near.does(&["kill", "box/@1", "--yes"]);
    until("it ends there", || {
        (far.says(&["snapshot", "@1"]).code != Some(0)).then_some(())
    });
}

/// Its `--pane` is looked for on that computer, and not by the server here.
#[test]
fn an_app_opens_beside_a_pane_there() {
    let (near, _far) = pair();
    let said = near.says(&["agent", "app", "run", "--pane", "box/@77", "xterm"]);
    assert!(said.err.contains("@77"), "{said:?}");
    assert!(!said.err.contains("is reached from here"), "{said:?}");
}

/// `@1` is another block here, or none.
#[test]
fn an_answer_about_a_block_there_names_the_computer() {
    let (near, far) = pair();
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let json =
        |args: &[&str]| -> serde_json::Value { serde_json::from_str(&near.does(args)).unwrap() };
    for args in [
        &["send-keys", "--json", "box/@1", "x"][..],
        &["paste", "--json", "box/@1", "x"],
    ] {
        let sent = json(args);
        assert_eq!(sent["pane"], "box/@1", "{sent}");
        assert_eq!(sent["terminal_id"], serde_json::Value::Null, "{sent}");
        assert_eq!(sent["terminal_ids"], serde_json::json!([null]), "{sent}");
    }
    for args in [
        &["resize", "--json", "box/@1", "90x25"][..],
        &["take", "--json", "--ttl", "30s", "box/@1"],
        &["give", "--json", "box/@1"],
    ] {
        let said = json(args);
        assert_eq!(said.get("terminal_id"), Some(&serde_json::Value::Null));
    }
    let tagged = json(&["tag", "add", "--json", "box/@1", "x"]);
    assert_eq!(tagged["terminals"][0]["terminal"], "box/@1", "{tagged}");
    let agent = json(&["agent", "show", "--json", "box/@1"]);
    assert_eq!(agent["agents"][0]["terminal"], "box/@1", "{agent}");
    let shown = json(&["resource", "show", "--json", "box/@1"]);
    assert_eq!(shown["resource"], "box/@1", "{shown}");
    assert_eq!(shown["block"]["at"], "box/@1", "{shown}");
    let listed = json(&["ls", "--json", "box/work"]);
    assert_eq!(listed["blocks"][0]["at"], "box/@1", "{listed}");
    let listed = near.does(&["ls", "box/work"]);
    assert!(listed.contains("box/@1"), "{listed}");
    let ran = near.says(&["run", "box/@1", "true"]);
    assert!(ran.err.contains("'box/@1' is running 'cat'"), "{ran:?}");
    // There it is as it was.
    let own: serde_json::Value =
        serde_json::from_str(&far.does(&["take", "--json", "--ttl", "30s", "@1"])).unwrap();
    assert_eq!(own["terminal_id"], 1, "{own}");
    assert_eq!(far.does(&["ls", "--quiet", "work"]).trim(), "@1");
    // What it says to do would else end a block of this computer.
    let refused = near.says(&["spawn", "--target", "box/@1", "--", "no-such-program"]);
    assert!(
        refused.err.contains("`phux rm --yes box/@2`"),
        "{refused:?}"
    );
    let mut watch = near.command(&["watch", "--json", "--until", "title_changed", "box/@3"]);
    let shown = "while printf '\\033]2;%s\\007' $((n += 1)); do sleep 0.1; done";
    far.does(&["spawn", "--session", "work", "--", "/bin/sh", "-c", shown]);
    let told = watch.args(["--timeout", "30"]).output().unwrap();
    let told: Vec<serde_json::Value> = String::from_utf8(told.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(told.last().unwrap()["terminal"], "box/@3", "{told:?}");
}

#[test]
fn a_mission_there_names_the_computer_of_its_blocks() {
    let (near, far) = pair();
    for one in [&near, &far] {
        turn_on(one.home());
    }
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    far.does(&["mission", "new", "Ship it", "-s", "work"]);
    for title in ["a", "b"] {
        far.does(&["mission", "add", title]);
    }
    // Typed in that block, so its number is written down there.
    let phux = built("phux");
    let phux = phux.to_str().unwrap();
    let typed = format!(
        "{phux} mission take 1; {phux} mission say half; {phux} mission done -t 2; exec cat"
    );
    let own = [
        "spawn",
        "--json",
        "--session",
        "work",
        "--",
        "/bin/sh",
        "-c",
    ];
    let typed: serde_json::Value =
        serde_json::from_str(&far.does(&[&own[..], &[&typed]].concat())).unwrap();
    let pane = format!("@{}", typed["terminal_id"]);
    let tasks = |on: &Any, args: &[&str]| -> serde_json::Value {
        let shown: serde_json::Value = serde_json::from_str(&on.does(args)).unwrap();
        shown["missions"][0]["tasks"].clone()
    };
    let own = ["mission", "--json", "-s", "work"];
    let end = Instant::now() + SOON;
    while tasks(&far, &own)[1]["state"] != "done" {
        let said = || far.does(&["snapshot", &pane]);
        assert!(Instant::now() < end, "never all typed: {}", said());
        std::thread::sleep(Duration::from_millis(50));
    }
    let names = |tasks: &serde_json::Value, at: &str| {
        assert_eq!(tasks[0]["task"], 1, "{tasks}");
        assert_eq!(tasks[0]["block"]["at"], at, "{tasks}");
        assert_eq!(tasks[0]["said"][0]["by"], at, "{tasks}");
        assert_eq!(tasks[1]["done"]["by"], at, "{tasks}");
    };
    names(
        &tasks(&near, &["mission", "--json", "-s", "box/work"]),
        "box/@2",
    );
    let shown = near.does(&["mission", "show", "1", "--json", "-s", "box/work"]);
    let shown: serde_json::Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(shown["task"]["block"]["at"], "box/@2", "{shown}");
    // There it is as it was, for a script that asks there.
    names(&tasks(&far, &own), "@2");
}

#[test]
fn the_list_has_what_runs_on_linked_computers() {
    let (near, far) = pair();
    near.does(&["new", "--json", "-s", "here", "--", "/bin/cat"]);
    let listed = near.does(&["ls"]);
    assert!(listed.contains("box has no sessions"), "{listed}");
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let listed = near.does(&["ls"]);
    assert!(listed.contains("box/work"), "{listed}");
    // A script goes through what is here.
    assert_eq!(near.does(&["ls", "--quiet"]).trim(), "here");
    let listed = || -> serde_json::Value {
        let mut listed: serde_json::Value =
            serde_json::from_str(&near.does(&["ls", "--json"])).unwrap();
        serde_json::Value::take(&mut listed["computers"][0])
    };
    let there = listed();
    assert_eq!(there["name"], "box");
    assert_eq!(there["sessions"][0]["name"], "work");

    // It is asked anew at once, also when it was away often.
    for round in 0..6 {
        far.does(&["upgrade"]);
        let began = Instant::now();
        until("it is listed again", || {
            (listed()["reachable"] == true).then_some(())
        });
        let took = began.elapsed();
        assert!(took < Duration::from_secs(5), "{took:?} in round {round}");
    }

    drop(far);
    let away = listed();
    assert_eq!(away["reachable"], false, "{away}");
    let listed = near.does(&["ls"]);
    assert!(listed.contains("box can't be listed: "), "{listed}");
    assert!(listed.contains("here"), "{listed}");
}

#[test]
fn the_whole_list_has_the_computers_that_were_added() {
    let (near, far) = (Any::start(2), Any::start(2));
    near.adds(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    assert!(!near.does(&["ls"]).contains("box"));
    let listed = near.does(&["ls", "--all"]);
    assert!(listed.contains("box/work"), "{listed}");
    drop(far);
    let listed = near.does(&["ls", "--all", "--json"]);
    let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
    assert_eq!(listed["computers"][0]["reachable"], false, "{listed}");
}

#[test]
fn the_doctor_says_what_works_on_a_linked_computer() -> Result<(), Box<dyn std::error::Error>> {
    let (near, far) = (Any::start(2), Computer::new()?);
    let mut server = far.starts(&["--session", "work"])?;
    near.knows("satellites", &far.command(&[]));
    let said = near.does(&["doctor", "--remote", "box", "--json"]);
    let said: serde_json::Value = serde_json::from_str(&said)?;
    assert_eq!(said["host"], "box");
    let items = said["checklist"]["items"].as_array().unwrap();
    let is_there = |id| items.iter().any(|item| item["id"] == id);
    assert!(is_there("agent_status") && is_there("skill"), "{said}");
    let read = near.does(&["doctor", "--remote", "box"]);
    assert!(read.contains("What works on box"), "{read}");
    far.stops()?;
    server.wait()?;
    Ok(())
}

/// What the computer of that server is called.
fn name_of(server: &Any) -> String {
    let said = server.does(&["whoami", "--json"]);
    let said: serde_json::Value = serde_json::from_str(&said).unwrap();
    said["host"].as_str().unwrap().to_owned()
}

#[test]
fn a_file_is_copied_there_and_back() {
    let (near, far) = pair();
    let file = near.home().join("long.txt");
    // More than one piece.
    let text = "0123456789".repeat(150_000);
    std::fs::write(&file, &text).unwrap();
    let there = near.does(&["cp", file.to_str().unwrap(), "box:"]);
    let there = there.trim();
    assert!(there.starts_with(far.home().to_str().unwrap()), "{there}");
    assert_eq!(std::fs::read_to_string(there).unwrap(), text);

    let here = format!("{}:", name_of(&near));
    let back = near.does(&["cp", &format!("box:{there}"), &here]);
    assert_eq!(std::fs::read_to_string(back.trim()).unwrap(), text);

    let gone = near.says(&["cp", "box:/no-such-file", &here]);
    assert_eq!(gone.code, Some(1));
    assert!(gone.err.contains("doesn't exist on box"), "{gone:?}");
}

/// Which computer a name means, nobody has to guess.
#[test]
fn a_file_goes_to_no_other_computer_of_that_name() {
    let (hub, meant) = pair();
    let (near, other) = (Any::start(2), Any::start(2));
    near.adds(&other);
    let file = near.home().join("a.txt");
    std::fs::write(&file, "one").unwrap();
    let (file, at) = (file.to_str().unwrap(), hub.socket());

    let at_the_hub = ["--socket", at.to_str().unwrap(), "cp", file, "box:"];
    let there = near.does(&at_the_hub);
    let there = Path::new(there.trim());
    assert!(there.starts_with(meant.home()), "{there:?}");
    assert_eq!(std::fs::read_to_string(there).unwrap(), "one");

    // Linked too, but switched off.
    let config = near.home().join(".config/phux/config.toml");
    let mut known = std::fs::read_to_string(&config).unwrap();
    known.push_str("[[satellites]]\nname = \"box\"\nendpoint = \"ssh://off\"\nenabled = false\n");
    std::fs::write(&config, known).unwrap();
    let said = near.says(&["cp", file, "box:"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("switched off"), "{said:?}");
    assert_eq!(near.ran_there(), "");
}

/// It would stay here, and be said to be there.
#[test]
fn a_file_goes_to_an_added_computer_that_is_called_as_this_one() {
    let (near, other) = (Any::start(2), Any::start(2));
    near.adds(&other);
    let name = name_of(&near);
    let config = near.home().join(".config/phux/config.toml");
    let known = std::fs::read_to_string(&config).unwrap();
    let known = known.replace("name = \"box\"", &format!("name = \"{name}\""));
    assert!(known.contains(&name), "{known}");
    std::fs::write(&config, known).unwrap();
    let file = near.home().join("a.txt");
    std::fs::write(&file, "one").unwrap();
    let there = near.does(&["cp", file.to_str().unwrap(), &format!("{name}:")]);
    assert!(Path::new(there.trim()).starts_with(other.home()), "{there}");
}

#[test]
fn a_file_goes_to_the_computer_of_a_pane() {
    let (near, far) = pair();
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let file = near.home().join("a.txt");
    std::fs::write(&file, "one").unwrap();
    let file = file.to_str().unwrap();
    let there = near.does(&["cp", file, "box:", "--pane", "box/@1"]);
    assert!(Path::new(there.trim()).starts_with(far.home()), "{there}");
    let said = near.says(&["cp", file, "box:", "--pane", "box/@99"]);
    assert_eq!(said.code, Some(1), "{said:?}");
}

#[test]
fn a_large_message_crosses() {
    let (near, far) = pair();
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    // More than a client may say before HELLO. The computer there answers: its
    // terminal takes no line that long.
    let said = near.says(&["send-keys", "box/@1", &"a".repeat(20_000)]);
    assert!(said.err.contains("reads lines of at most"), "{said:?}");
}

#[test]
fn who_only_looks_does_so_there_too_and_cannot_take_it_back() {
    let (near, far) = pair();
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let mut hello = Hello::new("a test");
    hello.only_looks = Some(true);
    let mut looker = Client::through(&near.socket(), "box", hello);
    not_allowed("the others' leave", looker.ask(dismissed));

    looker.send(Hello::new("a test"));
    assert!(looker.last_words().contains("hello before"));
    assert!(looker.is_over());
}

/// What a server that passes a device on says of it, which only takes away.
#[test]
fn who_is_held_to_less_there_can_do_no_more() {
    let (near, far) = pair();
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let through = |words: &str| {
        let mut hello = Hello::new("a test");
        hello.within = Some(vec![words.to_owned()]);
        Client::through(&near.socket(), "box", hello)
    };
    not_allowed("the others' leave", through("observe@host").ask(dismissed));
    // One that it can't read gives nothing.
    not_allowed("the others' leave", through("everything").ask(dismissed));
}

#[test]
fn nothing_goes_over_a_way_before_hello() {
    let (near, _far) = pair();
    let mut client = Client::silent(&near.socket());
    client.send(to("box"));
    client.hear();
    client.send(ask::Ping { nonce: 1 });
    assert!(client.last_words().contains("HELLO comes first"));
    assert!(client.is_over());
}

#[test]
fn a_way_is_only_asked_for_first_and_only_once() {
    let (near, _far) = pair();
    let mut client = Client::new(&near.socket());
    client.send(to("box"));
    assert!(client.last_words().contains("hello before"));

    // The server there has linked nobody, and is no step to a third.
    let mut client = Client::through(&near.socket(), "box", Hello::new("a test"));
    client.send(to("box"));
    assert!(client.last_words().contains("hello before"));
}

#[test]
fn only_a_linked_computer_is_reached_and_that_by_its_name() {
    let (near, _far) = pair();
    for other in ["elsewhere", "ssh://box", "-oProxyCommand=true", ""] {
        let why = refusal(&near, other);
        assert!(why.contains("is linked here"), "{other}: {why}");
    }
}

/// ssh may end before the first message is written to it. It still said why.
#[test]
fn why_ssh_ended_is_told_though_nothing_could_be_said_to_it() -> std::io::Result<()> {
    let (near, _far) = pair();
    let closed = near.home().join("closed");
    let refuses = format!(
        "#!/bin/sh\nexec <&-\n: > '{}'\necho 'box: Permission denied (publickey).' >&2\nexit 255\n",
        closed.display()
    );
    std::fs::write(near.home().join("ssh"), refuses)?;
    let mut client = Client::silent(&near.socket());
    client.send(to("box"));
    let said = client.hear();
    assert!(matches!(said, ToClient::Done(_)), "{said:?}");
    until("ssh reads no more", || closed.exists().then_some(()));
    client.send(Hello::new("a test"));
    let why = client.last_words();
    assert!(why.contains("Permission denied"), "{why}");
    Ok(())
}

#[test]
fn both_ends_of_a_way_close_when_one_goes() {
    let (near, far) = pair();
    let mut client = Client::through(&near.socket(), "box", Hello::new("a test"));
    drop(far);
    until("the end", || client.is_over().then_some(()));
    // The server here goes on.
    near.does(&["ls"]);
}

#[test]
fn one_program_has_so_many_ways_and_no_more() {
    let (near, _far) = pair();
    let ways: Vec<Client> = (0..32)
        .map(|_| {
            let mut client = Client::silent(&near.socket());
            client.send(to("box"));
            client.hear();
            client
        })
        .collect();
    assert!(refusal(&near, "box").contains("too many"));
    drop(ways);
    until("a place", || {
        let mut client = Client::silent(&near.socket());
        client.send(to("box"));
        matches!(client.hear(), ToClient::Done(_)).then_some(())
    });
}
