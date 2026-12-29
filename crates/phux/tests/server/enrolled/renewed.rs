//! `phux host renew`: a new key in the place of the old one, also when that
//! breaks off.

use super::*;

impl Enrolled {
    /// What notes here that a renewal is not finished.
    fn waiting(&self) -> Tested<Vec<PathBuf>> {
        let dir = self.path("client-cert")?;
        let files = fs::read_dir(dir.parent().ok_or("no folder")?)?;
        let files = files
            .map(|file| Ok(file?.path()))
            .collect::<Tested<Vec<_>>>()?;
        let is_note = |file: &PathBuf| file.extension().is_some_and(|is| is == "renewal");
        Ok(files.into_iter().filter(is_note).collect())
    }

    /// Renew it once more: one key is let in, and may do no more than before.
    fn finishes(&self, before: &Value) -> Tested<Value> {
        let renewed = self.phux(&["host", "renew", "box", "--json"])?.json();
        let enrollment = &renewed["enrollment"];
        assert_eq!(enrollment["previous_credential_id"], *before);
        let now = enrollment["credential_id"].clone();
        self.is_let_in_as(&now)?;
        assert_eq!(self.record(&now)?["scopes"], serde_json::json!([LESS]));
        assert_eq!(self.waiting()?, [] as [PathBuf; 0]);
        Ok(now)
    }
}

/// The only right of [`narrow`].
const LESS: &str = "inventory,observe@host";

/// Two computers of which one may do less than everything on the other.
fn narrow() -> Tested<(Enrolled, Value)> {
    let both = Enrolled::new()?;
    let first = both.adds()?["credential_id"].clone();
    let id = first.as_str().ok_or("no id")?;
    let all = both.record(&first)?["scopes"].clone();
    both.far.does(&["workload", "grant", id, LESS])?;
    for scope in all.as_array().ok_or("no scopes")? {
        let scope = scope.as_str().ok_or("no text")?;
        both.far.does(&["workload", "ungrant", id, scope])?;
    }
    assert_eq!(both.record(&first)?["scopes"], serde_json::json!([LESS]));
    Ok((both, first))
}

/// Whoever has less than everything gets no more by asking for a new key, and
/// is still one entry there.
#[test]
fn a_new_key_may_do_what_the_old_one_might() -> Tested {
    let (both, first) = narrow()?;
    let (was, before) = (both.record(&first)?, both.entry()?);
    let mut last = first;
    for _ in 0..2 {
        let old = both.path("client-cert")?;
        let renewed = both.phux(&["host", "renew", "box", "--json"])?.json();
        let enrollment = &renewed["enrollment"];
        assert_eq!(enrollment["status"], "enrolled", "{enrollment}");
        assert_eq!(enrollment["previous_credential_id"], last);
        assert_eq!(enrollment["previous_revoked"], true);
        assert!(!old.exists());
        last = enrollment["credential_id"].clone();
        both.is_let_in_as(&last)?;
        let now = both.record(&last)?;
        for key in ["scopes", "principal", "subject", "status"] {
            assert_eq!(now[key], was[key], "{key}");
        }
        assert_eq!(both.known("revoked")?, [] as [Value; 0]);
    }
    let after = both.entry()?;
    for key in ["endpoint", "token-file", "cert-fingerprint", "ssh"] {
        assert_eq!(before.get(key), after.get(key), "{key}");
    }
    let missing = both.phux(&["host", "renew", "nosuch", "--json"])?;
    assert_ne!(missing.code, Some(0));
    both.ends()
}

/// What goes wrong on the way leaves everything as it was, and an answer that
/// is lost is asked for once more.
#[test]
fn a_renewal_that_fails_changes_nothing() -> Tested {
    let (both, first) = narrow()?;
    let (home, before) = (both.near.home.path(), both.entry()?);
    fs::write(home.join("spoils"), "")?;
    let failed = both.phux(&["host", "renew", "box", "--json"])?;
    assert_ne!(failed.code, Some(0), "{failed:?}");
    fs::remove_file(home.join("spoils"))?;
    assert_eq!(both.entry()?, before);
    both.is_let_in_as(&first)?;
    assert_eq!(both.waiting()?, [] as [PathBuf; 0]);
    fs::write(home.join("lost"), "")?;
    let renewed = both.phux(&["host", "renew", "box", "--json"])?.json();
    assert!(!home.join("lost").exists());
    both.is_let_in_as(&renewed["enrollment"]["credential_id"])?;
    both.ends()
}

/// Whatever happened when the last step broke off, the next renewal finishes it
/// with the key that was signed, and with no more rights.
#[test]
fn a_renewal_that_broke_off_is_finished_by_the_next() -> Tested {
    let (both, mut last) = narrow()?;
    let home = both.near.home.path();
    for (wrong, is_placed) in [("cut", false), ("stopped", false), ("deaf", true)] {
        let before = both.entry()?;
        fs::write(home.join(wrong), "")?;
        let failed = both.phux(&["host", "renew", "box", "--json"])?;
        assert_ne!(failed.code, Some(0), "{wrong}: {failed:?}");
        fs::remove_file(home.join(wrong))?;
        assert_eq!(both.entry()?, before, "{wrong}");
        assert_eq!(both.waiting()?.len(), 1, "{wrong}");
        assert_eq!(both.known("active")? == [last.clone()], !is_placed);
        // Whoever is refused meanwhile is told how it goes on.
        let said = both.phux(&["ls", "--remote", "box"])?;
        assert_eq!(said.code == Some(0), !is_placed, "{wrong}: {said:?}");
        let is_told = said.err.contains("phux host renew box");
        assert!(is_told || !is_placed, "{said:?}");

        let asked = fs::read_to_string(home.join("asked"))?;
        last = both.finishes(&last)?;
        assert_eq!(fs::read_to_string(home.join("asked"))?, asked, "{wrong}");
    }
    both.ends()
}

/// Under another name it is finished as well.
#[test]
fn a_renewal_that_broke_off_goes_along_with_the_name() -> Tested {
    let (both, first) = narrow()?;
    let home = both.near.home.path();
    let was = both.path("client-cert")?;
    let dir = was.parent().ok_or("no folder")?;
    fs::write(home.join("deaf"), "")?;
    both.phux(&["host", "renew", "box", "--json"])?;
    fs::remove_file(home.join("deaf"))?;
    let named = both.phux(&["host", "rename", "box", "crate"])?;
    assert_eq!(named.code, Some(0), "{named:?}");
    assert!(!dir.join("box.renewal").exists() && dir.join("crate.renewal").exists());
    // Of the old name only the pair is left that the entry has.
    let files = fs::read_dir(dir)?.filter_map(Result::ok);
    let of_box = files.filter(|file| {
        file.file_name()
            .to_string_lossy()
            .starts_with("box.client.")
    });
    assert_eq!(of_box.count(), 2);

    let renewed = both.phux(&["host", "renew", "crate", "--json"])?.json();
    let enrollment = &renewed["enrollment"];
    assert_eq!(enrollment["previous_credential_id"], first, "{renewed}");
    let id = &enrollment["credential_id"];
    let said = both.phux(&["whoami", "--remote", "crate", "--json"])?;
    assert_eq!(said.json()["credential_id"], *id);
    assert_eq!(both.known("active")?, std::slice::from_ref(id));
    assert_eq!(both.record(id)?["scopes"], serde_json::json!([LESS]));
    assert!(!dir.join("crate.renewal").exists());
    both.ends()
}

/// Where `Box` and `box` are one file, as on most Macs, a rename doesn't wait for
/// itself and loses nothing. Second names for the files stand for that here.
#[test]
fn a_name_that_is_the_same_file_is_taken_as_well() -> Tested {
    let (both, first) = narrow()?;
    let home = both.near.home.path();
    let was = both.path("client-cert")?;
    let dir = was.parent().ok_or("no folder")?;
    fs::write(home.join("deaf"), "")?;
    both.phux(&["host", "renew", "box", "--json"])?;
    fs::remove_file(home.join("deaf"))?;
    let names = fs::read_dir(dir)?.map(|file| Ok(file?.file_name().into_string().ok()));
    for name in names.collect::<Tested<Vec<_>>>()?.into_iter().flatten() {
        if let Some(rest) = name.strip_prefix("box.") {
            // A Mac's disk has them under both names already.
            let other = dir.join(format!("Box.{rest}"));
            if !other.exists() {
                fs::hard_link(dir.join(&name), other)?;
            }
        }
    }
    let mut rename = both.near.command(&["host", "rename", "box", "Box"]);
    let mut rename = rename.spawn()?;
    until("the new name", || rename.try_wait().ok()?);
    assert!(rename.wait()?.success());

    let renewed = both.phux(&["host", "renew", "Box", "--json"])?.json();
    let enrollment = &renewed["enrollment"];
    assert_eq!(enrollment["previous_credential_id"], first, "{renewed}");
    let id = &enrollment["credential_id"];
    assert_eq!(both.known("active")?, std::slice::from_ref(id));
    assert_eq!(both.record(id)?["scopes"], serde_json::json!([LESS]));
    both.ends()
}

/// Nothing of it stays here, and what stays there is named.
#[test]
fn a_renewal_that_broke_off_is_removed_with_its_host() -> Tested {
    let (both, first) = narrow()?;
    let home = both.near.home.path();
    let was = both.path("client-cert")?;
    let dir = was.parent().ok_or("no folder")?;
    fs::write(home.join("deaf"), "")?;
    both.phux(&["host", "renew", "box", "--json"])?;
    let new = both.known("active")?.pop().ok_or("no key")?;
    assert_ne!(new, first);
    let removed = both.phux(&["host", "rm", "box", "--json"])?.json();
    let left = &removed["unfinished_renewal"];
    assert_eq!(left["credential_id"], new, "{removed}");
    let revoke = left["revoke"].as_str().ok_or("no command")?;
    let id = new.as_str().ok_or("no id")?;
    assert!(
        revoke.ends_with(&format!("workload revoke {id}")),
        "{revoke}"
    );

    assert!(!dir.join("box.renewal").exists());
    let stem = format!("box.client.{}", &id["sha256:".len()..][..16]);
    for end in ["pem", "key"] {
        assert!(!dir.join(format!("{stem}.{end}")).exists(), "{end}");
    }
    both.ends()
}

/// Whoever renames or removes it while it is renewed waits for the end of that.
#[test]
fn a_host_is_renamed_and_removed_after_its_renewal() -> Tested {
    let (both, _) = narrow()?;
    let home = both.near.home.path();
    let mut name = "box";
    for change in [
        &["host", "rename", "box", "crate"][..],
        &["host", "rm", "crate"],
    ] {
        fs::write(home.join("held"), "")?;
        let mut renew = both.near.command(&["host", "renew", name, "--json"]);
        renew.env("PHUX_SSH", home.join("ssh"));
        let mut renew = renew.stdout(std::process::Stdio::null()).spawn()?;
        until("the last step", || {
            home.join("holds").exists().then_some(())
        });
        let mut change = both.near.command(change).spawn()?;
        fs::remove_file(home.join("held"))?;
        assert!(renew.wait()?.success() && change.wait()?.success());
        fs::remove_file(home.join("holds"))?;
        assert_eq!(both.known("active")?.len(), 1);
        assert_ne!(both.phux(&["host", "show", name])?.code, Some(0));
        if name == "box" {
            let said = both.phux(&["whoami", "--remote", "crate", "--json"])?;
            assert_eq!(
                [said.json()["credential_id"].take()],
                *both.known("active")?
            );
        }
        name = "crate";
    }
    both.ends()
}

/// A name from the config is no way to a file elsewhere.
#[test]
fn a_name_that_is_a_path_makes_no_file() -> Tested {
    let (both, _) = narrow()?;
    let dir = both.path("client-cert")?;
    let state = dir.parent().and_then(Path::parent).ok_or("no folder")?;
    let config = both.near.home.path().join(".config/phux/config.toml");
    let text = fs::read_to_string(&config)?;
    fs::write(&config, text.replace("name = \"box\"", "name = \"../x\""))?;
    let there = state.join("x.renewal");
    fs::write(&there, "")?;
    for verb in ["renew", "rm"] {
        both.phux(&["host", verb, "../x"])?;
        assert!(there.exists(), "{verb}");
    }
    both.ends()
}

/// Two at once are one after the other, and each leaves a key that works.
#[test]
fn two_renewals_at_once_do_not_harm_each_other() -> Tested {
    let (both, _) = narrow()?;
    let renew = || {
        let mut one = both.near.command(&["host", "renew", "box", "--json"]);
        one.env("PHUX_SSH", both.near.home.path().join("ssh"));
        one.stdout(std::process::Stdio::null()).spawn()
    };
    for mut one in [renew()?, renew()?] {
        assert!(one.wait()?.success());
    }
    let now = both.is()?;
    both.is_let_in_as(&now)?;
    assert_eq!(both.record(&now)?["scopes"], serde_json::json!([LESS]));
    assert_eq!(both.waiting()?, [] as [PathBuf; 0]);
    both.ends()
}

/// Whoever adds the computer anew instead leaves no key behind.
#[test]
fn adding_it_anew_ends_a_renewal_that_broke_off() -> Tested {
    let (both, first) = narrow()?;
    let home = both.near.home.path();
    fs::write(home.join("deaf"), "")?;
    let failed = both.phux(&["host", "renew", "box", "--json"])?;
    assert!(failed.err.contains("phux host renew box"), "{failed:?}");
    fs::remove_file(home.join("deaf"))?;
    let added = both.adds()?["credential_id"].clone();
    assert_ne!(added, first);
    both.is_let_in_as(&added)?;
    assert_eq!(both.waiting()?, [] as [PathBuf; 0]);
    both.ends()
}

/// One revocation ends it however often it was renewed, and there is nothing
/// left to renew.
#[test]
fn a_renewed_key_is_revoked_like_any_other() -> Tested {
    let (both, first) = narrow()?;
    let renewed = both.phux(&["host", "renew", "box", "--json"])?.json();
    let id = &renewed["enrollment"]["credential_id"];
    // Who noted the old id is told that there is another one.
    let old = first.as_str().ok_or("no id")?;
    for revoke in ["pair", "workload"] {
        let refused = both.far.phux(&[revoke, "revoke", old])?;
        assert_ne!(refused.code, Some(0), "{refused:?}");
        assert!(refused.err.contains("phux workload list"), "{refused:?}");
    }
    both.far
        .does(&["pair", "revoke", id.as_str().ok_or("no id")?])?;
    assert_eq!(both.known("active")?, [] as [Value; 0]);
    let add = "phux host add me@127.0.0.1 --name box";
    let refused = both.phux(&["ls", "--remote", "box"])?;
    assert!(refused.err.contains(add), "{refused:?}");
    let refused = both.phux(&["host", "renew", "box"])?;
    assert_ne!(refused.code, Some(0), "{refused:?}");
    assert!(refused.err.contains("was revoked"), "{refused:?}");
    assert!(refused.err.contains(add), "{refused:?}");
    both.ends()
}

/// The hub here may present the same certificate. It gets each new one as well,
/// and reaches the other computer without being started anew.
#[test]
fn the_hub_gets_the_new_key_too() -> Tested {
    let (both, _) = narrow()?;
    let config = both.near.home.path().join(".config/phux/config.toml");
    let entry = both.entry()?;
    let mut linked = String::from("\n[[satellites]]\nname = \"linked\"\n");
    for key in [
        "endpoint",
        "token-file",
        "cert-fingerprint",
        "client-cert",
        "client-key",
    ] {
        writeln!(linked, "{key} = {}", entry[key])?;
    }
    fs::write(&config, fs::read_to_string(&config)? + &linked)?;
    let mut hub = both.near.starts(&["--session", "here"])?;
    let is_reached = || {
        let listed = both.phux(&["ls", "--json"]).ok()?.json();
        let there = &listed["computers"][0];
        assert_eq!(there["name"], "linked", "{listed}");
        there["reachable"].as_bool()?.then_some(())
    };
    until("the link", is_reached);

    for is_added_anew in [false, true] {
        let old = both.path("client-cert")?;
        if is_added_anew {
            both.loses("token-file")?;
            both.adds()?;
        } else {
            both.phux(&["host", "renew", "box", "--json"])?;
        }
        assert!(!old.exists());
        let now: toml::Value = toml::from_str(&fs::read_to_string(&config)?)?;
        for key in ["client-cert", "client-key"] {
            assert_eq!(now["satellites"][0][key], both.entry()?[key], "{key}");
        }
        until("the link again", is_reached);
    }
    both.near.stops()?;
    hub.wait()?;
    both.ends()
}
