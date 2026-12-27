//! What a device may not do, and that it hears why.

use phux_client::blocks::{News, State};

use super::asked::{an_agent_asks, answers};
use super::{Paired, Phone, Tested};
use crate::line::Computer;

/// It is not the person whom the agent asks.
#[test]
fn a_guest_types_in_its_session_alone_and_does_not_answer() -> Tested {
    let mut paired = Paired::at(Computer::socket, |here| {
        here.does(&["new", "--json", "-s", "other"])?;
        let all = here.phux(&["ls", "--json"])?.json();
        let mut all = all["sessions"].as_array().ok_or("no list")?.iter();
        let work = all.find(|one| one["name"] == "work").ok_or("no work")?;
        let key = work["key"].as_str().ok_or("no key")?;
        Ok(format!("inventory,observe,input@session:{key}"))
    })?;
    an_agent_asks(&paired.here)?;
    let mut phone = Phone::new(paired.target(&format!("wss://{}", paired.web))?)?;
    let session = phone.shows();
    let seen = phone.computer.records(|records| {
        let all = records.host()?.sessions().into_iter();
        Some(
            all.map(|line| line.session.name.clone())
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(seen, Some(vec!["work".to_owned()]));

    let (key, asked) = phone.is_asked(session);
    let block = phone.opens_block(key)?;
    let answer = answers(&phone, block, &asked)?;
    let why = phone.hears("a refusal", |news| match news {
        News::Became { operation, how } if *operation == answer => Some(format!("{how:?}")),
        _ => None,
    });
    assert!(why.starts_with("NotTaken(\"only "), "{why}");
    let keys = phone.types(block, "a line");
    phone.are_done(keys);
    paired.here.has("go a line\n");
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// It hears why, and does not go on trying.
#[test]
fn a_phone_that_is_removed_is_told_so() -> Tested {
    let mut paired = Paired::new()?;
    let target = paired.target(&format!("quic://{}", paired.quic))?;
    let mut phone = Phone::new(target)?;
    phone.is("it", |state| matches!(state, State::Here(_)));
    paired.here.does(&["workload", "revoke", &paired.device])?;
    let refused = phone.is("a refusal", |state| matches!(state, State::Refused(_)));
    let State::Refused(why) = refused else {
        return Err("not refused".into());
    };
    assert!(why.contains("pair"), "{why}");
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
