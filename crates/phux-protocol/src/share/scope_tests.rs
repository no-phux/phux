use super::*;

fn grant(text: &str) -> ShareScope {
    ShareScope::parse(text).expect("grant")
}

#[test]
fn grammar_round_trips_and_malformed_images_are_refused() {
    let read = grant("read@share:notes");
    assert_eq!(read.to_string(), "read@share:notes");
    assert_eq!(ShareScope::parse(&read.to_string()).unwrap(), read);
    assert!(read.expires_at.is_none());
    let rw = grant("rw@share:notes/docs/a");
    assert_eq!(rw.prefix.as_str(), "docs/a");
    assert!(rw.encode().len() > 4);

    let timed = read.clone().with_expiry(Some(1_700_000_000));
    let bytes = timed.encode();
    assert_eq!(ShareScope::decode(&bytes).unwrap(), timed);
    assert_eq!(ShareScope::decode(&bytes).unwrap().encode(), bytes);

    let open = read.encode();
    assert_eq!(ShareScope::decode(&open).unwrap(), read);

    let mut truncated = bytes.clone();
    truncated.pop();
    assert_eq!(ShareScope::decode(&truncated), Err(ShareError::Truncated));
    assert_eq!(ShareScope::decode(&[]), Err(ShareError::Truncated));

    let mut trailing = bytes.clone();
    trailing.push(0xff);
    assert_eq!(
        ShareScope::decode(&trailing),
        Err(ShareError::TrailingBytes)
    );

    let mut unknown = bytes;
    unknown[0] = 0x02;
    assert_eq!(ShareScope::decode(&unknown), Err(ShareError::UnknownTag));
    unknown[0] = VERSION;
    unknown[1] = 0x03;
    assert_eq!(ShareScope::decode(&unknown), Err(ShareError::UnknownTag));
    unknown[1] = TAG_READ;
    unknown[2] = 0x7f;
    assert_eq!(ShareScope::decode(&unknown), Err(ShareError::UnknownTag));

    let non_minimal =
        ShareScope::from_target(ShareAccess::Read, "notes/docs/").expect_err("trailing slash");
    assert_eq!(non_minimal, ShareGrammarError::NonCanonical);
    let image = canonical_with_prefix("notes", "docs/");
    assert_eq!(ShareScope::decode(&image), Err(ShareError::NonMinimal));
    let dotted = canonical_with_prefix("notes", "a/./b");
    assert_eq!(ShareScope::decode(&dotted), Err(ShareError::NonMinimal));
    let doubled = canonical_with_prefix("notes", "a//b");
    assert_eq!(ShareScope::decode(&doubled), Err(ShareError::NonMinimal));
    let control = canonical_with_prefix("notes", "a\u{1b}b");
    assert_eq!(ShareScope::decode(&control), Err(ShareError::InvalidPrefix));
}

#[test]
fn grammar_refusals_cover_escape_and_length() {
    let refusals = [
        ("", ShareGrammarError::Shape),
        ("read", ShareGrammarError::Shape),
        ("observe@share:notes", ShareGrammarError::UnknownAccess),
        ("read@notes", ShareGrammarError::Shape),
        ("read@share:", ShareGrammarError::InvalidName),
        ("read@share:Notes", ShareGrammarError::InvalidName),
        ("read@share:notes/", ShareGrammarError::NonCanonical),
        ("read@share:notes/a//b", ShareGrammarError::NonCanonical),
        ("read@share:notes/a/./b", ShareGrammarError::NonCanonical),
        ("read@share:notes/..", ShareGrammarError::DotDot),
        ("read@share:notes/a/../b", ShareGrammarError::DotDot),
        ("read@share:/notes", ShareGrammarError::Absolute),
        ("read@share:notes/.git", ShareGrammarError::DotGit),
        ("read@share:notes/.GIT", ShareGrammarError::DotGit),
        ("read@share:notes/git~1", ShareGrammarError::DotGit),
        ("read@share:notes/.g\u{200c}it", ShareGrammarError::DotGit),
        ("read@share:notes/a\u{0}b", ShareGrammarError::Control),
        ("read@share:notes/a\nb", ShareGrammarError::Control),
        ("read@share:notes/a\u{1b}b", ShareGrammarError::Control),
        ("read@share:notes/a\u{7f}b", ShareGrammarError::Control),
        ("read@share:notes/a\u{85}b", ShareGrammarError::Control),
        ("read@share:notes/a\u{9f}b", ShareGrammarError::Control),
    ];
    for (text, expected) in refusals {
        assert_eq!(ShareScope::parse(text), Err(expected), "{text:?}");
    }
    let long_name = format!("read@share:{}", "a".repeat(MAX_SHARE_NAME_BYTES + 1));
    assert_eq!(
        ShareScope::parse(&long_name),
        Err(ShareGrammarError::InvalidName)
    );
    let long_prefix = format!(
        "read@share:notes/{}",
        "a".repeat(MAX_SHARE_PREFIX_BYTES + 1)
    );
    assert_eq!(
        ShareScope::parse(&long_prefix),
        Err(ShareGrammarError::TooLong)
    );
    let exact = format!("read@share:{}", "b".repeat(MAX_SHARE_NAME_BYTES));
    assert!(ShareScope::parse(&exact).is_ok());
}

#[test]
fn covers_includes_the_prefix_itself_and_refuses_the_boundaries() {
    let prefix = SharePath::parse("a").unwrap();
    let scope = grant("rw@share:notes/a");
    assert!(
        prefix.covers(&SharePath::parse("a").unwrap()),
        "the prefix itself"
    );
    assert!(scope.covers(&SharePath::parse("a").unwrap()));
    assert!(prefix.covers(&SharePath::parse("a/b").unwrap()), "a child");
    assert!(
        !prefix.covers(&SharePath::parse("ab").unwrap()),
        "a sibling that shares the string prefix"
    );
    assert!(!prefix.covers(&SharePath::parse("ab/x").unwrap()));
    assert!(
        !prefix.covers(&SharePath::parse("A").unwrap()),
        "case differs"
    );
    assert!(!prefix.covers(&SharePath::parse("A/x").unwrap()));
    assert!(!prefix.covers(&SharePath::parse("").unwrap()));

    let nested = SharePath::parse("a/b").unwrap();
    assert!(nested.covers(&SharePath::parse("a/b").unwrap()));
    assert!(nested.covers(&SharePath::parse("a/b/c").unwrap()));
    assert!(!nested.covers(&SharePath::parse("a/bc").unwrap()));
    assert!(!nested.covers(&SharePath::parse("a").unwrap()));

    let root = SharePath::parse("").unwrap();
    let root_scope = grant("rw@share:notes");
    assert!(
        root.covers(&SharePath::parse("").unwrap()),
        "an empty grant"
    );
    assert!(root.covers(&SharePath::parse("a").unwrap()));
    assert!(root.covers(&SharePath::parse("A/x").unwrap()));
    assert!(root_scope.covers(&SharePath::parse("").unwrap()));
    assert!(root_scope.covers(&SharePath::parse("ab/x").unwrap()));
}

#[test]
fn a_grant_covers_its_prefix_component_wise() {
    let nested = grant("read@share:notes/a");
    assert!(nested.covers(&SharePath::parse("a").unwrap()));
    assert!(nested.covers(&SharePath::parse("a/b").unwrap()));
    assert!(!nested.covers(&SharePath::parse("ab").unwrap()));
    assert!(!nested.covers(&SharePath::parse("ab/x").unwrap()));
    // Case is significant: `a` does not cover `A/x`.
    assert!(!nested.covers(&SharePath::parse("A/x").unwrap()));
    assert!(!nested.covers(&SharePath::parse("").unwrap()));
    let root = grant("rw@share:notes");
    assert!(root.covers(&SharePath::parse("ab/x").unwrap()));
    assert!(root.covers(&SharePath::parse("").unwrap()));
}

#[test]
fn a_past_expiry_is_not_current() {
    let timed = grant("rw@share:notes").with_expiry(Some(50));
    assert!(
        !timed.is_current_at(50),
        "an expiry equal to now has passed"
    );
    assert!(!timed.is_current_at(51), "a later instant has passed");
    assert!(timed.is_current_at(49));
}

#[test]
fn expiry_is_honoured_and_not_invented() {
    let open = grant("rw@share:notes/docs");
    assert!(open.is_current_at(i64::MAX));
    let timed = open.with_expiry(Some(50));
    assert!(timed.is_current_at(49));
    assert!(!timed.is_current_at(50));
    assert!(!timed.is_current_at(51));
    assert_eq!(
        ShareScope::decode(&timed.encode()).unwrap().expires_at,
        Some(50)
    );
}

/// Build a version-1 read image whose prefix bytes are exactly `prefix`,
/// including spellings the decoder must refuse.
fn canonical_with_prefix(name: &str, prefix: &str) -> Vec<u8> {
    let mut out = vec![VERSION, TAG_READ, TAG_NO_EXPIRY];
    out.push(u8::try_from(name.len()).unwrap());
    out.extend_from_slice(name.as_bytes());
    let len = u16::try_from(prefix.len()).unwrap();
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(prefix.as_bytes());
    out
}
