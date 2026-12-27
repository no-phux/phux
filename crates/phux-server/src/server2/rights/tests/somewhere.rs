//! What a client is told that it may do is what it may do.

use super::super::somewhere::Somewhere;
use super::*;

fn list(words: &str) -> Vec<String> {
    words.split_whitespace().map(str::to_owned).collect()
}

/// `session` and `block` stand for ours.
fn grant(scopes: &str, session: SessionKey, block: BlockKey) -> Tested<ConnectionGrant> {
    let named = scopes
        .replace("session:ours", &format!("session:{session}"))
        .replace("resource:ours", &format!("resource:{block}"));
    let scopes: Vec<_> = named.split_whitespace().collect();
    Ok(scoped_grant(&parse_scopes(&scopes), None)?)
}

const ALL: &str = "inventory observe create bind input signal organize terminate";

/// The scopes, whether the client said that it only looks, what a server that
/// passes it on lets through, and what it is told: what it may and what is held.
type Row = (
    &'static str,
    bool,
    Option<&'static str>,
    &'static str,
    &'static str,
);

const TABLE: [Row; 13] = [
    // A paired device.
    ("PAIRED", false, None, ALL, ""),
    ("PAIRED", true, None, "inventory observe", ""),
    // A link to look, to a block and to a session.
    ("observe@resource:ours", false, None, "observe", ""),
    (
        "inventory,observe@session:ours",
        false,
        None,
        "inventory observe",
        "",
    ),
    // A guest of a chat who types, and the same who only looks.
    (
        "observe,input@resource:ours",
        false,
        None,
        "observe input",
        "",
    ),
    ("observe,input@resource:ours", true, None, "observe", ""),
    // Who may start one thing.
    (
        "observe,create@resource:ours",
        false,
        None,
        "observe create",
        "",
    ),
    // What the owner says yes to each time, also where another scope gives it.
    ("observe,?signal@global", false, None, "observe", "signal"),
    (
        "observe,?signal@global signal@session:ours",
        false,
        None,
        "observe signal",
        "",
    ),
    // Another server lets less through, and it can hold what was free.
    ("PAIRED", false, Some("observe@global"), "observe", ""),
    (
        "PAIRED",
        false,
        Some("observe,?signal@global"),
        "observe",
        "signal",
    ),
    // Only content of one class, and a session that is not there.
    ("observe,?input@display", false, None, "", ""),
    ("observe@session:gone", false, None, "", ""),
];

/// Each place there is, with the verbs that are given there.
fn given(rights: &Rights, model: &Model) -> (Verbs, Verbs) {
    let sessions = model.sessions().map(|session| On::Session(session.key));
    let blocks = model.blocks().map(On::Block);
    let mut sum = (Verbs::EMPTY, Verbs::EMPTY);
    for on in std::iter::once(On::Host).chain(sessions).chain(blocks) {
        for verb in Verb::ALL {
            let one = Verbs::of(&[verb]);
            if rights.check(&Need::of(&[verb]), on, "try it").is_ok() {
                sum.0 = sum.0.union(one);
            } else if rights.on(on).is_held(verb) {
                sum.1 = sum.1.union(one);
            }
        }
    }
    sum
}

fn has(words: &[String], verbs: Verbs) -> bool {
    Verb::ALL
        .into_iter()
        .all(|verb| verbs.contains(verb) == words.contains(&verb.name().to_lowercase()))
}

#[tokio::test(start_paused = true)]
async fn a_client_is_told_what_it_may_do_and_never_more() -> Tested {
    let told = async {
        let place = Place::new().await?;
        let ours = place.block(LINE, place.ours).await?;
        place.block(LINE, place.theirs).await?;
        let gone = SessionKey::from_bytes([9; 16]);
        place.host.with(|server, _| -> Tested {
            let model = &server.known;
            for (scopes, only_looks, within, may, held) in TABLE {
                let scopes = scopes
                    .replace("PAIRED", crate::workload::PAIRED_DEVICE_SCOPE)
                    .replace("session:gone", &format!("session:{gone}"));
                let mut rights = Rights::new(&grant(&scopes, place.ours, ours)?, only_looks, model);
                if let Some(words) = within {
                    rights = rights.within(&list(words));
                }
                let said = rights.somewhere(model);
                let want = Somewhere {
                    may: list(may),
                    held: list(held),
                };
                assert_eq!(said, want, "{scopes} {only_looks} {within:?}");
                let (free, asked) = given(&rights, model);
                assert!(has(&said.may, free), "{scopes}");
                assert!(has(&said.held, asked.without(free)), "{scopes}");
            }
            let owner = ConnectionGrant::owner();
            assert_eq!(
                Rights::new(&owner, false, model).somewhere(model).may,
                list(ALL)
            );
            let looks = Rights::new(&owner, true, model).somewhere(model);
            assert_eq!(looks.may, list("inventory observe"));
            Ok(())
        })
    };
    LocalSet::new().run_until(told).await
}
