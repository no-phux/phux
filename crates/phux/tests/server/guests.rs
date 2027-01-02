//! Somebody who is invited to one block, over the network.

use std::error::Error;
use std::process::Child;

use serde_json::{Value, json};

use crate::devices::dials;
use crate::line::Computer;
use crate::paired;
use crate::phone::doors;
use crate::server::until;

pub type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// A server that others can pair with, and its own two sessions.
pub struct Host {
    pub here: Computer,
    pub server: Child,
    pub quic: String,
    pub web: String,
}

impl Drop for Host {
    fn drop(&mut self) {
        let stopped = self.here.stops();
        let _ = self.server.wait();
        assert!(stopped.is_ok() || std::thread::panicking());
    }
}

impl Host {
    pub fn new() -> Tested<Self> {
        Self::on(Computer::new()?)
    }

    /// The same there, with its phux.
    pub fn on(here: Computer) -> Tested<Self> {
        paired::write_paired_policy(&here.home.path().join(".config/phux/config.toml"));
        here.does(&["workload", "authority", "--init"])?;
        let (quic, web) = doors().ok_or("no free ports")?;
        let (quic, web) = (quic.to_string(), web.to_string());
        let server = Self::serves(&here, &quic, &web)?;
        let host = Self {
            here,
            server,
            quic,
            web,
        };
        host.here
            .does(&["new", "--json", "-s", "secret", "--", "/bin/cat"])?;
        Ok(host)
    }

    /// Start one, which answers when this returns.
    fn serves(here: &Computer, quic: &str, web: &str) -> Tested<Child> {
        let args = [
            "server",
            "--session",
            "plan",
            "--quic",
            quic,
            "--listen",
            web,
        ];
        let server = here.command(&args).env("PHUX_WS_SECURE", "1").spawn()?;
        until("the server", || {
            (here.phux(&["ls"]).ok()?.code == Some(0)).then_some(())
        });
        Ok(server)
    }

    /// End it, and start one in its place.
    pub fn starts_again(&mut self) -> Tested {
        self.here.stops()?;
        self.follows()
    }

    /// Start one where the last has ended, or was killed.
    pub fn follows(&mut self) -> Tested {
        self.server.wait()?;
        self.server = Self::serves(&self.here, &self.quic, &self.web)?;
        Ok(())
    }

    pub fn status(&self, id: &str) -> Option<String> {
        Some(self.guest(id).ok()?["status"].as_str()?.to_owned())
    }

    pub fn invites(&self, args: &[&str]) -> Value {
        self.asks_for_a_link(&[&["pair", "--json", "--only"][..], args].concat())
    }

    /// What a verb answers that makes a link.
    pub fn asks_for_a_link(&self, args: &[&str]) -> Value {
        until("a door to pair with", || {
            let said = self.here.phux(args).ok()?;
            (said.code == Some(0)).then(|| said.json())
        })
    }

    /// The link that a person is given. On an address of this computer alone
    /// phux makes none.
    pub fn link(&self, pair: &Value) -> Tested<String> {
        let text = |key: &str| {
            pair[key]
                .as_str()
                .ok_or_else(|| format!("no {key}: {pair}"))
        };
        Ok(format!(
            "https://phux.sh/connect?url=wss://{}&quic=quic://{}&fp={}&ca={}#enroll={}&token={}",
            self.web,
            self.quic,
            text("cert_fingerprint")?,
            text("ca_fingerprint")?,
            text("enrollment_ticket")?,
            text("token")?,
        ))
    }

    fn guest(&self, id: &str) -> Tested<Value> {
        let listed = self.here.phux(&["pair", "ls", "--json"])?.json();
        let mut all = listed["guests"].as_array().ok_or("no guests")?.iter();
        let found = all.find(|guest| guest["id"] == id);
        Ok(found.ok_or("not in the list")?.clone())
    }
}

/// Another server, which ends also when the test fails.
struct Second(Child);

impl Drop for Second {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// One link, one person, one block.
#[test]
fn a_guest_has_one_block_and_nothing_else() -> Tested {
    let host = Host::new()?;
    let ana = Computer::new()?;
    let asked = ["plan", "--may", "type", "--as", "Ana"];
    let pair = host.invites(&asked);
    assert_eq!(pair["only"]["may"], "type", "{pair}");
    let id = pair["enrollment_ticket_id"].as_str().ok_or("no id")?;
    assert_eq!(host.guest(id)?["status"], "invited");
    let link = host.link(&pair)?;
    ana.does(&["host", "add", "box", "--code", &link])?;
    let again = Computer::new()?;
    let used = again.phux(&["host", "add", "box", "--code", &link])?;
    assert_ne!(used.code, Some(0), "the link works twice: {used:?}");
    let guest = host.guest(id)?;
    assert_eq!(guest["status"], "active", "{guest}");
    assert_eq!(guest["name"], "Ana (guest)");

    let listed = ana.phux(&["ls", "--json", "--remote", "box"])?;
    assert_eq!(listed.code, Some(0), "{listed:?}");
    assert!(listed.out.contains("plan"), "{listed:?}");
    assert!(!listed.out.contains("secret"), "{listed:?}");

    ana.does(&["send-keys", "box/@1", "echo from-$((40+2))", "Enter"])?;
    until("what she typed", || {
        let seen = ana.phux(&["snapshot", "box/@1"]).ok()?;
        seen.out.contains("from-42").then_some(())
    });
    for args in [
        &["snapshot", "box/@2"][..],
        &["send-keys", "box/@2", "x"],
        &["kill", "--yes", "box/@1"],
        &["rename", "box/@1", "mine"],
        &["run", "box/@2", "true"],
        &["new", "--json", "-s", "more", "--remote", "box"],
    ] {
        let said = ana.phux(args)?;
        assert_ne!(said.code, Some(0), "{args:?}: {said:?}");
        assert!(!said.err.contains("Usage:"), "{args:?}: {said:?}");
    }
    let listed: Value = serde_json::from_str(&host.here.phux(&["ls", "--json"])?.out)?;
    let sessions = listed["sessions"].as_array().ok_or("no sessions")?;
    // By its name: a random key may have the same letters.
    assert!(sessions.iter().all(|one| one["name"] != "more"), "{listed}");

    // The token of the link is none without what was enrolled with it.
    let home = again.home.path();
    let config = home.join(".config/phux/config.toml");
    if !config.exists() {
        std::fs::create_dir_all(home.join(".config/phux"))?;
        std::fs::write(&config, "")?;
    }
    let token = home.join("token");
    std::fs::write(&token, pair["token"].as_str().ok_or("no token")?)?;
    let more = format!(
        "token-file = \"{}\"\ncert-fingerprint = \"{}\"\n",
        token.display(),
        pair["cert_fingerprint"].as_str().ok_or("no pin")?
    );
    dials(&config, "quic", &format!("quic://{}", host.quic), &more)?;
    dials(&config, "web", &format!("wss://{}", host.web), &more)?;
    for way in ["quic", "web"] {
        let said = again.phux(&["ls", "--json", "--remote", way])?;
        assert_ne!(said.code, Some(0), "{way}: {said:?}");
    }
    Ok(())
}

/// Who only looks does not type, and is out at once when it is taken back.
#[test]
fn a_guest_is_out_when_revoked_and_when_the_block_goes() -> Tested {
    let host = Host::new()?;
    let (ana, ben) = (Computer::new()?, Computer::new()?);
    let mut ids = Vec::new();
    for (one, name) in [(&ana, "Ana"), (&ben, "Ben")] {
        let pair = host.invites(&["plan", "--as", name]);
        let added = one.phux(&["host", "add", "box", "--code", &host.link(&pair)?])?;
        // It names what works for them, and nothing that is refused.
        assert!(added.out.contains("phux ls --remote box"), "{added:?}");
        assert!(!added.out.contains("phux doctor"), "{added:?}");
        assert_eq!(one.phux(&["ls", "--remote", "box"])?.code, Some(0));
        let kill = one.phux(&["kill", "box/@1"])?;
        assert_eq!(kill.err.matches("on 'box'").count(), 1, "{kill:?}");
        let typed = one.phux(&["send-keys", "box/@1", "x"])?;
        assert_ne!(typed.code, Some(0), "{typed:?}");
        ids.push(
            pair["enrollment_ticket_id"]
                .as_str()
                .ok_or("no id")?
                .to_owned(),
        );
    }
    // Only who invited them says how long that lasts.
    let renewed = ana.phux(&["host", "renew", "box"])?;
    assert_eq!(renewed.code, Some(2), "{renewed:?}");
    let way = "phux host add box --code LINK";
    assert!(renewed.err.contains(way), "{renewed:?}");
    // Each of them has a connection open when it ends.
    let mut watches = Vec::new();
    for one in [&ana, &ben] {
        let mut watch = one.command(&["watch", "--json", "box/@1"]);
        watches.push(watch.stdout(std::process::Stdio::null()).spawn()?);
        assert_eq!(one.phux(&["snapshot", "box/@1"])?.code, Some(0));
    }
    let is_out = |one: &Computer, watch: &mut Child| {
        until("the end of the connection", || watch.try_wait().ok()?);
        let said = one.phux(&["snapshot", "box/@1"])?;
        assert_ne!(said.code, Some(0), "{said:?}");
        assert!(
            said.err.contains("doesn't take this computer's key"),
            "{said:?}"
        );
        assert!(
            said.err.contains("phux host add box --code LINK"),
            "{said:?}"
        );
        Ok::<_, Box<dyn Error>>(())
    };
    for watch in &mut watches {
        assert!(watch.try_wait()?.is_none(), "it is not open");
    }
    host.here.does(&["pair", "revoke", &ids[0]])?;
    is_out(&ana, &mut watches[0])?;
    assert_eq!(host.guest(&ids[0])?["status"], "revoked");
    assert_eq!(host.guest(&ids[1])?["status"], "active");
    assert_eq!(ben.phux(&["snapshot", "box/@1"])?.code, Some(0));

    host.here.does(&["kill", "--yes", "@1"])?;
    is_out(&ben, &mut watches[1])?;
    until("the guest's end", || {
        (host.guest(&ids[1]).ok()?["status"] == "revoked").then_some(())
    });
    Ok(())
}

/// Another computer starts what the owner left in one block, as often as it
/// likes, and has nothing else.
#[test]
fn a_key_starts_what_the_owner_left_in_a_block() -> Tested {
    let host = Host::new()?;
    let ran = host.here.home.path().join("ran");
    let script = format!(
        "pwd >> {0}; echo work-$((40+2)); cd /; exit 3",
        ran.display()
    );
    let spawn = [
        "spawn", "--json", "--retain", "--", "/bin/sh", "-c", &script,
    ];
    let made = host.here.phux(&spawn)?;
    assert_eq!(made.code, Some(0), "{made:?}");
    let at = made.json()["block"]["at"]
        .as_str()
        .ok_or("no id")?
        .to_owned();
    let runs = || std::fs::read_to_string(&ran).unwrap_or_default();
    let ran_times = |times: usize| {
        until("so many runs", || {
            let all = runs();
            let all: Vec<_> = all.lines().collect();
            assert!(all.len() <= times, "{all:?}");
            assert!(all.iter().all(|folder| *folder == all[0]), "{all:?}");
            (all.len() == times).then_some(())
        });
    };
    ran_times(1);

    let gone = host
        .here
        .phux(&["pair", "--only", "@1", "--may", "start"])?;
    assert_ne!(gone.code, Some(0));
    assert!(gone.err.contains("--retain"), "{gone:?}");
    let pair = host.invites(&[&at, "--may", "start", "--as", "nightly"]);
    assert_eq!(pair["only"]["may"], "start", "{pair}");
    // Whoever hands it out reads what that is.
    let shown = &pair["only"]["runs"];
    assert_eq!(shown["argv"], json!(["/bin/sh", "-c", script]), "{pair}");
    let folder = shown["directory"].as_str().ok_or("no folder")?;
    assert_eq!(runs().lines().next(), Some(folder), "{pair}");
    let id = pair["enrollment_ticket_id"].as_str().ok_or("no id")?;
    let far = Computer::new()?;
    far.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    assert_eq!(host.guest(id)?["may"], "start");

    let there = format!("box/{at}");
    let starts = |more: &[&str]| far.phux(&[&["relaunch", "--json", &there][..], more].concat());
    let first = starts(&[])?;
    assert_eq!(first.code, Some(0), "{first:?}");
    ran_times(2);
    let run = first.json()["run"].as_u64().ok_or("no run")?;
    assert_eq!(run, 2, "{first:?}");
    let run = run.to_string();
    // It sees how that went.
    let waited = far.phux(&["resource", "wait", "--json", "--timeout", "20", &there])?;
    assert_eq!(waited.code, Some(0), "{waited:?}");
    assert_eq!(waited.json()["exit"]["status"], 3, "{waited:?}");
    let seen = far.phux(&["snapshot", &there])?;
    assert!(seen.out.contains("work-42"), "{seen:?}");

    // Who asks for the same run twice gets it once.
    let next = starts(&["--after", &run])?;
    assert_eq!(next.code, Some(0), "{next:?}");
    ran_times(3);
    let again = starts(&["--after", &run])?;
    assert_ne!(again.code, Some(0), "{again:?}");
    assert!(again.err.contains("ran_since"), "{again:?}");

    for args in [
        &["send-keys", &there, "x"][..],
        &["snapshot", "box/@1"],
        &["relaunch", "box/@1"],
        &["kill", "--yes", &there],
        &["spawn", "--json", "--remote", "box", "--", "/bin/true"],
        &["new", "--json", "-s", "more", "--remote", "box"],
    ] {
        let said = far.phux(args)?;
        assert_ne!(said.code, Some(0), "{args:?}: {said:?}");
        assert!(!said.err.contains("Usage:"), "{args:?}: {said:?}");
    }
    host.here.does(&["pair", "revoke", id])?;
    let ended = starts(&[])?;
    assert_ne!(ended.code, Some(0), "{ended:?}");
    ran_times(3);
    Ok(())
}

/// A page is started by a key like anything else. This one finds no browser.
#[test]
fn a_key_starts_a_page() -> Tested {
    let host = Host::new()?;
    let config = host.here.home.path().join(".config/phux/config.toml");
    let said = std::fs::read_to_string(&config)?;
    let browser = "[defaults]\nbrowser = [\"/no/such/browser\"]\n";
    let said = said.replacen("[defaults]\n", browser, 1);
    assert!(said.contains(browser), "{said}");
    std::fs::write(&config, said)?;
    let address = "http://a.invalid/?do=it";
    let opens = [
        "spawn",
        "--retain",
        "--session",
        "plan",
        "--app",
        "chrome",
        "--browser",
        address,
    ];
    let said = host.here.phux(&opens)?;
    assert!(said.err.contains("/no/such/browser"), "{said:?}");
    let state = |at: Option<&str>| -> Tested<Value> {
        let listed = host.here.phux(&["ls", "--json"])?.json();
        let mut blocks = listed["blocks"].as_array().ok_or("no blocks")?.iter();
        let page =
            blocks.find(|one| at.map_or(one["creator"] == "sh.phux.page", |at| one["at"] == at));
        Ok(page.ok_or("no page")?.clone())
    };
    let page = state(None)?;
    let at = page["at"].as_str().ok_or("no id")?;
    let pair = host.invites(&[at, "--may", "start"]);
    let runs = &pair["only"]["runs"];
    assert_eq!(runs["whole"], address, "{pair}");
    assert_eq!(runs["note"], "http://a.invalid/…", "{pair}");
    let far = Computer::new()?;
    far.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    let there = format!("box/{at}");
    for run in 2..4 {
        let again = until("it is over", || {
            let said = far.phux(&["relaunch", "--json", &there]).ok()?;
            (!said.err.contains("still_running")).then_some(said)
        });
        assert_eq!(again.json()["run"], run, "{again:?}");
        assert!(!format!("{again:?}").contains("do=it"), "{again:?}");
    }
    let no = far.phux(&["relaunch", "box/@1"])?;
    assert_ne!(no.code, Some(0), "{no:?}");
    Ok(())
}

/// A guest is one of the server that has the block, for as long as it has it.
#[test]
fn a_guest_stays_over_a_restart_and_only_while_there_is_the_block() -> Tested {
    let mut host = Host::new()?;
    let ana = Computer::new()?;
    let pair = host.invites(&["plan", "--as", "Ana"]);
    let id = pair["enrollment_ticket_id"].as_str().ok_or("no id")?;
    ana.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    host.starts_again()?;
    let looks = || ana.phux(&["snapshot", "box/@1"]);
    until("the way in again", || {
        (looks().ok()?.code == Some(0)).then_some(())
    });

    // Another server of the same person has none of these blocks.
    let beside = host.here.home.path().join("beside.sock");
    let server = |args: &[&str]| host.here.command_at(&beside, args);
    let mut second = Second(server(&["server", "--session", "other"]).spawn()?);
    until("the second server", || {
        let listed = server(&["ls"]).output().ok()?;
        listed.status.success().then_some(())
    });
    // It has looked whom to end by the time it has ended.
    let stopped = server(&["server", "stop", "--yes"]).output()?;
    assert!(stopped.status.success(), "{stopped:?}");
    second.0.wait()?;
    assert_eq!(host.status(id).as_deref(), Some("active"));
    assert_eq!(looks()?.code, Some(0));

    // The server ends before the closing of the block is final.
    host.here.does(&["kill", "--yes", "@1"])?;
    host.starts_again()?;
    until("the guest's end", || {
        (host.status(id)? == "revoked").then_some(())
    });
    assert_ne!(looks()?.code, Some(0));
    Ok(())
}

/// The blocks that they were invited to are in the store that was replaced.
#[test]
fn guests_end_when_the_server_begins_anew() -> Tested {
    let mut host = Host::new()?;
    let ana = Computer::new()?;
    let pair = host.invites(&["plan", "--as", "Ana"]);
    let id = pair["enrollment_ticket_id"].as_str().ok_or("no id")?;
    ana.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    assert_eq!(host.status(id).as_deref(), Some("active"));
    host.here.stops()?;
    host.server.wait()?;
    host.here.does(&["server", "restore", "--empty", "--yes"])?;
    host.follows()?;
    until("the guest's end", || {
        (host.status(id)? == "revoked").then_some(())
    });
    assert_ne!(ana.phux(&["ls", "--remote", "box"])?.code, Some(0));
    Ok(())
}

/// After a rollback the file may be that of a newer phux.
#[test]
fn others_are_listed_and_revoked_when_the_guests_can_not_be_read() -> Tested {
    let host = Host::new()?;
    host.invites(&["plan", "--as", "Ana"]);
    let other = host.here.phux(&["pair", "--json", "--enroll"])?.json();
    let [token, ticket] = ["credential_id", "enrollment_ticket_id"].map(|key| &other[key]);
    let [token, ticket] = [token, ticket].map(|id| id.as_str().unwrap_or_default());
    let found = std::process::Command::new("find")
        .arg(host.here.home.path())
        .args(["-name", "guests", "-type", "f"])
        .output()?;
    let path = String::from_utf8(found.stdout)?;
    let written = std::fs::read_to_string(path.trim())?;
    let newer = written.replace("\"look\"", "\"conduct\"");
    assert_ne!(newer, written);
    std::fs::write(path.trim(), newer)?;

    let listed = host.here.phux(&["pair", "ls", "--json"])?;
    assert_eq!(listed.code, Some(0), "{listed:?}");
    assert!(listed.out.contains(token), "{listed:?}");
    assert!(listed.json()["guests"].is_null(), "{listed:?}");
    host.here.does(&["pair", "revoke", token])?;
    host.here.does(&["workload", "revoke", ticket])?;
    let more = host.here.phux(&["pair", "--json", "--enroll"])?.json();
    let more = more["enrollment_ticket_id"].as_str().ok_or("no ticket")?;
    host.here.does(&["pair", "revoke", more])?;
    let said = host.here.phux(&["pair", "revoke", "t-00000000"])?;
    assert_ne!(said.code, Some(0), "{said:?}");
    Ok(())
}
