//! Properties for fixed `phux send-keys` argument bugs. Each property
//! names the fix it guards and fails on that fix's parent.
use super::*;
use proptest::prelude::*;

/// An argument a user may mean as text or a key: never spelled like a long
/// flag. Lower-case words (some are key names), dashes not followed by a
/// letter, and dashed text that contains a space.
fn key_or_text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z]{1,8}",
        "[a-z ]{1,12}",
        "-{1,2}[0-9]{0,3}",
        "--[a-z]{1,5} [a-z]{1,5}",
        Just("Enter".to_owned()),
        Just("C-c".to_owned()),
    ]
}

/// A long flag as a user might type it after the keys.
fn long_flag() -> impl Strategy<Value = String> {
    "--[a-zA-Z][a-z-]{0,8}(=[a-z/.]{1,8})?"
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// A long flag anywhere among the keys is refused at its position
    /// before anything is sent; without one the keys pass the flag check.
    ///
    /// Fix 1ce7260b8 (#3297): `phux send-keys build x Enter --json` typed
    /// `--json` into the pane and exited 0.
    #[test]
    fn a_flag_among_the_keys_is_refused_at_its_position(
        mut keys in proptest::collection::vec(key_or_text(), 0..6),
        flag in proptest::option::of((long_flag(), any::<proptest::sample::Index>())),
    ) {
        let at = flag.map(|(flag, at)| {
            let at = at.index(keys.len() + 1);
            keys.insert(at, flag);
            at
        });
        let refused = check_send_keys(&keys).err().map(|err| err.index);
        prop_assert_eq!(refused, at, "{:?}", keys);
    }
}
