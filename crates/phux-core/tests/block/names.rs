//! What each kind of name accepts.

use phux_core::block::{CreatorName, ExternalId, FlavorName, NameError, PluginId, Share};

const fn form<T>(result: &Result<T, NameError>) -> bool {
    matches!(result, Err(NameError::Form(_)))
}

const fn length<T>(result: &Result<T, NameError>) -> bool {
    matches!(result, Err(NameError::Length { .. }))
}

#[test]
fn a_creator_name_is_dotted_kebab_case() {
    for good in ["phux.terminal", "a.b", "acme.board-2.v1", "unknown.v1"] {
        assert_eq!(good.parse::<CreatorName>().unwrap().as_str(), good);
    }
    assert!(CreatorName::new(format!("a.{}", "b".repeat(126))).is_ok());
    assert!(length(&CreatorName::new(format!("a.{}", "b".repeat(127)))));
    assert!(length(&CreatorName::new("ab")));
    for bad in [
        "claude", "a..b", ".ab", "ab.", "a.2b", "A.b", "a.b_c", "a.-b", "a.b-", "a.b--c", "a.é",
        "a. b",
    ] {
        assert!(form(&CreatorName::new(bad)), "{bad}");
    }
}

#[test]
fn a_flavor_name_is_kebab_case() {
    for good in ["shell", "s", "claude-code", "3d"] {
        assert_eq!(good.parse::<FlavorName>().unwrap().to_string(), good);
    }
    assert!(FlavorName::new("a".repeat(64)).is_ok());
    assert!(length(&FlavorName::new("a".repeat(65))));
    assert!(length(&FlavorName::new("")));
    for bad in ["Shell", "a.b", "a_b", "-a", "a-", "a--b", "a b"] {
        assert!(form(&FlavorName::new(bad)), "{bad}");
    }
}

#[test]
fn a_plugin_id_follows_the_manifest_rule() {
    for good in ["acme", "Acme_1:x.y-z", ".a"] {
        assert!(PluginId::new(good).is_ok(), "{good}");
    }
    assert!(PluginId::new("a".repeat(120)).is_ok());
    assert!(length(&PluginId::new("a".repeat(121))));
    for bad in ["..", "server", "SERVER", "a/b", " a"] {
        assert!(form(&PluginId::new(bad)), "{bad}");
    }
}

#[test]
fn an_external_id_is_any_bounded_text() {
    assert!(ExternalId::new("Session 7/ü\n").is_ok());
    assert!(ExternalId::new("a".repeat(256)).is_ok());
    assert!(length(&ExternalId::new("a".repeat(257))));
    assert!(length(&ExternalId::new("")));
}

#[test]
fn a_share_is_strictly_between_nothing_and_everything() {
    for part in [1, 5000, 9999] {
        let share: Share = serde_json::from_str(&part.to_string()).unwrap();
        assert_eq!((share.get(), share.rest().get()), (part, 10_000 - part));
    }
    for bad in ["0", "10000", "65535", "-1", "0.5", "null"] {
        assert!(serde_json::from_str::<Share>(bad).is_err(), "{bad}");
    }
}
