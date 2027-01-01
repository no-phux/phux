//! A field that is missing never gives more, and what somebody may do comes
//! through as it was.

use phux_protocol::ids::{ResourceKey, SessionKey};
use phux_protocol::scope::{EffectiveScopeSet, TerminalScopeSet};
use serde_json::{Value, json};

use super::super::words::{LONGEST, Named, ToEdge, ToServer, Who};
use super::Tested;
use crate::auth::{AuthenticatedCredential, ConnectionIdentity};
use crate::policy::testing::{parse_scopes, scoped_grant};
use crate::policy::{Authority, ConnectionGrant};
use crate::test_support::peer;
use phux_protocol::policy::TransportType;

fn phone() -> Value {
    json!({
        "id": "sha256:1", "kind": "human", "for": null, "label": null, "may": ["observe@global"],
        "looks": false, "until": null, "shows": null, "transport": "quic", "from": null
    })
}

#[test]
fn each_field_has_to_be_there_and_no_other() -> Tested {
    let who: Who = serde_json::from_value(phone())?;
    assert_eq!(serde_json::to_value(&who)?, phone());
    let phone = phone();
    for field in phone.as_object().ok_or("no object")?.keys() {
        let mut without = phone.clone();
        without.as_object_mut().ok_or("no object")?.remove(field);
        let read = serde_json::from_value::<Who>(without);
        assert!(read.is_err(), "without {field}: {read:?}");
        let mut other = phone.clone();
        other[field] = json!({ "what": 1 });
        let read = serde_json::from_value::<Who>(other);
        assert!(read.is_err(), "another {field}: {read:?}");
    }
    let mut more = phone.clone();
    more["owner"] = json!(true);
    assert!(serde_json::from_value::<Who>(more).is_err());
    for shows in [
        json!({ "only": "session:1" }),
        json!({ "made": 1 }),
        json!({ "only": "session:1", "made": null }),
        json!({ "only": "session:1", "made": 1, "more": 1 }),
    ] {
        let mut link = phone.clone();
        link["shows"] = shows;
        let read = serde_json::from_value::<Who>(link);
        assert!(read.is_err(), "{read:?}");
    }
    Ok(())
}

#[test]
fn what_the_server_says_has_no_other_field() {
    let read = |line: &str| serde_json::from_str::<ToEdge>(line);
    assert!(read(r#"{"ends":"restarting"}"#).is_ok());
    assert!(read(r#"{"listeners":null,"ask":1}"#).is_ok());
    for line in [
        "{}",
        "[]",
        r#"{"ends":"restarting","hold":true}"#,
        r#"{"listeners":null}"#,
        r#"{"hold":1}"#,
    ] {
        assert!(read(line).is_err(), "{line}");
    }
}

/// Who that is, let in over the network with these scopes.
fn who(grant: &ConnectionGrant) -> Option<Who> {
    let credential = AuthenticatedCredential {
        id: "sha256:1".to_owned(),
        principal: "workload".to_owned(),
        scopes: Vec::new(),
        issued_at: jiff::Timestamp::UNIX_EPOCH,
        expires_at: None,
        generation: 1,
        registry_instance: None,
        subject: None,
        managed: None,
    };
    let mut identity = ConnectionIdentity::from(peer(TransportType::Quic));
    identity.credential = Some(credential);
    Who::of(&identity, grant)
}

fn effective(grant: &ConnectionGrant) -> Option<&EffectiveScopeSet> {
    match &grant.authority {
        Authority::Scoped { effective, .. } => Some(effective),
        Authority::Owner => None,
    }
}

#[test]
fn what_they_may_do_is_the_same_on_the_other_side() -> Tested {
    let (session, block) = (
        SessionKey::new([7; 16]).ok_or("zero")?,
        ResourceKey::new([8; 16]).ok_or("zero")?,
    );
    let (session, block) = (format!("session:{session}"), format!("resource:{block}"));
    for scopes in [
        vec!["observe@global".to_owned()],
        vec![format!("observe,input@{session}")],
        // To be asked for each time.
        vec![
            format!("observe,?signal,?terminate@{block}"),
            "?signal@host".to_owned(),
        ],
        vec!["*@global".to_owned(), format!("observe@{session}")],
        vec![
            "observe,?input@page".to_owned(),
            "input@window:box".to_owned(),
        ],
        vec![
            "observe@host:box".to_owned(),
            "input@terminal:box/3".to_owned(),
        ],
        vec![
            "inventory@group:3".to_owned(),
            "signal@terminal:4".to_owned(),
        ],
        Vec::new(),
    ] {
        let scopes: Vec<&str> = scopes.iter().map(String::as_str).collect();
        let set = parse_scopes(&scopes);
        let grant = scoped_grant(&set, None)?;
        let may = who(&grant).ok_or("nobody")?.may;
        let words: Vec<&str> = may.iter().map(String::as_str).collect();
        let again: TerminalScopeSet = parse_scopes(&words);
        assert_eq!(again, set, "{scopes:?}");
        let again = scoped_grant(&again, None)?;
        assert_eq!(effective(&again), effective(&grant), "{scopes:?}");
    }
    Ok(())
}

#[test]
fn nobody_speaks_for_the_owner() {
    assert_eq!(who(&ConnectionGrant::owner()), None);
}

#[test]
fn what_does_not_fit_in_a_line_is_not_said() -> Tested {
    let mut who: Who = serde_json::from_value(phone())?;
    let line = |who: &Who| {
        let who = who.clone();
        let (comes, fd) = (1, 1);
        ToServer::Comes { comes, fd, who }.line()
    };
    let more = LONGEST - line(&who).ok_or("no line")?.len();
    // `null` goes, and two quotes come.
    who.label = Some("a".repeat(more + 2));
    assert_eq!(line(&who).map(|line| line.len()), Some(LONGEST));
    who.label = Some("a".repeat(more + 3));
    assert_eq!(line(&who), None);
    Ok(())
}

#[derive(Debug, serde::Deserialize)]
struct Example {
    to: String,
    then: String,
    line: String,
}

/// What becomes of a line that is read as a `T`.
fn read<T: serde::de::DeserializeOwned>(line: &str) -> (&'static str, String) {
    let Ok(named) = serde_json::from_str::<Named>(line) else {
        return ("ends", String::new());
    };
    match serde_json::from_str::<T>(line) {
        Ok(_) => ("taken", String::new()),
        Err(why) if named.fd.is_some() && named.carry.is_some() => ("refused", why.to_string()),
        Err(why) => ("ends", why.to_string()),
    }
}

/// The server's tests read the same files.
#[test]
fn each_example_is_read_as_it_says() -> Tested {
    let mut wrong = Vec::new();
    let examples = [
        include_str!("../../../words/to-server.jsonl"),
        include_str!("../../../words/to-edge.jsonl"),
    ];
    for example in examples.iter().flat_map(|file| file.lines()) {
        let example: Example = serde_json::from_str(example)?;
        let (then, why) = match example.to.as_str() {
            "edge" => read::<ToEdge>(&example.line),
            _ => read::<ToServer>(&example.line),
        };
        if then != example.then {
            wrong.push(format!("{}: {then} {why}", example.line));
        }
        if then == "taken" && example.to == "server" {
            // The edge writes it just so.
            let said: ToServer = serde_json::from_str(&example.line)?;
            let line: Value = serde_json::from_str(&example.line)?;
            assert_eq!(serde_json::to_value(said)?, line);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

#[test]
fn what_no_one_word_can_say_lets_nobody_in() -> Tested {
    let mut grant = scoped_grant(&parse_scopes(&["observe@global"]), None)?;
    if let Authority::Scoped { effective, .. } = &mut grant.authority {
        let (asked, ceiling) = (["observe@group:3"], ["observe,input@host"]);
        *effective = EffectiveScopeSet::intersect(&parse_scopes(&asked), &parse_scopes(&ceiling))?;
        assert!(!effective.is_empty());
    }
    assert_eq!(who(&grant), None);
    // It goes by what is left of them, and not by what was given.
    if let Authority::Scoped { effective, .. } = &mut grant.authority {
        *effective = EffectiveScopeSet::default();
    }
    assert_eq!(who(&grant).ok_or("nobody")?.may, Vec::<String>::new());
    Ok(())
}
