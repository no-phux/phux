//! What `phux policy` and `phux relay` ask of it.

use std::io::{Read as _, Write as _};
use std::net::UdpSocket;
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitStatus, Stdio};

use serde_json::{Value, json};

use super::{Home, Tested, answer};

#[test]
fn it_says_which_build_it_is() -> Tested {
    let home = Home::new()?;
    let said = String::from_utf8(home.edge(&["--version"]).output()?.stdout)?;
    assert_eq!(said, concat!("phux-edge ", env!("CARGO_PKG_VERSION"), "\n"));
    let more = home.edge(&["--version", "now"]).output()?;
    assert_eq!(more.status.code(), Some(2));
    Ok(())
}

#[test]
fn a_policy_is_said_in_every_form() -> Tested {
    let home = Home::new()?;
    let plain = home.edge(&["policy"]).output()?;
    assert!(plain.status.success());
    let plain = answer(&plain)?;
    assert!(
        plain["document"]["features"]["relay"].is_object(),
        "{plain}"
    );
    assert!(plain["lines"][0].is_string());
    assert_eq!(plain["explained"], json!([]));
    assert!(plain["is_trusted"].is_boolean());
    assert!(plain.get("summary").is_some() && plain["warnings"].is_array());

    let words = ["policy", "--transport", "ws", "--host", "build.example"];
    let one = answer(&home.edge(&words).output()?)?;
    let decisions = &one["document"]["explain"]["decisions"];
    assert_eq!(decisions.as_array().map(Vec::len), Some(1), "{one}");
    assert!(
        one["explained"][0]
            .as_str()
            .is_some_and(|line| line.starts_with("ws "))
    );

    for bad in [
        &["policy", "--transport", "pigeon"][..],
        &["policy", "--peer", "here"],
        &["policy", "show"],
    ] {
        assert_eq!(home.edge(bad).output()?.status.code(), Some(2), "{bad:?}");
    }
    Ok(())
}

/// `relay connect`, with `token` on descriptor 3 as its starter gives it.
fn connects(home: &Home, words: &[&str], token: &str) -> Tested<(Value, ExitStatus, String)> {
    let (mut near, far) = UnixStream::pair()?;
    near.write_all(token.as_bytes())?;
    drop(near);
    let edge = home.edge(&[&["relay", "connect"], words].concat());
    let envs = edge
        .get_envs()
        .filter_map(|(name, value)| Some((name, value?)));
    let done = Command::new("/bin/sh")
        .args(["-c", "exec \"$0\" \"$@\" 3<&0 </dev/null"])
        .arg(edge.get_program())
        .args(edge.get_args())
        .env_clear()
        .envs(envs)
        .stdin(Stdio::from(OwnedFd::from(far)))
        .output()?;
    Ok((answer(&done)?, done.status, String::from_utf8(done.stderr)?))
}

#[test]
fn a_relay_is_paired_and_its_token_kept_for_the_server() -> Tested {
    let home = Home::new()?;
    let paired = home
        .edge(&["relay", "pair", "--route", "studio"])
        .output()?;
    assert!(paired.status.success());
    let paired = answer(&paired)?;
    assert_eq!(paired["route"], "studio");
    let token = paired["token"].as_str().ok_or("no token")?;

    let pin = paired["cert_fingerprint"]
        .as_str()
        .ok_or("no fingerprint")?;
    let words = ["--cert-fingerprint", pin, "--", "relay.example:4433"];
    let (kept, status, said) = connects(&home, &words, &format!("{token}\n"))?;
    assert!(status.success(), "{kept}");
    assert_eq!(kept["relay"], "relay.example:4433");
    assert_eq!(kept["cert_fingerprint"], pin);
    assert!(!kept.to_string().contains(token) && !said.contains(token));
    let file = kept["token_file"].as_str().ok_or("no file")?;
    assert_eq!(std::fs::read_to_string(file)?.trim(), token);
    let mode = std::fs::metadata(file)?.permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    // The entry is for whoever asked.
    assert!(!home.0.path().join("config/phux/config.toml").exists());

    for (words, token) in [
        (&words[..], "no token"),
        (&["--", "other.example:1"], token),
        (&["--", "no port"], token),
    ] {
        let (no, status, _) = connects(&home, words, token)?;
        assert_eq!(status.code(), Some(1), "{no}");
        assert_eq!(no["error"]["code"], "usage_error");
    }
    Ok(())
}

#[test]
fn a_relay_runs_until_it_is_ended() -> Tested {
    let home = Home::new()?;
    for bad in [
        &["relay"][..],
        &["relay", "fly"],
        &["relay", "run"],
        &[
            "relay",
            "run",
            "--listen",
            "127.0.0.1:0",
            "--max-conns",
            "0",
        ],
    ] {
        assert_eq!(home.edge(bad).output()?.status.code(), Some(2), "{bad:?}");
    }
    // Free a moment ago.
    let at = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let mut relay = home
        .edge(&["relay", "run", "--listen", &at])
        .stderr(Stdio::piped())
        .spawn()?;
    let mut shown = relay.stderr.take().ok_or("no stderr")?;
    let (mut said, mut byte) = (Vec::new(), [0]);
    // The banner, and after it the line of the log.
    while !String::from_utf8_lossy(&said).contains("max_conns=") && shown.read(&mut byte)? == 1 {
        said.push(byte[0]);
    }
    let said = String::from_utf8_lossy(&said).into_owned();
    assert!(said.contains(&at) && said.contains("max_conns="), "{said}");
    assert!(relay.try_wait()?.is_none());
    relay.kill()?;
    relay.wait()?;
    Ok(())
}
