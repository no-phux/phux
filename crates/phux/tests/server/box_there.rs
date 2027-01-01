//! A computer you added, from one 2.0 server to another. The way there is a
//! stand-in for ssh, which runs what it is given as that computer would.

use std::error::Error;
use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use bytes::BytesMut;
use phux_old_server::OldServer;
use phux_protocol::v2::client::{FromClient, Hello};

use crate::cli::Said;
use crate::client::Client;
use crate::common::PtyAttach;
use crate::devices::dials;
use crate::line::Computer;
use crate::phone::{Paired, Phone, serves};
use crate::server::{SOON, Server, built, until, until_within};

/// A server of either protocol.
pub enum Any {
    One { server: OldServer, home: PathBuf },
    Two(Server),
}

impl Any {
    pub fn start(protocol: u8) -> Self {
        if protocol == 2 {
            return Self::Two(Server::new());
        }
        let server = OldServer::start().unwrap();
        let home = server.dir().join("home");
        Self::One { server, home }
    }

    pub fn home(&self) -> &Path {
        match self {
            Self::One { home, .. } => home,
            Self::Two(server) => server.home.path(),
        }
    }

    pub fn socket(&self) -> PathBuf {
        match self {
            Self::One { server, .. } => server.socket.clone(),
            Self::Two(server) => server.socket(),
        }
    }

    pub fn says(&self, args: &[&str]) -> Said {
        let output = self.command(args).output().unwrap();
        Said {
            code: output.status.code(),
            out: String::from_utf8(output.stdout).unwrap(),
            err: String::from_utf8(output.stderr).unwrap(),
        }
    }

    /// Its person does this at a terminal.
    pub fn at_a_terminal(&self, verb: &str, args: &[&str]) -> PtyAttach {
        self.at_a_terminal_with(&[], verb, args)
    }

    /// The same with this in the environment too.
    pub fn at_a_terminal_with(
        &self,
        env: &[(&str, &PathBuf)],
        verb: &str,
        args: &[&str],
    ) -> PtyAttach {
        PtyAttach::start_client(verb, args, (100, 24), |_, command| {
            for (key, value) in command_env(self.home(), &self.socket()) {
                command.env(key, value);
            }
            for (key, value) in env {
                command.env(key, value);
            }
            command.env("XDG_CONFIG_HOME", self.home().join(".config"));
            command.cwd(self.home());
        })
    }

    /// At a 1.x server its own program does it. This phux would only start that,
    /// and on a Mac not from where the tests have it.
    pub fn does(&self, args: &[&str]) -> String {
        if let Self::One { server, .. } = self {
            return server.phux(args).unwrap();
        }
        let said = self.says(args);
        assert_eq!(said.code, Some(0), "{args:?}: {said:?}");
        said.out
    }

    /// Add `there` as `box`.
    pub fn adds(&self, there: &Self) {
        self.knows("remote", &there.command(&[]));
    }

    /// Have the server here reach `there` as `box`.
    pub fn links(&self, there: &Self) {
        self.knows("satellites", &there.command(&[]));
    }

    /// The commands that the stand-in for ssh was given.
    pub fn ran_there(&self) -> String {
        std::fs::read_to_string(self.home().join("ssh.log")).unwrap_or_default()
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = command(self.home(), &self.socket());
        command.args(args);
        command
    }

    /// Have `box` in the config, where phux runs as in `there`.
    pub fn knows(&self, as_one_of: &str, there: &Command) {
        stands_in(self.home(), there);
        let known = format!("[[{as_one_of}]]\nname = \"box\"\nendpoint = \"ssh://box\"\n");
        let config = self.home().join(".config/phux");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("config.toml"), known).unwrap();
    }
}

/// The shell on the screen is reached, and it is left again. Only what differs
/// from the last screen is painted, so no digit may be where it was before.
pub fn adds_up(person: &mut PtyAttach, sum: &str, is: &str) {
    let sum = format!("$(({sum}))").repeat(3);
    person.send(format!("clear; echo {sum}\r").as_bytes());
    person.await_painted(&[&is.repeat(3)], SOON);
    person.send(b"\x01d");
    assert!(person.wait_exit(SOON).success());
}

fn command(home: &Path, socket: &Path) -> Command {
    let mut command = Command::new(built("phux"));
    command
        .env_clear()
        .envs(command_env(home, socket))
        .current_dir(home);
    command
}

fn command_env(home: &Path, socket: &Path) -> [(&'static str, PathBuf); 5] {
    [
        ("HOME", home.to_owned()),
        ("PATH", "/usr/bin:/bin:/run/current-system/sw/bin".into()),
        ("SHELL", "/bin/sh".into()),
        ("PHUX_SOCKET", socket.to_owned()),
        ("PHUX_SSH", home.join("ssh")),
    ]
}

#[test]
fn a_block_on_an_added_computer_is_reached() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.adds(&far);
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
    for name in [&["snapshot", "box/work"][..], &["ls", "box/work"]] {
        near.does(name);
    }

    // A session here goes first, and a change never goes by a name.
    near.does(&["new", "--json", "-s", "box", "--", "/bin/cat"]);
    assert!(!near.does(&["ls", "box"]).contains("work"));
    let said = near.says(&["kill", "box/work", "--yes"]);
    assert!(said.err.contains("by its number"), "{said:?}");
    assert!(far.does(&["ls"]).contains("work"));
    near.does(&["kill", "box/@1", "--yes"]);
    until("it ends there", || {
        (far.says(&["snapshot", "@1"]).code != Some(0)).then_some(())
    });
    near.does(&["snapshot", "box"]);
}

/// The same number and the same name are here too, so a hint without the
/// computer would end the wrong one.
#[test]
fn a_hint_names_the_computer_that_was_meant() {
    for know in [Any::adds, Any::links] {
        let near = Any::start(2);
        let far = Any::start(2);
        know(&near, &far);
        for one in [&near, &far] {
            one.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
        }
        let there = until("the block there", || {
            let said = near.says(&["rm", "--yes", "box/@1"]);
            said.err.contains("running").then_some(said)
        });
        assert!(there.err.contains("`phux kill box/@1`"), "{there:?}");
        let session = near.says(&["rm", "--yes", "box/work"]);
        assert_ne!(session.code, Some(0));
        assert!(!session.err.contains("phux kill"), "{session:?}");
        assert!(session.err.contains("box/@N"), "{session:?}");
        let here = near.says(&["rm", "--yes", "work"]);
        assert!(here.err.contains("`phux kill work`"), "{here:?}");
        for one in [&near, &far] {
            one.does(&["snapshot", "@1"]);
        }
    }
}

/// Whether it was added or is linked, and nothing is set up there first.
#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn a_person_attaches_to_another_computer() {
    for know in [Any::adds, Any::links] {
        let near = Any::start(2);
        let far = Any::start(2);
        know(&near, &far);
        far.does(&["new", "--json", "-s", "work", "--", "/bin/sh"]);
        for (target, sum, is) in [("box", "40+2", "42"), ("box/work", "50+5", "55")] {
            adds_up(&mut near.at_a_terminal("attach", &[target]), sum, is);
            assert!(far.does(&["snapshot", "@1"]).contains(is));
        }
    }
}

#[test]
fn a_name_that_is_not_there_is_looked_for_in_the_right_place() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.adds(&far);
    near.at_a_terminal("attach", &["box/nothing"])
        .await_painted(&["phux ls box"], SOON);
    near.at_a_terminal("attach", &["nobox"])
        .await_painted(&["no session or computer called `nobox`"], SOON);
}

/// The server here is 2.0 and could show a session itself.
#[test]
fn attach_goes_over_ssh_when_told_so() {
    let near = Any::start(2);
    near.at_a_terminal("attach", &["--ssh", "box"])
        .await_painted(&["box over ssh"], SOON);
}

#[test]
fn a_computer_that_runs_1x_is_to_be_updated() {
    is_refused(Any::adds, "'box' runs phux 1.x");
}

#[test]
fn a_linked_computer_that_runs_1x_is_to_be_updated() {
    is_refused(
        Any::links,
        "phux there has to be updated: run `phux update` there",
    );
}

/// Over QUIC it hangs up before its refusal is out.
#[test]
fn over_quic_a_computer_that_runs_1x_is_to_be_updated() -> Result<(), Box<dyn Error>> {
    let far = Paired::at(Computer::old, |_| Ok("*@global".to_owned()))?;
    refuses_all(&has_box(&far, &format!("quic://{}", far.quic))?);
    ends_1x(far)
}

/// The one of 2.0 is two ports further, and nobody adds the computer again.
#[test]
fn a_2_0_server_beside_a_1x_one_is_reached() -> Result<(), Box<dyn Error>> {
    let (far, mut second) = beside_1x()?;
    for endpoint in endpoints(&far) {
        let near = has_box(&far, &endpoint)?;
        until("its door beside the other", || {
            let said = near.says(&["ls", "--remote", "box"]);
            said.out.contains("beside").then_some(())
        });
        assert!(near.does(&["ls", "box"]).contains("beside"), "{endpoint}");
        near.does(&["snapshot", "box/beside"]);
        near.does(&["doctor", "--remote", "box"]);
        // It gets as far as to look for the session there.
        near.at_a_terminal("attach", &["box/nothing"])
            .await_painted(&["phux ls box"], SOON);
    }
    far.here.stops()?;
    second.wait()?;
    ends_1x(far)
}

/// The 2.0 server waits some minutes before it takes the ports of one that ended.
/// Nobody is on them meanwhile.
#[test]
fn a_2_0_server_is_reached_as_soon_as_1x_has_ended() -> Result<(), Box<dyn Error>> {
    let (mut far, mut second) = beside_1x()?;
    let stands_in = || {
        let said = far.here.phux(&["status"]).ok()?;
        let both = said
            .out
            .matches("while that port is kept for phux 1.x")
            .count()
            == 2;
        both.then_some(())
    };
    until("its doors beside the others", stands_in);
    assert!(far.here.in_1x(&["kill", "--server"]).status()?.success());
    far.server.wait()?;
    for endpoint in endpoints(&far) {
        let near = has_box(&far, &endpoint)?;
        let listed = near.does(&["ls", "--remote", "box"]);
        assert!(listed.contains("beside"), "{endpoint}: {listed}");
        let (way, mut pipe) = pipes(&near)?;
        let mut app = Client::over(way);
        app.greet(Hello::new("a test"));
        drop(app);
        assert!(pipe.wait()?.success());
        let mut phone = Phone::new(far.target(&endpoint)?)?;
        phone.shows();
    }
    stands_in().ok_or("it had the ports already")?;
    until_within(Duration::from_secs(60), "that they are free", || {
        let said = far.here.phux(&["status"]).ok()?;
        let all = said
            .out
            .matches("it is free, and kept for three minutes")
            .count()
            == 2;
        all.then_some(())
    });
    far.here.stops()?;
    second.wait()?;
    Ok(())
}

/// The desktop app has its way there from `phux host-pipe`.
#[test]
fn a_pipe_reaches_a_2_0_server_beside_a_1x_one() -> Result<(), Box<dyn Error>> {
    let (far, mut second) = beside_1x()?;
    for endpoint in endpoints(&far) {
        let near = has_box(&far, &endpoint)?;
        until("its door beside the other", || {
            let said = near.says(&["ls", "--remote", "box"]);
            said.out.contains("beside").then_some(())
        });
        let (way, mut pipe) = pipes(&near)?;
        let mut app = Client::over(way);
        app.greet(Hello::new("a test"));
        let mut sessions = app.host_view().sessions.into_iter();
        assert!(
            sessions.any(|line| line.session.name == "beside"),
            "{endpoint}"
        );
        drop(app);
        assert!(pipe.wait()?.success());
    }
    far.here.stops()?;
    second.wait()?;
    ends_1x(far)
}

/// Over QUIC the refusal is not out before it hangs up, and the pipe says that.
#[test]
fn a_pipe_to_1x_alone_says_why_it_ends() -> Result<(), Box<dyn Error>> {
    let far = Paired::at(Computer::old, |_| Ok("*@global".to_owned()))?;
    let whys = [
        "lost attach loop io error: connection lost: ",
        "client offered 2.0.0, server requires 1.x; update the phux server",
    ];
    for (endpoint, why) in endpoints(&far).iter().zip(whys) {
        let near = has_box(&far, endpoint)?;
        let (mut way, mut pipe) = pipes(&near)?;
        let mut hello = BytesMut::new();
        FromClient::from(Hello::new("a test")).encode(&mut hello)?;
        way.write_all(&hello)?;
        let mut said = Vec::new();
        way.read_to_end(&mut said)?;
        let said = String::from_utf8_lossy(&said);
        assert!(said.contains(why), "{endpoint}: {said}");
        assert!(pipe.wait()?.success());
    }
    ends_1x(far)
}

/// A computer where 1.x has the usual ports and 2.0 those two further, with a
/// session `beside` in the 2.0 one.
fn beside_1x() -> Result<(Paired, Child), Box<dyn Error>> {
    let far = Paired::at(Computer::old, |_| Ok("*@global".to_owned()))?;
    let second = serves(&far.here, &far.here.socket(), far.quic, far.web)?;
    // Without it `phux new` would start one that has no ports.
    until("the 2.0 server", || {
        UnixStream::connect(far.here.socket()).ok()
    });
    far.here
        .does(&["new", "--json", "-s", "beside", "--", "/bin/cat"])?;
    Ok((far, second))
}

fn ends_1x(mut far: Paired) -> Result<(), Box<dyn Error>> {
    let mut stop = far.here.in_1x(&["kill", "--server"]);
    assert!(stop.status()?.success());
    far.server.wait()?;
    Ok(())
}

fn endpoints(far: &Paired) -> [String; 2] {
    [format!("quic://{}", far.quic), format!("wss://{}", far.web)]
}

/// One that has `far` as its `box`, at `endpoint`.
fn has_box(far: &Paired, endpoint: &str) -> std::io::Result<Any> {
    let near = Any::start(2);
    let config = near.home().join(".config/phux/config.toml");
    std::fs::create_dir_all(near.home().join(".config/phux"))?;
    std::fs::write(&config, "")?;
    dials(&config, "box", endpoint, &far.trust)?;
    Ok(near)
}

/// The way to `box` that `phux host-pipe` opened, and the pipe.
fn pipes(near: &Any) -> std::io::Result<(UnixStream, Child)> {
    let door = near.home().join("door");
    let listener = UnixListener::bind(&door)?;
    let mut pipe = near.command(&["host-pipe", "--", "box"]);
    let pipe = pipe.arg(&door).spawn()?;
    let (mut way, _) = listener.accept()?;
    let mut first = [0];
    way.read_exact(&mut first)?;
    assert_eq!(first, *b"\n", "the way is open");
    Ok((way, pipe))
}

/// Whatever is asked of a 1.x computer says what to do, and does nothing there.
fn is_refused(know: fn(&Any, &Any), unlisted: &str) {
    let near = Any::start(2);
    let far = Any::start(1);
    know(&near, &far);
    // It prints nothing by itself. The prompt of a shell may come after the first
    // look, and output that nobody saw is in the list.
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let is_there = || (far.does(&["ls", "--json"]), files_in(far.home()));
    let before = is_there();
    refuses_all(&near);
    let listed = near.does(&["ls", "--all"]);
    let unlisted = format!("box can't be listed: {unlisted}");
    assert!(listed.contains(&unlisted), "{listed}");
    assert_eq!(is_there(), before, "nothing starts or changes there");
}

/// What `near` asks of its `box`.
fn refuses_all(near: &Any) {
    let remedy = "run `phux update` there; until then `phux attach --ssh USER@HOST` goes to it";
    let refuses = |said: &str| {
        assert!(said.contains("'box' runs phux 1.x"), "{said}");
        assert!(said.contains(remedy), "{said}");
    };
    for args in [
        &["ls", "box"][..],
        &["ls", "--remote", "box"],
        &["snapshot", "box/@1"],
        &["send-keys", "box/@1", "echo typed", "Enter"],
        &["new", "--json", "--remote", "box", "-s", "more"],
    ] {
        let said = near.says(args);
        assert_ne!(said.code, Some(0), "{args:?}: {said:?}");
        refuses(&(said.out + &said.err));
    }
    for args in [&["box"][..], &["box/work"], &["--remote", "box", "work"]] {
        let mut person = near.at_a_terminal("attach", args);
        assert!(!person.wait_exit(SOON).success(), "{}", person.painted());
        refuses(&person.painted());
    }
}

/// What is in `dir`, at any depth.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_in(&path));
        }
        found.push(path);
    }
    found.sort();
    found
}

#[test]
fn the_version_there_is_not_that_of_here() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.adds(&far);
    assert!(
        near.does(&["version", "--remote", "box"])
            .contains("Server version")
    );
    far.does(&["kill", "--server", "--yes"]);
    let said = near.says(&["version", "--remote", "box"]);
    assert!(
        said.err.contains("no phux server runs on 'box'"),
        "{said:?}"
    );
}

#[test]
fn a_server_on_another_computer_is_not_ended_from_here() {
    for protocol in [1, 2] {
        let near = Any::start(protocol);
        let far = Any::start(protocol);
        near.adds(&far);
        let said = near.says(&["kill", "--server", "--remote", "box"]);
        assert_eq!(said.code, Some(2), "{said:?}");
        assert!(said.err.contains("local-socket only"), "{said:?}");
        far.does(&["ls"]);
    }
}

#[test]
fn what_is_opened_there_does_not_start_in_the_folder_here() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.adds(&far);
    let print = ["--", "/bin/sh", "-c", "pwd; exec cat"];
    near.does(
        &[
            &["new", "--remote", "box", "--json", "-s", "work"][..],
            &print,
        ]
        .concat(),
    );
    let there = far.home().file_name().unwrap().to_str().unwrap();
    let shown = until("the folder", || {
        let shown = far.does(&["snapshot", "@1"]);
        shown.contains('/').then_some(shown)
    });
    assert!(shown.contains(there), "{shown}");
}

#[test]
fn the_lua_of_a_client_works_on_an_added_computer() -> Result<(), Box<dyn std::error::Error>> {
    let near = Any::start(2);
    let far = Any::start(2);
    near.adds(&far);
    let script = r#"rex.action{ name = "make", title = "Make", run = function()
        assert(rex.call("session.create", { label = "made" }))
    end }"#;
    std::fs::write(near.home().join(".config/phux/init.lua"), script)?;
    let mut lua = command(near.home(), &near.socket())
        .args(["lua", "serve", "--host", "box"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut to = lua.stdin.take().ok_or("its input")?;
    to.write_all(b"{\"load\":{}}\n{\"run\":{\"name\":\"make\"}}\n")?;
    let lines = BufReader::new(lua.stdout.take().ok_or("its output")?).lines();
    let done = lines
        .map_while(Result::ok)
        .find(|line| line.starts_with("{\"done\""))
        .ok_or("no answer")?;
    assert!(done.contains("\"why\":null"), "{done}");
    drop(to);
    assert!(lua.wait()?.success());
    assert!(far.does(&["ls"]).contains("made"));
    assert!(!near.does(&["ls"]).contains("made"));
    Ok(())
}

/// Put the stand-in for ssh into `home`: phux runs as in `there`.
pub fn stands_in(home: &Path, there: &Command) {
    let phux = PathBuf::from(built("phux"));
    let mut env = OsString::new();
    for (key, value) in there.get_envs() {
        for part in [" ".as_ref(), key, "='".as_ref(), value.unwrap_or_default()] {
            env.push(part);
        }
        // Where that computer finds phux.
        if key == "PATH" {
            env.push(":");
            env.push(phux.parent().unwrap());
        }
        env.push("'");
    }
    // Without a command it is asked to sign in, or whether it has.
    let ssh = format!(
        "#!/bin/sh\nwhile [ $# -gt 0 ] && [ \"$1\" != -- ]; do shift; done\n\
         [ $# -gt 2 ] || exit 0\nshift 2\necho \"$*\" >> '{}'\n\
         exec env -i{} /bin/sh -c \"$*\"\n",
        home.join("ssh.log").display(),
        env.display(),
    );
    let path = home.join("ssh");
    std::fs::write(&path, ssh).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
}
