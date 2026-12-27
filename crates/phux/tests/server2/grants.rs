//! What a device may do is what its grant says, and that can be changed.

use std::error::Error;

use serde_json::Value;

use crate::cli::Said;
use crate::devices::dials;
use crate::line::Computer;
use crate::paired;
use crate::phone::Paired;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// Make another session, and give the key of `work`.
fn two_sessions(here: &Computer) -> Tested<String> {
    here.does(&["new", "--json", "-s", "other", "--", "cat"])?;
    let listed = here.phux(&["ls", "--json"])?.json();
    let mut all = listed["sessions"].as_array().ok_or("no list")?.iter();
    let work = all.find(|one| one["name"] == "work").ok_or("no work")?;
    Ok(work["key"].as_str().ok_or("no key")?.to_owned())
}

/// Dial the server from its own home, as the device does.
pub fn joins(paired: &Paired) -> Tested {
    let config = paired.here.home.path().join(".config/phux/config.toml");
    let endpoint = format!("quic://{}", paired.quic);
    Ok(dials(&config, "near", &endpoint, &paired.trust)?)
}

/// What is hidden from it is not there, and anything else is refused in words.
fn may_not(here: &Computer, args: &[&str], is_hidden: bool) -> Tested {
    let said = here.phux(args)?;
    let code = if is_hidden {
        "no_such_target"
    } else {
        "permission_denied"
    };
    assert_eq!(said.refusal().0, code, "{args:?}: {said:?}");
    Ok(())
}

fn ends(mut paired: Paired) -> Tested {
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

fn names(listed: &Said) -> Vec<Value> {
    let listed = listed.json();
    let all = listed["sessions"].as_array().into_iter().flatten();
    let all = all.map(|one| one["name"].clone());
    all.filter(|name| name != "intake").collect()
}

/// What nobody may read is not read by another way either.
#[test]
fn who_sees_the_list_reads_only_what_was_shared() -> Tested {
    for shares in [false, true] {
        let grant: fn(&Computer) -> Tested<String> = if shares {
            |here| {
                Ok(format!(
                    "inventory@host observe@session:{}",
                    two_sessions(here)?
                ))
            }
        } else {
            |here| two_sessions(here).map(|_| "inventory@host".to_owned())
        };
        let paired = Paired::at(Computer::socket, grant)?;
        joins(&paired)?;
        let here = &paired.here;
        let listed = here.phux(&["ls", "--json", "--remote", "near"])?;
        assert_eq!(names(&listed), ["work", "other"], "{listed:?}");

        let work = here.phux(&["snapshot", "--json", "near/work"])?;
        assert_eq!(work.code == Some(0), shares, "{work:?}");
        may_not(here, &["snapshot", "--json", "near/other"], true)?;
        let more = ["snapshot", "--json", "--scrollback", "near/other"];
        may_not(here, &more, true)?;
        for (at, is_hidden) in [("near/@1", !shares), ("near/@2", true)] {
            may_not(here, &["send-keys", "--json", at, "x"], is_hidden)?;
            may_not(here, &["kill", "--json", "--yes", at], is_hidden)?;
        }
        let file = here.home.path().join("file");
        let to = file.to_str().ok_or("no text")?;
        let from = here.home.path().join(".config/phux/config.toml");
        let from = from.to_str().ok_or("no text")?;
        let gets = ["download", "--json", "--remote", "near", from, to];
        let said = here.phux(&gets)?;
        assert_ne!(said.code, Some(0), "{said:?}");
        assert!(said.out.contains("\"outcome\":\"refused\""), "{said:?}");
        assert!(!file.exists());
        ends(paired)?;
    }
    Ok(())
}

#[test]
fn a_new_key_takes_the_place_of_the_old_one() -> Tested {
    let reads = "inventory,observe@host";
    let paired = Paired::at(
        Computer::socket,
        |_| Ok("inventory,observe@host".to_owned()),
    )?;
    joins(&paired)?;
    let here = &paired.here;
    let home = here.home.path();
    let next = paired::enroll(home, "next", &[reads], |args, stdin| {
        let replaces = ["--replace", &paired.device];
        let more = if args.contains(&"add-key") {
            &replaces[..]
        } else {
            &[]
        };
        paired::output_with_stdin(here.command(&[args, more].concat()), stdin)
    });
    let said = here.phux(&["ls", "--json", "--remote", "near"])?;
    assert_ne!(said.code, Some(0), "{said:?}");
    // The token and the pin are the server's and stay.
    let kept = paired
        .trust
        .lines()
        .filter(|line| !line.starts_with("client-"));
    let trust = kept.collect::<Vec<_>>().join("\n") + "\n" + &next.remote_lines();
    let endpoint = format!("quic://{}", paired.quic);
    dials(
        &home.join(".config/phux/config.toml"),
        "next",
        &endpoint,
        &trust,
    )?;
    here.does(&["snapshot", "next/work"])?;
    may_not(here, &["send-keys", "--json", "next/@1", "x"], false)?;
    here.does(&["workload", "revoke", &next.credential_id])?;
    let said = here.phux(&["snapshot", "next/work"])?;
    assert_ne!(said.code, Some(0), "{said:?}");
    ends(paired)
}

/// Phones that were paired long ago lack rights that came later.
#[test]
fn a_phone_gets_the_rights_that_it_lacks_and_no_other_does() -> Tested {
    let paired = Paired::at(Computer::socket, |_| {
        Ok("inventory,observe,create,bind,input,signal@global".to_owned())
    })?;
    joins(&paired)?;
    let here = &paired.here;
    let bot = paired::enroll(here.home.path(), "bot", &["observe@host"], |args, stdin| {
        paired::output_with_stdin(here.command(args), stdin)
    });
    let known = || -> Tested<Vec<Value>> {
        let listed = here.phux(&["workload", "list", "--json"])?.json();
        Ok(listed["credentials"].as_array().ok_or("no list")?.clone())
    };
    let of_bot = |all: &[Value]| {
        let mut all = all.iter();
        all.find(|one| one["credential_id"] == *bot.credential_id)
            .cloned()
    };
    let before = of_bot(&known()?);
    let rename = ["rename", "--json", "--remote", "near", "work", "renamed"];
    may_not(here, &rename, false)?;
    let repaired = here.phux(&["workload", "repair-paired", &paired.device, "--json"])?;
    assert_eq!(repaired.json()["updated"], true, "{repaired:?}");
    here.does(&rename)?;
    here.does(&["kill", "--yes", "--remote", "near", "renamed"])?;
    for other in [&bot.credential_id, "sha256:bad"] {
        let said = here.phux(&["workload", "repair-paired", other, "--json"])?;
        assert_ne!(said.code, Some(0), "{said:?}");
    }
    assert!(before.is_some());
    assert_eq!(of_bot(&known()?), before);
    ends(paired)
}
