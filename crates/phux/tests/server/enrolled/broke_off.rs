//! `phux host add` that is killed: the key that nothing uses is named, and the
//! next one takes it back. The command line in Blood notes what it began; the
//! one in Rust does not.

use std::os::unix::process::ExitStatusExt as _;
use std::process::Stdio;

use super::*;

fn is_here() -> bool {
    std::env::var_os("PHUX_TEST_CLI").is_some()
}

impl Enrolled {
    /// Add it, and be killed when that is done there.
    fn is_killed_at(&self, step: &str) -> Tested {
        let home = self.near.home.path();
        let _ = fs::remove_file(home.join("cli"));
        fs::write(home.join(format!("kills.{step}")), "")?;
        let args: Vec<_> = self.add.iter().map(String::as_str).collect();
        let mut add = self.near.command(&args);
        add.env("PHUX_SSH", home.join("ssh"));
        let mut add = add.stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        fs::write(home.join("cli"), add.id().to_string())?;
        assert_eq!(add.wait()?.signal(), Some(9));
        Ok(())
    }

    fn does(&self, args: &[&str]) -> Tested {
        let said = self.phux(args)?;
        assert_eq!(said.code, Some(0), "{args:?}: {said:?}");
        Ok(())
    }

    /// The files that are kept of its keys here.
    fn files(&self) -> Tested<Vec<String>> {
        let dir = self.near.home.path().join("state/phux-dev/remotes");
        let names = fs::read_dir(dir)?.map(|file| Ok(file?.file_name().into_string().ok()));
        let names = names.collect::<Tested<Vec<_>>>()?.into_iter().flatten();
        let mut names: Vec<_> = names
            .filter(|name| {
                !name.starts_with('.') && Path::new(name).extension() != Some("token".as_ref())
            })
            .collect();
        names.sort();
        Ok(names)
    }

    fn files_of(id: &Value) -> Tested<Vec<String>> {
        let id = id.as_str().and_then(|id| id.strip_prefix("sha256:"));
        let stem = format!("box.client.{}", &id.ok_or("no id")?[..16]);
        Ok(vec![format!("{stem}.key"), format!("{stem}.pem")])
    }

    fn doctor_names(&self, id: &Value) -> Tested {
        let said = self.phux(&["doctor", "--json"])?.out;
        for told in [
            id.as_str().ok_or("no id")?,
            "phux host add me@127.0.0.1 --name box",
        ] {
            assert!(said.contains(told), "{told}: {said}");
        }
        Ok(())
    }
}

#[test]
fn a_key_that_no_entry_got_is_taken_back() -> Tested {
    if !is_here() {
        return Ok(());
    }
    let both = Enrolled::new()?;
    let mut last = None;
    for status in ["enrolled", "kept"] {
        let before = both.known("active")?;
        if last.is_some() {
            both.loses("token-file")?;
        }
        both.is_killed_at("add-key")?;
        // The edge goes on to its end.
        let mut left = None;
        until("the key", || {
            left = both
                .known("active")
                .ok()?
                .into_iter()
                .find(|id| !before.contains(id));
            let files = both.files().ok()?;
            let all = Enrolled::files_of(left.as_ref()?).ok()?;
            all.iter().all(|file| files.contains(file)).then_some(())
        });
        let left = left.ok_or("no key")?;
        assert_eq!(both.entry().is_ok(), last.is_some());
        both.doctor_names(&left)?;

        let added = both.adds()?;
        assert_eq!(added["status"], status, "{added}");
        let now = added["credential_id"].clone();
        assert_ne!(now, left);
        assert!(last.is_none_or(|last| last == now));
        both.is_let_in_as(&now)?;
        assert_eq!(both.files()?, Enrolled::files_of(&now)?);
        let doctor = both.phux(&["doctor", "--json"])?.out;
        assert!(!doctor.contains("to add it broke off"), "{doctor}");
        last = Some(now);
    }
    both.ends()
}

#[test]
fn the_key_before_goes_when_the_next_one_looks() -> Tested {
    if !is_here() {
        return Ok(());
    }
    let both = Enrolled::new()?;
    for next in [&["host", "add"][..], &["host", "rename", "box", "crate"]] {
        let first = both.adds()?["credential_id"].clone();
        both.loses("token-file")?;
        both.is_killed_at("revoke")?;
        assert_eq!(both.known("active")?.len(), 2);
        both.doctor_names(&first)?;
        if next[1] == "add" {
            assert_eq!(both.adds()?["status"], "kept");
        } else {
            both.does(next)?;
        }
        let now = both.known("active")?;
        assert_eq!(now.len(), 1);
        assert_ne!(now[0], first);
        assert_eq!(both.files()?, Enrolled::files_of(&now[0])?);
    }
    both.ends()
}

/// A key that another entry names stays as long as that one. What is still let
/// in when the name goes is said.
#[test]
fn a_key_that_another_entry_names_goes_after_it() -> Tested {
    if !is_here() {
        return Ok(());
    }
    let both = Enrolled::new()?;
    let first = both.adds()?["credential_id"].clone();
    let mut other = both.entry()?;
    let named = other.as_table_mut().ok_or("no table")?;
    named.insert("name".to_owned(), "other".into());
    let other = format!("\n[[remote]]\n{}", toml::to_string(&other)?);
    let config = both.near.home.path().join(".config/phux/config.toml");
    fs::write(&config, fs::read_to_string(&config)? + &other)?;
    both.loses("token-file")?;
    let added = both.adds()?;
    assert!(
        added["warnings"].to_string().contains("another entry"),
        "{added}"
    );
    assert_eq!(both.known("active")?.len(), 2);
    let said = both.phux(&["doctor", "--json"])?.out;
    assert!(!said.contains("broke off"), "{said}");

    both.does(&["host", "rm", "other"])?;
    let said = both.phux(&["doctor", "--json"])?.out;
    assert!(said.contains(first.as_str().ok_or("no id")?), "{said}");
    both.adds()?;
    let now = both.known("active")?;
    assert!(now.len() == 1 && now[0] != first, "{now:?}");

    both.loses("token-file")?;
    both.is_killed_at("revoke")?;
    let mut rename = both.near.command(&["host", "rename", "box", "crate"]);
    let said = rename.env("PHUX_SSH", "/bin/false").output()?;
    assert!(said.status.success(), "{said:?}");
    let said = String::from_utf8(said.stderr)?;
    assert!(said.contains(now[0].as_str().ok_or("no id")?), "{said}");
    both.ends()
}

/// A connection that drops is no reason to forget it, and neither is a new name.
#[test]
fn a_key_that_could_not_be_taken_back_goes_later() -> Tested {
    if !is_here() {
        return Ok(());
    }
    let both = Enrolled::new()?;
    let refuses = both.near.home.path().join("refuses");
    let mut owed = vec![both.adds()?["credential_id"].clone()];
    fs::write(&refuses, "")?;
    // What a second one leaves is added to what the first one left.
    for _ in 0..2 {
        both.loses("token-file")?;
        let added = both.adds()?;
        assert_eq!(added["status"], "enrolled", "{added}");
        assert_eq!(added["previous_revoked"], false, "{added}");
        for id in &owed {
            both.doctor_names(id)?;
        }
        owed.push(added["credential_id"].clone());
    }
    let now = owed.pop().ok_or("no key")?;
    assert_eq!(both.known("active")?.len(), 3);

    // One that is gone is asked once, and both stay in mind.
    let calls = both.near.home.path().join("calls");
    fs::write(&calls, "")?;
    assert_eq!(both.adds()?["status"], "kept");
    let asked = fs::read_to_string(&calls)?;
    assert_eq!(asked.matches("workload revoke").count(), 1, "{asked}");
    for id in &owed {
        both.doctor_names(id)?;
    }

    both.does(&["host", "rename", "box", "crate"])?;
    let said = both.phux(&["doctor", "--json"])?.out;
    assert!(said.contains("--name crate"), "{said}");
    both.does(&["host", "rename", "crate", "box"])?;
    for id in &owed {
        both.doctor_names(id)?;
    }
    fs::remove_file(refuses)?;
    assert_eq!(both.adds()?["status"], "kept");
    both.is_let_in_as(&now)?;
    assert_eq!(both.files()?, Enrolled::files_of(&now)?);
    let said = both.phux(&["doctor", "--json"])?.out;
    assert!(!said.contains("broke off"), "{said}");
    both.ends()
}

/// Nobody knows which key a file holds that can't be read, so none is taken
/// back meanwhile. One that is gone holds none.
#[test]
fn no_key_goes_while_a_certificate_can_not_be_read() -> Tested {
    if !is_here() {
        return Ok(());
    }
    let both = Enrolled::new()?;
    let home = both.near.home.path();
    let first = both.adds()?["credential_id"].clone();
    // Another entry uses the first key, by a copy of its certificate.
    let mut other = both.entry()?;
    let named = other.as_table_mut().ok_or("no table")?;
    let cert = named["client-cert"].as_str().ok_or("no certificate")?;
    let copy = home.join("copy.pem");
    fs::copy(cert, &copy)?;
    named.insert("name".to_owned(), "other".into());
    named.insert("client-cert".to_owned(), copy.display().to_string().into());
    let other = format!("\n[[remote]]\n{}", toml::to_string(&other)?);
    let config = home.join(".config/phux/config.toml");
    fs::write(&config, fs::read_to_string(&config)? + &other)?;

    both.loses("token-file")?;
    assert_eq!(both.adds()?["status"], "enrolled");
    let kept = fs::read(&copy)?;
    for text in [&b"cut off"[..], &kept] {
        fs::write(&copy, text)?;
        both.adds()?;
        assert!(both.known("active")?.contains(&first));
        if text != kept {
            let said = both.phux(&["doctor", "--json"])?.out;
            assert!(said.contains("copy.pem"), "{said}");
        }
    }
    fs::remove_file(copy)?;
    both.adds()?;
    assert!(!both.known("active")?.contains(&first));
    both.ends()
}
