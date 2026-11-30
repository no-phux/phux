//! Share grants are their own canonical image, not a terminal scope.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use phux_protocol::scope::{ScopeGrammarError, ScopeGrant, TerminalScopeSet};
use phux_protocol::share::{ShareAccess, ShareScope};
use proptest::prelude::*;

#[test]
fn a_share_grant_is_not_a_terminal_scope() {
    for text in ["read@share:notes", "rw@share:notes/docs"] {
        assert_eq!(
            ScopeGrant::parse(text),
            Err(ScopeGrammarError::UnknownVerb),
            "{text}"
        );
        assert!(
            TerminalScopeSet::parse_all(&[text.to_owned()]).is_err(),
            "{text}"
        );
    }
}

fn name_char() -> impl Strategy<Value = char> {
    prop::sample::select(
        "abcdefghijklmnopqrstuvwxyz0123456789-"
            .chars()
            .collect::<Vec<_>>(),
    )
}

fn share_name() -> impl Strategy<Value = String> {
    prop::collection::vec(name_char(), 1..=32).prop_map(|chars| chars.into_iter().collect())
}

fn component() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(b"abcdefghijklmnop".to_vec()), 1..=8)
        .prop_map(|bytes| String::from_utf8(bytes).unwrap())
}

fn share_scope() -> impl Strategy<Value = ShareScope> {
    (
        prop_oneof![Just(ShareAccess::Read), Just(ShareAccess::ReadWrite)],
        share_name(),
        prop::collection::vec(component(), 0..=3),
        prop::option::of(any::<u64>()),
    )
        .prop_map(|(access, name, parts, expires_at)| {
            let target = if parts.is_empty() {
                name
            } else {
                format!("{name}/{}", parts.join("/"))
            };
            ShareScope::from_target(access, &target)
                .expect("generated target")
                .with_expiry(expires_at)
        })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn canonical_round_trip(scope in share_scope()) {
        let bytes = scope.encode();
        let decoded = ShareScope::decode(&bytes).unwrap();
        prop_assert_eq!(decoded.encode(), bytes);
        prop_assert_eq!(&decoded, &scope);
        let spelled = ShareScope::parse(&scope.to_string())
            .unwrap()
            .with_expiry(scope.expires_at);
        prop_assert_eq!(spelled, scope);
    }

    #[test]
    fn a_decoded_image_was_already_canonical(bytes in prop::collection::vec(any::<u8>(), 0..96)) {
        if let Ok(scope) = ShareScope::decode(&bytes) {
            prop_assert_eq!(scope.encode(), bytes);
        }
    }
}
