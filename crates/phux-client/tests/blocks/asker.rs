//! Who `self` is, and for whom it is nobody.

use phux_client::blocks::Asker;
use phux_protocol::v2::words::{Phrase, Place, PlaceWord};
use serde_json::{Value, json};

const HOST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaa";

fn asker(party: &Value, evidence: &Value) -> Asker {
    let you = json!({"party": party, "evidence": evidence, "label": "Anna"});
    Asker::new(Some(&serde_json::from_value(you).unwrap()))
}

fn said(words: &str) -> Phrase {
    Phrase::read(words, None).unwrap()
}

#[test]
fn self_without_a_confirmed_caller_is_refused() {
    let block = json!({"block": {"host": HOST, "block": HOST}});
    let heard = json!({"relayed": {"by": HOST}});
    let nobody = [
        Asker::new(None),
        asker(&block, &json!("unconfirmed")),
        asker(&block, &json!("imported")),
        asker(&block, &heard),
        asker(&block, &json!("telepathy")),
        asker(&json!("unknown"), &json!("issued")),
        asker(&json!({"committee": {}}), &json!("issued")),
    ];
    let about = ["self", "starter", "left", "right", "above", "below"];
    for nobody in &nobody {
        assert_eq!(*nobody, Asker::Unconfirmed);
        for words in about {
            let refused = nobody.check(&said(words)).unwrap_err();
            assert_eq!(refused.reason(), "caller_unconfirmed", "{words}");
            assert!(refused.to_string().contains(words));
        }
        // What names a block by itself needs nobody.
        for words in ["@7", "%tests", "^3fga2c", "work"] {
            assert_eq!(nobody.check(&said(words)), Ok(()));
        }
        let of = Phrase::read("right", Some("@7")).unwrap();
        assert_eq!(nobody.check(&of), Ok(()));
        // A place without a block is beside the caller, so it is refused
        // as well.
        let place = Place::read([(PlaceWord::Stack, None)], None);
        let near = place.unwrap().unwrap().near().unwrap().clone();
        assert!(nobody.check(&near).is_err());
    }
}

#[test]
fn a_confirmed_block_is_self_and_only_some_can_sign() {
    let block = json!({"block": {"host": HOST, "block": HOST}});
    let vouched = json!({"vouched": {"by": "acme.board"}});
    for (evidence, may_sign) in [
        (json!("issued"), true),
        (vouched, true),
        (json!("same_session"), false),
    ] {
        let asker = asker(&block, &evidence);
        assert!(matches!(asker, Asker::Block { signs, .. } if signs == may_sign));
        assert_eq!(asker.check(&said("self")), Ok(()));
    }
}

#[test]
fn someone_in_no_block_hears_that() {
    let owner = json!({"principal": "owner"});
    let refused = asker(&owner, &json!("issued")).check(&said("right"));
    let refused = refused.unwrap_err();
    assert_eq!(refused.reason(), "caller_has_no_block");
    assert!(
        refused.to_string().contains("none that Anna runs in"),
        "{refused}"
    );
}
