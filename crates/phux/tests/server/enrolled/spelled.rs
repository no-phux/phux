//! The folder of the keys has several names. The key that was just made is the
//! one that the entry names, whichever of them is used.

use super::*;
use crate::guests::Host;

/// Other names of the same folder: with a slash at its end, and through a link.
fn names(near: &Computer) -> Tested<[PathBuf; 2]> {
    let home = near.home.path();
    std::os::unix::fs::symlink(home.join("state"), home.join("way"))?;
    Ok([home.join("state/"), home.join("way")])
}

fn is_quiet(said: &Said) {
    assert_eq!(said.code, Some(0), "{said:?}");
    for word in ["warn", "broke off", "taken back"] {
        assert!(!said.err.contains(word), "{said:?}");
    }
}

#[test]
fn a_key_over_ssh_stays_under_any_name() -> Tested {
    let both = Enrolled::new()?;
    let [slash, link] = names(&both.near)?;
    let args: Vec<_> = both.add.iter().map(String::as_str).collect();
    for (round, state) in [&slash, &link, &slash].into_iter().enumerate() {
        if round > 0 {
            both.loses("token-file")?;
        }
        let added = both.phux_with(&[("XDG_STATE_HOME", state)], &args)?;
        is_quiet(&added);
        let enrollment = added.json()["enrollment"].take();
        assert_eq!(enrollment["status"], "enrolled", "{enrollment}");
        assert_eq!(enrollment["warnings"].as_array().map_or(0, Vec::len), 0);
        both.is_let_in_as(&enrollment["credential_id"])?;
    }
    both.ends()
}

#[test]
fn a_key_from_a_link_stays_under_any_name() -> Tested {
    let host = Host::new()?;
    let near = Computer::new()?;
    for state in names(&near)? {
        let pair = host.asks_for_a_link(&["pair", "--json", "--enroll"]);
        let link = host.link(&pair)?;
        let add = ["host", "add", "box", "--code", &link];
        let added = near.command(&add).env("XDG_STATE_HOME", &state).output()?;
        let said = String::from_utf8(added.stderr)?;
        assert!(added.status.success(), "{said}");
        assert!(!said.contains("warn"), "{said}");
        near.does(&["whoami", "--remote", "box", "--json"])?;
    }
    Ok(())
}
