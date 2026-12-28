//! What is open ends with the record that let it in, whichever it is.

use std::error::Error;

use phux_client::blocks::State;
use phux_protocol::v2::client::Hello;

use crate::browsers::dials;
use crate::phone::{Paired, Phone};
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// Take `id` back as a person does, who is told what happens.
fn takes_back(paired: &Paired, id: &str) -> Tested {
    let said = paired.here.phux(&["pair", "revoke", id])?;
    assert_eq!(said.code, Some(0), "{said:?}");
    assert!(said.out.contains("ends its live connections"), "{said:?}");
    Ok(())
}

#[test]
fn a_link_that_is_open_ends() -> Tested {
    let mut paired = Paired::new()?;
    let link = ["share", "link", "work", "--host", "box.test:7443", "--json"];
    let made = paired.here.phux(&link)?.json();
    let secret = made["link"]
        .as_str()
        .and_then(|it| it.split_once("#token="));
    let (_, secret) = secret.ok_or("no secret")?;
    let has = format!("phux.v1, phux.bearer.{secret}");
    let web = paired.web.to_string();
    let mut viewer = dials(&web, &has)?;
    viewer.greet(Hello::new("a browser"));
    assert_eq!(viewer.host_view().sessions.len(), 1);

    takes_back(&paired, made["credential_id"].as_str().ok_or("no id")?)?;
    until("the end of the view", || viewer.is_over().then_some(()));
    assert!(dials(&web, &has).is_err());
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// A device has a token and a certificate. Either is enough to end it.
#[test]
fn a_device_that_is_there_goes_with_either_of_its_records() -> Tested {
    for by_token in [true, false] {
        let mut paired = Paired::new()?;
        let doors = [
            format!("quic://{}", paired.quic),
            format!("wss://{}", paired.web),
        ];
        let mut phones = Vec::new();
        for door in &doors {
            let mut phone = Phone::new(paired.target(door)?)?;
            phone.is("it", |state| matches!(state, State::Here(_)));
            phones.push(phone);
        }
        let listed = paired.here.phux(&["pair", "ls", "--json"])?.json();
        let token = listed["credentials"][0]["id"].as_str().ok_or("no token")?;
        let id = if by_token { token } else { &paired.device };
        takes_back(&paired, id)?;
        for (phone, door) in phones.iter_mut().zip(&doors) {
            let gone = format!("the end over {door}, by its token: {by_token}");
            phone.is(&gone, |state| matches!(state, State::Refused(_)));
        }
        paired.here.stops()?;
        paired.server.wait()?;
    }
    Ok(())
}
