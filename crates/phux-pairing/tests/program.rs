//! The program itself, started as `phuxd` starts it.

use std::error::Error;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

/// Longer than anything here takes on a busy machine.
const SOON: Duration = Duration::from_secs(30);

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// It, with a home of its own and nothing of this user's.
fn program(home: &tempfile::TempDir) -> Command {
    program_for(home, &[])
}

/// The same with these words in front.
fn program_for(home: &tempfile::TempDir, first: &[&str]) -> Command {
    let mut program = Command::new(edge_bin());
    program
        .env_clear()
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .env("XDG_RUNTIME_DIR", home.path())
        .env("PHUX_NO_AUTO_LISTEN", "1")
        .args(first)
        .arg("--socket")
        .arg(home.path().join("phux2.sock"));
    program
}

struct Edge {
    child: Child,
    words: BufReader<UnixStream>,
    hands: Option<UnixStream>,
}

impl Edge {
    fn start(program: &mut Command) -> Tested<Self> {
        let (hands, its_hands) = UnixStream::pair()?;
        let mut edge = Self::log(program.stdout(Stdio::from(OwnedFd::from(its_hands))))?;
        edge.hands = Some(hands);
        Ok(edge)
    }

    /// With words alone, as the log is started.
    fn log(program: &mut Command) -> Tested<Self> {
        let (words, its_words) = UnixStream::pair()?;
        words.set_read_timeout(Some(SOON))?;
        let child = program
            .stdin(Stdio::from(OwnedFd::from(its_words)))
            .stderr(Stdio::piped())
            .spawn()?;
        // The command has the other ends too, until it starts another.
        program.stdin(Stdio::null()).stdout(Stdio::null());
        Ok(Self {
            child,
            words: BufReader::new(words),
            hands: None,
        })
    }

    fn hears(&mut self) -> Tested<Value> {
        let mut line = String::new();
        if self.words.read_line(&mut line)? == 0 {
            let mut log = String::new();
            let from = self.child.stderr.as_mut().ok_or("no log")?;
            from.read_to_string(&mut log)?;
            return Err(format!("it ended: {log}").into());
        }
        Ok(serde_json::from_str(&line)?)
    }

    fn says(&mut self, word: &Value) -> Tested {
        Ok(writeln!(self.words.get_mut(), "{word}")?)
    }

    /// Its end, and what it wrote in its log.
    fn ends(mut self) -> Tested<Output> {
        // Its words end with it.
        drop(self.words.read_to_end(&mut Vec::new()));
        Ok(self.child.wait_with_output()?)
    }
}

#[test]
fn it_listens_and_ends_when_it_is_told() -> Tested {
    let home = tempfile::tempdir()?;
    // Who may come in has to be said first.
    let output = Edge::start(program(&home).args(["--quic", "127.0.0.1:0"]))?.ends()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("[policy] mode"));
    let config = home.path().join("config/phux");
    std::fs::create_dir_all(&config)?;
    std::fs::write(
        config.join("config.toml"),
        "[policy]\nmode = \"paired\"\ntailnet-owner = true\n",
    )?;
    let mut edge = Edge::start(program(&home).args(["--quic", "127.0.0.1:0"]))?;
    let build = env!("CARGO_PKG_VERSION");
    assert_eq!(edge.hears()?, json!({ "edge": build }));
    edge.says(&json!({ "server": build }))?;
    let listeners = loop {
        let heard = edge.hears()?;
        if heard["listeners"][0]["bound"] == json!(true) {
            break heard;
        }
    };
    assert_eq!(listeners["listeners"][0]["transport"], json!("quic"));
    edge.says(&json!({ "paired": null, "ask": 6 }))?;
    let paired = loop {
        let heard = edge.hears()?;
        if heard["ask"] == json!(6) {
            break heard;
        }
    };
    assert_eq!(paired["tailnet_owner"], json!(true));
    edge.says(&json!({ "ends": "stopping" }))?;
    let output = edge.ends()?;
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {log}", output.status);
    Ok(())
}

/// Asked before there is a server, and with no socket to one.
#[test]
fn it_says_beforehand_why_it_would_not_start() -> Tested {
    let home = tempfile::tempdir()?;
    let check = |args: &[&str], (name, value)| {
        let mut program = program_for(&home, &["--check"]);
        program.args(args).env(name, value);
        program.stdin(Stdio::null()).output()
    };
    let nothing = ("LANG", "C");
    assert!(check(&[], nothing)?.status.success());
    let refused = [
        (&["--quic", "127.0.0.1:0"][..], nothing, "[policy] mode"),
        (
            &[],
            ("PHUX_WORKLOAD_MTLS", "1"),
            "PHUX_WORKLOAD_MTLS is retired",
        ),
        (
            &[],
            ("PHUX_WORKLOAD_KEYS", "/no/keys"),
            "PHUX_WORKLOAD_KEYS",
        ),
    ];
    for (args, set, why) in refused {
        let said = check(args, set)?;
        assert_eq!(said.status.code(), Some(1), "{said:?}");
        assert!(
            String::from_utf8_lossy(&said.stderr).contains(why),
            "{said:?}"
        );
    }
    Ok(())
}

/// Settings that are no longer used have to be right all the same.
#[test]
fn it_says_which_settings_it_would_not_start_with() -> Tested {
    let home = tempfile::tempdir()?;
    let file = home.path().join("some.toml");
    let reads = |text: &str| {
        std::fs::write(&file, text)?;
        let mut program = Command::new(edge_bin());
        program.env_clear().env("HOME", home.path());
        program.args(["reads".as_ref(), file.as_os_str()]).output()
    };
    let starts = reads("[defaults]\nretain-on-exit = true\n")?;
    assert!(starts.status.success(), "{starts:?}");
    let said = reads("[voice]\nenabled = true\n")?;
    assert_eq!(said.status.code(), Some(1), "{said:?}");
    let why = String::from_utf8_lossy(&said.stderr);
    assert!(why.contains("some.toml: voice.enabled: unknown"), "{why}");
    Ok(())
}

#[test]
fn without_its_server_it_is_gone() -> Tested {
    let home = tempfile::tempdir()?;
    let mut edge = Edge::start(&mut program(&home))?;
    edge.hears()?;
    edge.words.get_ref().shutdown(std::net::Shutdown::Write)?;
    let output = edge.ends()?;
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {log}", output.status);
    Ok(())
}

/// Nothing says who may come in, as on most computers.
#[test]
fn without_a_policy_it_still_says_who_is_paired() -> Tested {
    let home = tempfile::tempdir()?;
    let mut edge = Edge::start(program(&home).env("PHUX_PROFILE", "default"))?;
    edge.hears()?;
    edge.says(&json!({ "server": env!("CARGO_PKG_VERSION") }))?;
    let mut says = || {
        edge.says(&json!({ "paired": null, "ask": 6 }))?;
        loop {
            let heard = edge.hears()?;
            if heard["ask"] == json!(6) {
                return Tested::Ok(heard);
            }
        }
    };
    let none = json!({
        "paired": [], "starts": [], "tailnet_owner": false, "why": null, "ask": 6
    });
    assert_eq!(says()?, none);
    let state = home.path().join("state/phux");
    std::fs::create_dir_all(&state)?;
    std::fs::write(state.join("workload-keys"), "{")?;
    let said = says()?;
    assert!(
        said["paired"].is_null() && said["why"].is_string(),
        "{said}"
    );
    Ok(())
}

#[test]
fn of_another_build_it_is_of_no_use() -> Tested {
    let home = tempfile::tempdir()?;
    let mut edge = Edge::start(&mut program(&home))?;
    edge.hears()?;
    edge.says(&json!({ "server": "0.0.0" }))?;
    assert_eq!(edge.ends()?.status.code(), Some(1));
    Ok(())
}

#[test]
fn with_a_folder_it_keeps_the_log_there() -> Tested {
    let home = tempfile::tempdir()?;
    let mut alone = program(&home);
    let output = alone.arg("--log").stdin(Stdio::null()).output()?;
    // It has other words before that one here.
    assert_eq!(output.status.code(), Some(2));

    let dir = home.path().join("audit");
    let mut log = Command::new(edge_bin());
    log.env_clear()
        .env("HOME", home.path())
        .stdout(Stdio::null());
    let mut log = Edge::log(log.arg("--log").arg(&dir))?;
    assert_eq!(log.hears()?, json!({ "log": env!("CARGO_PKG_VERSION") }));
    let missing = json!({ "n": 1, "count": 2, "from": 0, "to": 1 });
    log.says(&json!({ "missing": missing }))?;
    assert_eq!(
        log.hears()?,
        json!({ "wrote": 1, "counted": [], "settled": false })
    );
    log.says(&json!({ "ends": true }))?;
    assert!(log.ends()?.status.success());
    let written = std::fs::read_to_string(dir.join("audit.jsonl"))?;
    assert_eq!(written.lines().count(), 1, "{written}");
    Ok(())
}

/// The system writes a part of a record and then no more, as on a full disk.
#[test]
fn a_log_on_a_full_disk_says_what_is_in_it_and_the_next_goes_on() -> Tested {
    let home = tempfile::tempdir()?;
    let dir = home.path().join("audit");
    let starts = |script: &str| {
        let mut log = Command::new("/bin/sh");
        log.env_clear()
            .env("HOME", home.path())
            .stdout(Stdio::null())
            .args(["-c", script])
            .arg(edge_bin())
            .arg("--log")
            .arg(&dir);
        Edge::log(&mut log)
    };
    let lines = |from: u64| {
        (from..=100)
            .map(|n| json!({ "missing": { "n": n, "count": n, "from": 0, "to": 1 } }).to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut log = starts("trap '' XFSZ; ulimit -f 8; exec \"$0\" \"$@\"")?;
    writeln!(log.words.get_mut(), "{}", lines(1))?;
    assert!(log.hears()?["log"].is_string());
    let mut wrote = 0;
    loop {
        let said = log.hears()?;
        let Some(further) = said["wrote"].as_u64() else {
            assert!(said["failed"].is_string(), "{said}");
            break;
        };
        wrote = further;
    }
    assert!((1..100).contains(&wrote), "{wrote}");
    assert!(!log.ends()?.status.success());

    let mut log = starts("exec \"$0\" \"$@\"")?;
    writeln!(log.words.get_mut(), "{}", lines(wrote + 1))?;
    log.says(&json!({ "ends": true }))?;
    assert!(log.ends()?.status.success());
    // Each once, in one chain.
    assert_eq!(phux_edge::audit::verify_dir(&dir)?.failure, None);
    let counts: Vec<_> = phux_edge::audit::tail(&dir, 200, None)?
        .iter()
        .map(|one| one.detail["count"].as_u64())
        .collect();
    assert_eq!(counts, (1..=100).map(Some).collect::<Vec<_>>());
    Ok(())
}

/// It, with a program in the place of ssh, and the end that a command has.
fn pipe(home: &tempfile::TempDir, words: &[&str]) -> Tested<Edge> {
    pipe_with(home, "", words)
}

/// The same, with one more computer in the config.
fn pipe_with(home: &tempfile::TempDir, more: &str, words: &[&str]) -> Tested<Edge> {
    let ssh = home.path().join("ssh");
    // Whatever comes goes back, as if a server were there.
    let script = "#!/bin/sh
case \"$*\" in
*'-O check'*) ;;
*BatchMode=yes*) echo silent ;;
*) echo asks ;;
esac >>\"$HOME/ssh-ran\"
case \"$*\" in
*'-O check'*) exit 1 ;;
*gone*) echo 'connect to host gone: No route to host' >&2; exit 255 ;;
*away*) echo 'me@away: Permission denied (publickey).' >&2; exit 255 ;;
*stdio-bridge*) exec /bin/cat ;;
esac
";
    std::fs::write(&ssh, script)?;
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o700))?;
    let hosts = ["box", "gone", "away"]
        .map(|name| format!("[[remote]]\nname = \"{name}\"\nendpoint = \"ssh://{name}\"\n"));
    let config = home.path().join("config/phux");
    std::fs::create_dir_all(&config)?;
    std::fs::write(config.join("config.toml"), hosts.concat() + more)?;
    let mut pipe = Command::new(edge_bin());
    pipe.env_clear()
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .env("PHUX_SSH", &ssh)
        .stdout(Stdio::null())
        .args(words);
    Edge::log(&mut pipe)
}

#[test]
fn a_command_has_its_way_to_another_computer() -> Tested {
    let home = tempfile::tempdir()?;
    let mut way = pipe(&home, &["pipe", "box"])?;
    let mut said = String::new();
    way.words.read_line(&mut said)?;
    assert_eq!(said, "\n");
    let mut frame = vec![0, 0, 0, 9];
    frame.resize(13, 0xee);
    way.words.get_mut().write_all(&frame)?;
    let mut back = vec![0; 13];
    way.words.read_exact(&mut back)?;
    assert_eq!(back, frame);
    way.words.get_ref().shutdown(std::net::Shutdown::Both)?;
    assert!(way.ends()?.status.success());
    Ok(())
}

/// The terminal may be drawn on by then.
#[test]
fn neither_its_login_nor_its_connection_asks() -> Tested {
    let home = tempfile::tempdir()?;
    let mut way = pipe(&home, &["pipe", "box"])?;
    let mut said = String::new();
    way.words.read_line(&mut said)?;
    // Once a frame came back, both have run.
    let mut frame = [0, 0, 0, 1, 0xee];
    way.words.get_mut().write_all(&frame)?;
    way.words.read_exact(&mut frame)?;
    way.words.get_ref().shutdown(std::net::Shutdown::Both)?;
    assert!(way.ends()?.status.success());
    let ran = std::fs::read_to_string(home.path().join("ssh-ran"))?;
    assert!(ran.lines().count() >= 2, "{ran}");
    assert!(ran.lines().all(|how| how == "silent"), "{ran}");
    Ok(())
}

#[test]
fn a_command_hears_in_a_line_why_there_is_no_way() -> Tested {
    let home = tempfile::tempdir()?;
    for (host, why) in [
        ("a;id", "refused "),
        ("ssh://-oProxyCommand=id", "refused '"),
        ("gone", "lost "),
        ("away", "sign-in me@away: Permission denied"),
    ] {
        let mut way = pipe(&home, &["pipe", "--start", host])?;
        // ssh finds out only later, and then it comes instead of a frame.
        let mut said = String::new();
        way.words.read_to_string(&mut said)?;
        assert!(said.trim_start().starts_with(why), "{host}: {said}");
        assert!(way.ends()?.status.success());
    }
    for words in [
        &["pipe"][..],
        &["pipe", "box", "more"],
        &["sign-in"],
        &["is-old"],
    ] {
        assert_eq!(pipe(&home, words)?.ends()?.status.code(), Some(2));
    }
    Ok(())
}

/// Only its exit code says it, so each answer has its own.
#[test]
fn what_is_not_old_is_told_apart() -> Tested {
    let home = tempfile::tempdir()?;
    // Who is asked here never answers.
    let silent = std::net::UdpSocket::bind("127.0.0.1:0")?;
    let quic = format!(
        "[[remote]]\nname = \"silent\"\nendpoint = \"quic://{}\"\n",
        silent.local_addr()?
    );
    for (host, code) in [("box", 1), ("a;id", 1), ("nowhere", 1), ("silent", 3)] {
        assert_eq!(
            pipe_with(&home, &quic, &["is-old", host])?
                .ends()?
                .status
                .code(),
            Some(code),
            "{host}"
        );
    }
    assert!(!home.path().join("ssh-ran").exists());
    Ok(())
}

#[test]
fn by_itself_it_says_what_it_is_for() -> Tested {
    let home = tempfile::tempdir()?;
    let output = program(&home).stdin(Stdio::null()).output()?;
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("phux starts this program"));
    let output = program(&home).arg("--hub").output()?;
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("`--hub` is not known"));
    Ok(())
}

/// Read at run time, as the tests may run in another checkout.
fn edge_bin() -> String {
    ["CARGO_BIN_EXE_phux-edge", "NEXTEST_BIN_EXE_phux-edge"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok())
        .unwrap_or_default()
}
