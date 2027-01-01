//! The same through `phux-edge`, which writes no entry: that is up to whoever
//! asks, as the command line in Blood does.

use std::process::Command;

use serde_json::json;

use super::*;

/// `phux-edge`, which is built beside phux (`cargo build -p phux-pairing`).
fn edge(of: &Computer, args: &[&str]) -> Tested<Command> {
    let edge = Path::new(&built("phux")).with_file_name("phux-edge");
    if !edge.exists() {
        return Err(format!("{} is not built", edge.display()).into());
    }
    let phux = of.command(&[]);
    let mut edge = Command::new(edge);
    edge.env_clear()
        .current_dir(of.home.path())
        .stdin(std::process::Stdio::null())
        .args(args);
    for (name, value) in phux.get_envs() {
        edge.env(name, value.unwrap_or_default());
    }
    edge.env("PHUX_SSH", of.home.path().join("ssh"));
    Ok(edge)
}

/// What it answers, and its exit code.
fn asks(of: &Computer, args: &[&str]) -> Tested<(Value, Option<i32>)> {
    answered(&mut edge(of, args)?)
}

fn answered(edge: &mut Command) -> Tested<(Value, Option<i32>)> {
    let said = edge.output()?;
    let out = String::from_utf8(said.stdout)?;
    let last = out.lines().last().ok_or_else(|| {
        let err = String::from_utf8_lossy(&said.stderr).into_owned();
        format!("no answer: {err}")
    })?;
    Ok((serde_json::from_str(last)?, said.status.code()))
}

/// The same with a secret on descriptor 3.
fn given(of: &Computer, secret: &str, args: &[&str]) -> Tested<(Value, Option<i32>)> {
    let file = of.home.path().join("secret");
    fs::write(&file, secret)?;
    let edge = edge(of, args)?;
    let mut shell = Command::new("/bin/sh");
    shell
        .args(["-c", "exec 3<secret; rm secret; exec \"$0\" \"$@\""])
        .arg(edge.get_program())
        .args(edge.get_args())
        .env_clear()
        .current_dir(of.home.path());
    for (name, value) in edge.get_envs() {
        shell.env(name, value.unwrap_or_default());
    }
    answered(&mut shell)
}

/// Write what was answered into the entry `box`, as it was asked for.
fn records(of: &Computer, answer: &Value) -> Tested {
    let path = of.home.path().join(".config/phux/config.toml");
    let text = fs::read_to_string(&path).unwrap_or_default();
    let mut config: toml::Table = toml::from_str(&text)?;
    let all = config
        .entry("remote")
        .or_insert_with(|| toml::Value::Array(Vec::new()));
    let all = all.as_array_mut().ok_or("no list")?;
    if all.is_empty() {
        all.push(toml::Value::Table(toml::Table::new()));
    }
    let entry = all[0].as_table_mut().ok_or("no entry")?;
    for key in [
        "name",
        "endpoint",
        "direct",
        "token_file",
        "cert_fingerprint",
        "client_cert",
        "client_key",
        "ssh",
    ] {
        if let Some(value) = answer[key].as_str() {
            entry.insert(key.replace('_', "-"), value.into());
        }
    }
    fs::create_dir_all(path.parent().ok_or("no folder")?)?;
    Ok(fs::write(path, toml::to_string(&config)?)?)
}

fn text(value: &Value) -> Tested<&str> {
    Ok(value.as_str().ok_or("no text")?)
}

impl Enrolled {
    fn enrolls(&self) -> Tested<Value> {
        let at = self.add[6].as_str();
        let words = ["enroll", "--ssh", "me@127.0.0.1", "--endpoint", at];
        let words = [&words[..], &["--no-service", "--quiet", "--", "box"]].concat();
        let (answer, code) = asks(&self.near, &words)?;
        assert_eq!(code, Some(0), "{answer}");
        assert_eq!(answer["certificate"]["status"], "enrolled", "{answer}");
        assert_eq!(answer["warnings"], json!([]));
        Ok(answer)
    }

    fn settles(
        &self,
        fresh: &Value,
        held: Option<&str>,
        how: &str,
    ) -> Tested<(Value, Option<i32>)> {
        let fresh = text(&fresh["client_cert"])?;
        let words = ["settle", "--ssh", "me@127.0.0.1", "--fresh", fresh, how];
        let held = held.map_or(vec![], |held| vec!["--held", held]);
        asks(&self.near, &[&words[..], &held, &["--", "box"]].concat())
    }
}

#[test]
fn no_key_goes_that_an_entry_names() -> Tested {
    let both = Enrolled::new()?;
    let first = both.enrolls()?;
    let token = text(&first["token_file"])?;
    assert_eq!(fs::metadata(token)?.permissions().mode() & 0o777, 0o600);
    assert!(both.entry().is_err(), "it wrote an entry");
    records(&both.near, &first)?;
    let first_id = first["certificate"]["credential_id"].clone();
    both.is_let_in_as(&first_id)?;
    let first_cert = text(&first["client_cert"])?;

    // One that nobody is going to name is taken back.
    both.loses("token-file")?;
    let unused = both.enrolls()?;
    let (refused, code) = both.settles(&unused, Some(first_cert), "--recorded")?;
    assert_eq!(code, Some(1), "{refused}");
    assert!(refused["error"]["message"].is_string());
    assert_eq!(both.known("active")?.len(), 2);
    assert_eq!(
        both.settles(&unused, Some(first_cert), "--dropped")?.1,
        Some(0)
    );
    assert_eq!(both.known("active")?, std::slice::from_ref(&first_id));
    assert!(!Path::new(text(&unused["client_cert"])?).exists());
    assert!(Path::new(first_cert).exists());

    both.loses("token-file")?;
    let second = both.enrolls()?;
    records(&both.near, &second)?;
    let second_id = second["certificate"]["credential_id"].clone();
    assert_eq!(both.settles(&second, None, "--dropped")?.1, Some(1));
    let (settled, code) = both.settles(&second, Some(first_cert), "--recorded")?;
    assert_eq!(code, Some(0), "{settled}");
    let want =
        json!({"previous_credential_id": first_id, "previous_revoked": true, "warnings": []});
    assert_eq!(settled, want);
    both.is_let_in_as(&second_id)?;
    assert!(!Path::new(first_cert).exists());

    // No file of a person goes.
    let own = both.near.home.path().join("own.pem");
    fs::copy(text(&second["client_cert"])?, &own)?;
    let own = json!({"client_cert": own});
    assert!(both.settles(&own, None, "--dropped").is_err());
    assert!(Path::new(text(&own["client_cert"])?).exists());

    let asked = ["probe", "--", "box", text(&second["endpoint"])?];
    assert_eq!(asks(&both.near, &asked)?.0["answers"], true);
    both.ends()
}

/// Entries besides the one of a computer, which name files as they like.
fn also(of: &Computer, entry: &str) -> Tested<impl FnOnce() -> Tested> {
    let path = of.home.path().join(".config/phux/config.toml");
    let before = fs::read_to_string(&path)?;
    fs::write(&path, format!("{before}\n{entry}"))?;
    Ok(move || Ok(fs::write(path, before)?))
}

/// Whoever names it, and by which file.
#[test]
fn a_key_that_any_entry_names_stays() -> Tested {
    let both = Enrolled::new()?;
    let old = both.enrolls()?;
    records(&both.near, &old)?;
    both.loses("token-file")?;
    let new = both.enrolls()?;
    let (old_cert, old_key) = (text(&old["client_cert"])?, text(&old["client_key"])?);
    let (new_cert, new_key) = (text(&new["client_cert"])?, text(&new["client_key"])?);
    let home = both.near.home.path();
    let linked = |file: &str, name: &str| -> Tested<String> {
        let link = home.join(name);
        std::os::unix::fs::symlink(file, &link)?;
        Ok(link.display().to_string())
    };
    let copied = home.join("copy.pem").display().to_string();
    fs::copy(new_cert, &copied)?;
    let (link, old_link) = (linked(new_cert, "new.pem")?, linked(old_cert, "old.pem")?);
    let refuses = |entry: &str, words: &[&str]| -> Tested {
        let undo = also(&both.near, entry)?;
        let fresh = ["settle", "--ssh", "me@127.0.0.1", "--fresh", new_cert];
        let (said, code) = asks(&both.near, &[&fresh[..], words, &["--", "box"]].concat())?;
        assert_eq!(code, Some(1), "{entry} {words:?}: {said}");
        let why = text(&said["error"]["message"])?;
        assert!(why.contains("names a key that would go"), "{why}");
        for file in [old_cert, old_key, new_cert, new_key] {
            assert!(Path::new(file).exists(), "{file}");
        }
        assert_eq!(both.known("active")?.len(), 2);
        undo()
    };
    let remote = |cert: &str, key: &str| {
        format!(
            "[[remote]]\nname = \"two\"\nendpoint = \"quic://127.0.0.1:1\"\n\
             client-cert = \"{cert}\"\nclient-key = \"{key}\"\n"
        )
    };
    let satellite =
        |cert: &str, key: &str| remote(cert, key).replace("[[remote]]", "[[satellites]]");
    for entry in [&remote as &dyn Fn(&str, &str) -> String, &satellite] {
        for cert in [new_cert, &link, &copied] {
            refuses(&entry(cert, new_key), &["--dropped"])?;
        }
    }
    records(&both.near, &new)?;
    for held in [
        &["--held", old_cert, "--held-key", old_key][..],
        &["--held-key", old_key],
        // Of another pair than the certificate.
        &["--held", new_cert, "--held-key", old_key],
    ] {
        let words = [held, &["--recorded"]].concat();
        refuses(&remote(old_cert, old_key), &words)?;
        refuses(&satellite(&old_link, old_key), &words)?;
    }
    // Nobody names it now.
    let settled = both.settles(&new, Some(old_cert), "--recorded")?;
    assert_eq!(settled.0["previous_revoked"], true, "{settled:?}");
    both.ends()
}

/// A renewal that broke off left a key, which settling takes back as well.
#[test]
fn a_key_that_waits_and_that_an_entry_names_stays() -> Tested {
    let both = Enrolled::new()?;
    let old = both.enrolls()?;
    records(&both.near, &old)?;
    let cut = both.near.home.path().join("cut");
    fs::write(&cut, "")?;
    assert_ne!(asks(&both.near, &["renew", "--", "box"])?.1, Some(0));
    fs::remove_file(cut)?;
    let remotes = Path::new(text(&old["client_cert"])?)
        .parent()
        .ok_or("no folder")?;
    let note = fs::read_to_string(remotes.join("box.renewal"))?;
    let id = note.lines().nth(1).ok_or("no key waits")?;
    let id = id.trim_start_matches("sha256:");
    let mut waits = fs::read_dir(remotes)?.filter_map(|file| Some(file.ok()?.path()));
    let waits = waits.find(|file| {
        let name = file.file_stem().and_then(|name| name.to_str());
        let digest = name.and_then(|name| name.strip_prefix("box.client."));
        digest.is_some_and(|digest| id.starts_with(digest))
    });
    let waits = waits.ok_or("no file of the key that waits")?;
    let (cert, key) = (waits.with_extension("pem"), waits.with_extension("key"));

    both.loses("token-file")?;
    let new = both.enrolls()?;
    records(&both.near, &new)?;
    let entry = format!(
        "[[remote]]\nname = \"two\"\nendpoint = \"quic://127.0.0.1:1\"\n\
         client-cert = \"{}\"\nclient-key = \"{}\"\n",
        cert.display(),
        key.display()
    );
    let undo = also(&both.near, &entry)?;
    let held = Some(text(&old["client_cert"])?);
    let (refused, code) = both.settles(&new, held, "--recorded")?;
    assert_eq!(code, Some(1), "{refused}");
    assert!(cert.exists() && key.exists());
    undo()?;
    let (settled, code) = both.settles(&new, held, "--recorded")?;
    assert_eq!(code, Some(0), "{settled}");
    assert!(!cert.exists() && !key.exists());
    both.ends()
}

#[test]
fn a_new_key_is_the_same_until_it_is_settled() -> Tested {
    let both = Enrolled::new()?;
    let first = both.enrolls()?;
    records(&both.near, &first)?;
    let first_id = first["certificate"]["credential_id"].clone();
    let (made, code) = asks(&both.near, &["renew", "--", "box"])?;
    assert_eq!(code, Some(0), "{made}");
    assert_eq!(made["previous_credential_id"], first_id);
    assert_eq!(made["is_hardware_key"], false);
    let settles = ["settle", "--renewed", "--", "box"];
    let (refused, code) = asks(&both.near, &settles)?;
    assert_eq!(code, Some(1), "{refused}");
    assert!(Path::new(text(&first["client_cert"])?).exists());

    assert_eq!(asks(&both.near, &["renew", "--", "box"])?.0, made);
    records(&both.near, &made)?;
    let (settled, code) = asks(&both.near, &settles)?;
    assert_eq!(code, Some(0), "{settled}");
    assert_eq!(settled["previous_credential_id"], first_id);
    assert!(!Path::new(text(&first["client_cert"])?).exists());
    both.is_let_in_as(&made["certificate"]["credential_id"])?;
    assert_eq!(asks(&both.near, &settles)?.1, Some(0), "nothing waits");
    let (none, code) = asks(&both.near, &["renew", "--", "nosuch"])?;
    assert_ne!(code, Some(0), "{none}");
    both.ends()
}

#[test]
fn a_link_on_descriptor_3_makes_all_but_the_entry() -> Tested {
    let both = Enrolled::new()?;
    let at = both.add[6].as_str();
    let paired = both.far.phux(&["pair", "--enroll", "--json"])?.json();
    // No device is shown a link to an address of this computer alone, so this is
    // what it would be.
    let encoded = at.replace(':', "%3A");
    let mut link = format!("phux://connect?quic=quic%3A%2F%2F{encoded}");
    for (key, field) in [
        ("token", "token"),
        ("fp", "cert_fingerprint"),
        ("ca", "ca_fingerprint"),
        ("enroll", "enrollment_ticket"),
    ] {
        write!(link, "&{key}={}", text(&paired[field])?)?;
    }
    let (made, code) = given(&both.near, &link, &["enroll-link", "--", "box"])?;
    assert_eq!(code, Some(0), "{made}");
    assert_eq!(made["certificate"]["status"], "enrolled");
    assert!(both.entry().is_err(), "it wrote an entry");
    records(&both.near, &made)?;
    assert!(Path::new(text(&made["token_file"])?).exists());
    assert!(Path::new(text(&made["client_key"])?).exists());

    // Nobody knows a way to take the key back there.
    let fresh = text(&made["client_cert"])?;
    let drops = ["settle", "--fresh", fresh, "--dropped", "--", "box"];
    assert_eq!(asks(&both.near, &drops)?.1, Some(1), "its entry names it");
    fs::remove_file(both.near.home.path().join(".config/phux/config.toml"))?;
    let (dropped, code) = asks(&both.near, &drops)?;
    assert_eq!(code, Some(0), "{dropped}");
    assert!(text(&dropped["warnings"][0])?.contains("still valid"));
    assert!(!Path::new(fresh).exists());

    // It was used, and one that is no link is not even tried.
    assert_eq!(
        given(&both.near, &link, &["enroll-link", "other"])?.1,
        Some(1)
    );
    assert_eq!(
        given(&both.near, "no link", &["enroll-link", "other"])?.1,
        Some(2)
    );
    let said = format!("{made}");
    let secret = link
        .split("token=")
        .nth(1)
        .and_then(|rest| rest.split('&').next());
    assert!(secret.is_none_or(|secret| !said.contains(secret)));
    both.ends()
}

/// One that nobody can dial connects by itself.
#[test]
fn a_ticket_lets_one_computer_join_once() -> Tested {
    let (here, there) = (Computer::new()?, Computer::new()?);
    let config = here.home.path().join(".config/phux/config.toml");
    paired::write_paired_policy(&config);
    here.does(&["workload", "authority", "--init"])?;
    let quic = doors().ok_or("no free ports")?.0.to_string();
    let mut server = here.starts(&["--session", "ours", "--quic", &quic])?;
    let before = fs::read_to_string(&config)?;
    let config_there = there.home.path().join(".config/phux/config.toml");
    let before_there = fs::read_to_string(&config_there)?;
    let ticket = ["ticket", "--hub", &quic, "--expires-in", "60", "--", "box"];
    let mut made = None;
    until("its port", || {
        made = asks(&here, &ticket).ok().filter(|made| made.1 == Some(0));
        made.as_ref().map(drop)
    });
    let (pass, _) = made.ok_or("no ticket")?;
    assert_eq!(pass["link"], "full", "{pass}");
    assert_eq!(fs::read_to_string(&config)?, before);
    let code = text(&pass["join_code"])?;
    let mut answer = (Value::Null, None);
    until("the door", || {
        answer = given(&there, code, &["join"]).ok()?;
        (answer.1 == Some(0)).then_some(())
    });
    let (joined, _) = answer;
    assert_eq!(joined["name"], "box", "{joined}");
    assert_eq!(joined["hub"].as_str(), Some(quic.as_str()));
    for file in ["client_cert", "client_key"] {
        let rights = fs::metadata(text(&joined[file])?)?.permissions().mode();
        assert_eq!(rights & 0o777, 0o600, "{file}");
    }
    assert_eq!(fs::read_to_string(&config_there)?, before_there);
    assert_eq!(given(&there, code, &["join"])?.1, Some(1), "it was used");
    assert_eq!(given(&there, "no code", &["join"])?.1, Some(2));

    let gone = ["revoke-satellite", "--", "box"];
    assert_eq!(asks(&here, &gone)?.0, json!({"revoked": 1}));
    assert_eq!(asks(&here, &gone)?.0, json!({"revoked": 0}));
    here.stops()?;
    server.wait()?;
    Ok(())
}
