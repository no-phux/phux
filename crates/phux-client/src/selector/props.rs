//! Properties for fixed target-resolution bugs. Each property names the
//! fix it guards and fails on that fix's parent.
use super::*;
use crate::rename::check_session_name;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// A session name rename accepts is one the selector grammar reads back
    /// as that session, so every verb can reach it by name; a non-blank
    /// name that reads back is accepted.
    ///
    /// Fix de90ce93f: `phux rename work ""`, `x:y` and `@3` were accepted
    /// and no selector could address the session again.
    #[test]
    fn a_session_name_is_accepted_exactly_when_its_selector_reads_it_back(
        name in "[a-z@#%:/.=^ -]{0,5}",
    ) {
        let accepted = check_session_name(&name).is_ok();
        let reads_back = matches!(parse(&name), Ok(Selector::Session(ref parsed)) if *parsed == name);
        prop_assert_eq!(accepted, reads_back && !name.trim().is_empty(), "{:?} parses as {:?}", name, parse(&name));
    }
}
