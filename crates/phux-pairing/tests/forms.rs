//! What the command line asks of `phux-edge`, on the built program.

#[path = "forms/network.rs"]
mod network;

use std::error::Error;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// A home with a program in the place of ssh. It notes what it is given of
/// secrets, which has to be nothing.
struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Tested<Self> {
        let home = tempfile::tempdir()?;
        let ssh = home.path().join("ssh");
        let script = "#!/bin/sh
env | grep -E '(CODE|TOKEN)=' >>\"$HOME/secrets\"
case \"$*\" in
*'-O check'*) exit 1 ;;
-G*) echo 'hostname 127.0.0.1'; exit 0 ;;
*gone*) echo 'connect to host gone: No route to host' >&2; exit 255 ;;
*bootstrap*) echo 'no such command' >&2; exit 2 ;;
*stdio-bridge*) exec /bin/cat ;;
*count*) wc -l; echo done >&2; exit 3 ;;
esac
";
        std::fs::write(&ssh, script)?;
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o700))?;
        std::fs::create_dir_all(home.path().join("config/phux"))?;
        Ok(Self(home))
    }

    fn edge(&self, words: &[&str]) -> Command {
        let home = self.0.path();
        let mut edge = Command::new(edge_bin());
        edge.env_clear()
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin")
            .env("XDG_RUNTIME_DIR", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("PHUX_SSH", home.join("ssh"))
            .env("PHUX_EDGE_TOKEN", "00ff")
            .env("PHUX_EDGE_CODE", "phux://connect?nothing")
            .stdin(Stdio::null())
            .args(words);
        edge
    }

    /// The lines that `pipe` says, as many as are asked for.
    fn lines(&self, words: &[&str], count: usize) -> Tested<String> {
        let (mut near, its_end) = UnixStream::pair()?;
        near.set_read_timeout(Some(Duration::from_secs(20)))?;
        let mut edge = self.edge(words);
        let mut child = edge.stdin(Stdio::from(OwnedFd::from(its_end))).spawn()?;
        drop(edge);
        let mut said = Vec::new();
        let (mut byte, mut ended) = ([0], 0);
        while ended < count && near.read(&mut byte)? == 1 {
            ended += usize::from(byte == *b"\n");
            said.push(byte[0]);
        }
        drop(near);
        child.wait()?;
        Ok(String::from_utf8(said)?)
    }

    fn secrets(&self) -> String {
        std::fs::read_to_string(self.0.path().join("secrets")).unwrap_or_default()
    }
}

fn answer(output: &Output) -> Tested<Value> {
    let said = String::from_utf8(output.stdout.clone())?;
    Ok(serde_json::from_str(said.lines().last().ok_or("nothing")?)?)
}

/// A server that only this computer reaches is not dialed, and nothing is made.
#[test]
fn doctor_says_what_is_there() -> Tested {
    let home = Home::new()?;
    let Output { stdout, status, .. } = home.edge(&["doctor", "--wss", "127.0.0.1:1"]).output()?;
    assert!(status.success());
    let said: Value = serde_json::from_slice(&stdout)?;
    let checks = said["checks"].as_array().ok_or("no checks")?;
    let all: Vec<_> = checks
        .iter()
        .map(|check| json!([check["name"], check["status"]]))
        .collect();
    assert_eq!(
        json!(all),
        json!([
            ["remote-cert", "warn"],
            ["token-store", "pass"],
            ["workload-authority", "pass"],
            ["remote-reachable", "pass"]
        ])
    );
    assert!(!home.0.path().join("state/phux/remote-cert.pem").exists());
    Ok(())
}

#[test]
fn an_address_is_called_or_refused_in_a_line() -> Tested {
    let home = Home::new()?;
    for (words, why) in [
        // Nobody knows who would answer there.
        (["--quic", "192.0.2.1:8788"], "refused refusing to dial"),
        (["--ws", "wss://192.0.2.1:8787"], "refused refusing to dial"),
        (
            ["--ws", "ws://192.0.2.1:8787"],
            "refused refusing plaintext",
        ),
        (["--quic", "nowhere"], "refused "),
        (["--ssh", "-oProxyCommand=id"], "refused '"),
    ] {
        let said = home.lines(&["pipe", words[0], words[1]], 1)?;
        assert!(said.starts_with(why), "{words:?}: {said}");
    }
    assert_eq!(home.lines(&["pipe", "--ssh", "box"], 1)?, "\n");
    // ssh finds out only later, and then it comes instead of a frame.
    let gone = home.lines(&["pipe", "--ssh", "gone"], 2)?;
    assert!(gone.starts_with("\nlost "), "{gone}");
    assert_eq!(home.secrets(), "", "ssh was given a secret");
    Ok(())
}

/// As after Ctrl-C, which a shell may have let it ignore.
#[test]
fn whoever_hangs_up_is_called_for_no_longer() -> Tested {
    let home = Home::new()?;
    // Who is asked here never answers.
    let silent = std::net::UdpSocket::bind("127.0.0.1:0")?;
    let at = silent.local_addr()?.to_string();
    for said in [&b""[..], b"hello"] {
        let (mut near, its_end) = UnixStream::pair()?;
        let mut edge = home.edge(&["pipe", "--quic", &at]);
        let mut child = edge.stdin(Stdio::from(OwnedFd::from(its_end))).spawn()?;
        drop(edge);
        silent.set_read_timeout(Some(Duration::from_secs(20)))?;
        silent.recv_from(&mut [0; 2048])?;
        near.write_all(said)?;
        assert!(child.try_wait()?.is_none());
        drop(near);
        let since = std::time::Instant::now();
        assert!(child.wait()?.success());
        assert!(since.elapsed() < Duration::from_secs(3));
    }
    Ok(())
}

#[test]
fn a_first_meeting_says_which_way_it_is_from_now_on() -> Tested {
    let home = Home::new()?;
    let met = home.edge(&["sign-in", "--ssh", "box"]).output()?;
    assert!(met.status.success());
    let said = answer(&met)?;
    assert_eq!(said["way"], "ssh");
    assert!(
        said["why"]
            .as_str()
            .is_some_and(|why| why.contains("exit 2"))
    );
    let gone = home.edge(&["sign-in", "--ssh", "gone"]).output()?;
    assert!(!gone.status.success() && gone.stdout.is_empty());
    assert!(String::from_utf8_lossy(&gone.stderr).contains("ssh to gone failed"));
    assert_eq!(home.secrets(), "", "ssh was given a secret");
    Ok(())
}

/// Its own words say why, and the command adds nothing.
#[test]
fn a_computer_that_can_not_be_added_is_no_answer() -> Tested {
    let home = Home::new()?;
    let mut without = home.edge(&["sign-in", "--remote", "box", "--no-enroll"]);
    let refused = without.env_remove("PHUX_EDGE_CODE").output()?;
    assert!(!refused.status.success() && refused.stdout.is_empty());
    let said = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(said.contains("box is not a registered host"), "{said}");
    let bad = home.edge(&["sign-in", "--remote", "box"]).output()?;
    assert!(!bad.status.success() && bad.stdout.is_empty());
    assert!(!home.0.path().join("config/phux/config.toml").exists());
    let start = home.edge(&["start", "box"]).output()?;
    assert_eq!(start.status.code(), Some(1));
    Ok(())
}

#[test]
fn a_computer_without_a_key_has_none_to_take_back() -> Tested {
    let home = Home::new()?;
    let none = home.edge(&["revoke-satellite", "--", "box"]).output()?;
    assert!(none.status.success(), "{none:?}");
    assert_eq!(answer(&none)?, json!({"revoked": 0}));
    Ok(())
}

/// One line after the other, until nobody asks.
#[test]
fn mail_for_a_hub_needs_one() -> Tested {
    let home = Home::new()?;
    let to_hub = ["mail-to-hub", "--within", "1000"];
    let asked = home.edge(&to_hub).output()?;
    assert_eq!(answer(&asked)?, json!({"hub": null}));
    let listed = home.edge(&["joined"]).output()?;
    assert_eq!(answer(&listed)?, json!({"joined": []}));
    for words in [
        &["mail-to-hub"][..],
        &["mail-to-hub", "--within", "99999999"],
    ] {
        assert_eq!(home.edge(words).output()?.status.code(), Some(2));
    }

    let uplink = |at: &str| {
        format!(
            "[[uplink]]\nname = \"box\"\nhub = \"{at}\"\nca-fingerprint = \"sha256:{}\"\n\
             client-cert = \"/none/cert\"\nclient-key = \"/none/key\"\n",
            "00".repeat(32)
        )
    };
    let config = home.0.path().join("config/phux/config.toml");
    std::fs::write(&config, uplink("127.0.0.1:1"))?;
    // Nobody who asks is there any more.
    assert_eq!(home.edge(&to_hub).output()?.status.code(), Some(2));
    let mut child = home
        .edge(&to_hub)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut caller = child.stdin.take().ok_or("no input")?;
    caller.write_all(b"{}\n")?;
    let away = child.wait_with_output()?;
    let error = answer(&away)?["error"].clone();
    assert_eq!(error["code"], "hub_not_asked", "{error}");
    let why = error["message"].to_string();
    assert!(why.contains("could not reach the hub 127.0.0.1:1"), "{why}");
    drop(caller);

    std::fs::write(&config, uplink("127.0.0.1:1") + &uplink("127.0.0.1:2"))?;
    let two = home.edge(&to_hub).output()?;
    assert_eq!(answer(&two)?["error"]["code"], "invalid_config");
    Ok(())
}

#[test]
fn pairing_answers_on_its_socket_alone() -> Tested {
    let home = Home::new()?;
    let (near, its_end) = UnixStream::pair()?;
    near.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut edge = home.edge(&["pair"]);
    edge.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = edge.stdin(Stdio::from(OwnedFd::from(its_end))).spawn()?;
    drop(edge);
    let tokens = home.0.path().join("tokens");
    let mut lines = BufReader::new(&near).lines();
    let mut asks = |ask: Value| -> Tested<Value> {
        writeln!(&near, "{ask}")?;
        Ok(serde_json::from_str(&lines.next().ok_or("it ended")??)?)
    };
    let mint = json!({"mint": {"tokens": tokens, "replace": null, "expires_in": null,
        "first_use_in": 600, "ticket": null, "guest": false, "confirm": false}});
    let made = asks(mint)?;
    assert!(made["token"].is_string(), "{made}");
    let revoked = asks(json!({"revoke": {"tokens": tokens, "id": made["id"]}}))?;
    assert_eq!(revoked["kind"], "token");
    near.shutdown(std::net::Shutdown::Both)?;
    let ended = child.wait_with_output()?;
    assert!(ended.status.success());
    assert!(ended.stdout.is_empty() && ended.stderr.is_empty());
    Ok(())
}

#[test]
fn a_command_runs_on_another_computer() -> Tested {
    let home = Home::new()?;
    let given = home.0.path().join("given");
    std::fs::write(&given, "one\ntwo\n")?;
    let mut run = home.edge(&["run", "--ssh", "box", "--", "count -l; exit 3"]);
    let done = run.stdin(std::fs::File::open(&given)?).output()?;
    assert!(done.status.success(), "{done:?}");
    let want = json!({"code": 3, "signal": null, "stdout": "2\n", "stderr": "done\n"});
    assert_eq!(answer(&done)?, want);
    let gone = home
        .edge(&["run", "--ssh", "gone", "--", "true"])
        .output()?;
    assert_eq!(answer(&gone)?["code"], 255);
    Ok(())
}

#[test]
fn an_address_of_one_that_was_added_is_asked() -> Tested {
    let home = Home::new()?;
    let nobody = home.edge(&["probe", "--", "box", "quic://127.0.0.1:1"]);
    let nobody = { nobody }.output()?;
    assert_eq!(nobody.status.code(), Some(1));
    assert!(answer(&nobody)?["error"]["message"].is_string());
    let token = home.0.path().join("token");
    std::fs::write(&token, "00".repeat(32))?;
    std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600))?;
    let config = format!(
        "[[remote]]\nname = \"box\"\nendpoint = \"ssh://box\"\ntoken-file = \"{}\"\n",
        token.display()
    );
    std::fs::write(home.0.path().join("config/phux/config.toml"), config)?;
    let silent = std::net::UdpSocket::bind("127.0.0.1:0")?;
    let at = format!("quic://{}", silent.local_addr()?);
    for at in [at.as_str(), "ssh://box"] {
        let mut asked = home.edge(&["probe", "--", "box", at]);
        let asked = asked.env("PHUX_DIRECT_PROBE_TIMEOUT_MS", "300").output()?;
        assert!(asked.status.success(), "{asked:?}");
        let said = answer(&asked)?;
        assert_eq!(said["answers"], false);
        assert!(said["why"].is_string());
    }
    Ok(())
}

const KEY: &str = "agagagagagagagagagagagagaa";

/// For a block that is called as an option is.
fn share_link<'a>(key: &'a str, secs: &'a str) -> Vec<&'a str> {
    let server = ["share-link", "--socket", "/nowhere", "--block"];
    [&server[..], &[key, "--secs", secs, "--", "--host"]].concat()
}

#[test]
fn there_is_no_link_to_a_server_that_nobody_reaches() -> Tested {
    let home = Home::new()?;
    let none = home.edge(&share_link(KEY, "60")).output()?;
    assert_eq!(none.status.code(), Some(2));
    let said = answer(&none)?;
    assert_eq!(said["error"]["code"], "usage_error", "{said}");
    assert!(
        said["error"]["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("paired mode"))
    );
    assert!(
        !home.0.path().join("state").exists(),
        "a credential was made"
    );
    Ok(())
}

/// Where no administrator said anything, and without asking anybody of the network.
#[test]
fn a_host_of_this_computer_is_where_it_is() -> Tested {
    let home = Home::new()?;
    for (words, at) in [
        (&["may-forward"][..], json!([])),
        (&["may-forward", "--agent"], json!([])),
        (&["may-forward", "--from", "::1"], json!([])),
        (
            &["may-forward", "--", "localhost", "80"],
            json!(["127.0.0.1:80", "[::1]:80"]),
        ),
        (&["may-forward", "--", "::1", "80"], json!(["[::1]:80"])),
    ] {
        let said = answer(&home.edge(words).output()?)?;
        assert_eq!(said, json!({"at": at}), "{words:?}");
    }
    // Too long for a name, so that nobody is asked for it.
    let long = format!("--agent{}", "x".repeat(300));
    let none = home.edge(&["may-forward", "--", &long, "80"]).output()?;
    assert_eq!(none.status.code(), Some(1));
    let why = answer(&none)?["error"]["message"].to_string();
    assert!(why.contains("nobody knows the name --agent"), "{why}");
    Ok(())
}

/// Nothing is done by half when a word is not known.
#[test]
fn words_that_are_not_known_end_it() -> Tested {
    let home = Home::new()?;
    for words in [
        &["pipe", "--quic", "127.0.0.1:1", "--new"][..],
        &["pipe", "--quic", "127.0.0.1:1", "--ca-fingerprint", "x"],
        &["pipe", "--ssh"],
        &["sign-in", "--ssh", "box", "--new"],
        &["sign-in", "--remote"],
        &["start"],
        &["run", "--ssh", "box", "--", "a", "b"],
        &["run", "--ssh", "-oProxyCommand=id", "--", "a"],
        &["probe", "--", "box"],
        &["enroll", "--", "box"],
        &["enroll", "--ssh", "box", "--", "a/b"],
        // Nothing is on descriptor 3.
        &["enroll-link", "--", "box"],
        &["join"],
        &["workload"],
        &["workload", "nothing"],
        &["workload", "authority", "--init", "--rotate"],
        &["workload", "add-key", "--expires-in", "1"],
        &["workload", "grant", "--", "one"],
        &["workload", "sync-managed", "one", "two"],
        &["ticket", "--expires-in", "soon", "--", "box"],
        &["ticket", "--expires-in", "59", "--", "box"],
        &["ticket", "--expires-in", "86401", "--", "box"],
        &[
            "enroll",
            "--ssh",
            "box",
            "--role",
            "satellite",
            "--hardware-key",
            "--",
            "box",
        ],
        &["settle", "--ssh", "box", "--fresh", "/a.pem", "--", "box"],
        &["pair", "more"],
        &["may-forward", "--new"],
        &["may-forward", "--from", "box"],
        &["may-forward", "--", "box"],
        &["may-forward", "--", "box", "70000"],
        // Without a socket there is nobody to answer.
        &["pair"],
        &["revoke-satellite", "a", "b"],
        &share_link("x", "60"),
        &share_link(KEY, "0"),
        &share_link(KEY, "86401"),
        &["share-link", "--session", KEY, "--ttl", "60", "--", "a"],
        &share_link(KEY, "60")[..7],
    ] {
        let ended = home.edge(words).output()?;
        assert_eq!(ended.status.code(), Some(2), "{words:?}");
    }
    Ok(())
}

/// Everything that `phux workload` does, with its own words in the answer.
#[test]
fn keys_are_signed_listed_and_taken_back() -> Tested {
    let home = Home::new()?;
    let asks = |words: &[&str], given: &str| -> Tested<(Value, Option<i32>)> {
        let mut edge = home.edge(&[&["workload"], words].concat());
        let mut edge = edge
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = edge.stdin.take().ok_or("no stdin")?;
        // Most read nothing of it.
        let _ = stdin.write_all(given.as_bytes());
        drop(stdin);
        let said = edge.wait_with_output()?;
        Ok((answer(&said)?, said.status.code()))
    };
    let (missing, code) = asks(&["authority"], "")?;
    assert_eq!(
        (&missing["error"]["code"], code),
        (&json!("workload"), Some(1))
    );
    let (made, code) = asks(&["authority", "--init"], "")?;
    assert_eq!(code, Some(0), "{made}");
    assert_eq!(made["payload"], Value::Null);

    let request = rcgen::CertificateParams::new([])?
        .serialize_request(&rcgen::KeyPair::generate()?)?
        .pem()?;
    let adds = [
        "add-key",
        "--scope",
        "observe@host",
        "--scope",
        "input@host",
    ];
    let adds = [&adds[..], &["--expires-in", "3600", "--cert-stdout"]].concat();
    let (added, code) = asks(&adds, &request)?;
    assert_eq!(code, Some(0), "{added}");
    let chain = added["payload"].as_str().ok_or("no certificate")?;
    assert!(chain.starts_with("-----BEGIN CERTIFICATE-----"));
    let id = added["document"]["credential_id"].as_str().ok_or("no id")?;
    for (verb, count) in [("grant", 3), ("ungrant", 2)] {
        let (done, code) = asks(&[verb, "--", id, "create@host"], "")?;
        assert_eq!(code, Some(0), "{done}");
        let (listed, _) = asks(&["list"], "")?;
        let scopes = &listed["document"]["credentials"][0]["scopes"];
        assert_eq!(scopes.as_array().map(Vec::len), Some(count), "{listed}");
        assert!(listed["prose"][0].is_string());
    }
    assert_eq!(asks(&["revoke", "--", id], "")?.1, Some(0));
    assert_eq!(
        asks(&["list"], "")?.0["document"]["credentials"][0]["status"],
        "revoked"
    );
    Ok(())
}

/// Read at run time, as the tests may run in another checkout.
fn edge_bin() -> String {
    ["CARGO_BIN_EXE_phux-edge", "NEXTEST_BIN_EXE_phux-edge"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok())
        .unwrap_or_default()
}
