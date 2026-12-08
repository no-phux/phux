//! Just enough Rust reading for the shape ratchets: source as tokens with
//! comments, strings and test-only items gone, and a struct's field names.
//!
//! Hand-written because `syn` is only a proc-macro's dependency here, not
//! one of this test's; the cases at the bottom hold what it must get right.

/// `source` as tokens: identifiers and numbers, `::`, `->`, `=>`, and every
/// other character alone. Comments and string and char literals are dropped.
pub(crate) fn tokens(source: &str) -> Vec<&str> {
    lex(source, false)
}

/// [`tokens`] with each string literal kept as a token of its own, quotes
/// and all, for the copy policy to read.
pub(crate) fn tokens_and_strings(source: &str) -> Vec<&str> {
    lex(source, true)
}

fn lex(source: &str, strings: bool) -> Vec<&str> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let rest = &source[at..];
        if let Some(skip) = skipped(bytes, at) {
            if strings && rest.starts_with(['"', 'r', 'b']) {
                out.push(&rest[..skip]);
            }
            at += skip;
        } else if rest.starts_with("r#") && !after_word(bytes, at) {
            // A raw identifier is its name.
            at += 2;
        } else if is_word(byte) {
            let len = rest.bytes().take_while(|b| is_word(*b)).count();
            out.push(&rest[..len]);
            at += len;
        } else if ["::", "->", "=>"].iter().any(|two| rest.starts_with(two)) {
            out.push(&rest[..2]);
            at += 2;
        } else {
            let len = rest.chars().next().map_or(1, char::len_utf8);
            if !byte.is_ascii_whitespace() {
                out.push(&rest[..len]);
            }
            at += len;
        }
    }
    out
}

const fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

/// The length of the comment or literal starting at `at`, if one does.
fn skipped(bytes: &[u8], at: usize) -> Option<usize> {
    let rest = bytes.get(at..)?;
    match rest {
        [b'/', b'/', ..] => Some(rest.iter().take_while(|b| **b != b'\n').count()),
        [b'/', b'*', ..] => Some(block_comment(rest)),
        [b'"', ..] => Some(string(rest)),
        [b'b', raw @ ..] if !after_word(bytes, at) => raw_string(raw).map(|len| len + 1),
        [b'r', ..] if !after_word(bytes, at) => raw_string(rest),
        [b'\'', ..] => char_literal(rest),
        _ => None,
    }
}

/// Whether the byte before `at` is part of the same identifier.
fn after_word(bytes: &[u8], at: usize) -> bool {
    at.checked_sub(1)
        .and_then(|before| bytes.get(before))
        .is_some_and(|byte| is_word(*byte))
}

/// A `/* .. */` comment's length; they nest.
fn block_comment(rest: &[u8]) -> usize {
    let (mut depth, mut at) = (0_usize, 0);
    while at < rest.len() {
        match rest.get(at..at + 2) {
            Some(b"/*") => (depth, at) = (depth + 1, at + 2),
            Some(b"*/") => (depth, at) = (depth - 1, at + 2),
            _ => at += 1,
        }
        if depth == 0 {
            break;
        }
    }
    at
}

/// A `"..."` string's length, escapes honoured.
fn string(rest: &[u8]) -> usize {
    let mut at = 1;
    while let Some(&byte) = rest.get(at) {
        at += if byte == b'\\' { 2 } else { 1 };
        if byte == b'"' {
            break;
        }
    }
    at.min(rest.len())
}

/// An `r#"..."#` string's length; `None` for anything else starting `r`.
fn raw_string(rest: &[u8]) -> Option<usize> {
    if rest.first() != Some(&b'r') {
        return None;
    }
    let hashes = rest.iter().skip(1).take_while(|b| **b == b'#').count();
    if rest.get(1 + hashes) != Some(&b'"') {
        return None;
    }
    let body = rest.get(2 + hashes..)?;
    let closes = |at: &usize| {
        body.get(*at) == Some(&b'"')
            && body
                .get(at + 1..at + 1 + hashes)
                .is_some_and(|tail| tail.iter().all(|b| *b == b'#'))
    };
    let end = (0..body.len()).find(closes)?;
    Some(2 + hashes + end + 1 + hashes)
}

/// A char literal's length; `None` for a lifetime (`'a`).
fn char_literal(rest: &[u8]) -> Option<usize> {
    if rest.get(1) == Some(&b'\\') {
        let close = rest.iter().skip(3).position(|b| *b == b'\'')?;
        return Some(3 + close + 1);
    }
    // One character of 1 to 4 bytes, then the closing quote.
    (1..=4)
        .find(|len| rest.get(1 + len) == Some(&b'\''))
        .filter(|len| {
            rest.get(1..1 + len)
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
                .is_some_and(|text| text.chars().count() == 1)
        })
        .map(|len| len + 2)
}

/// `tokens` without the items behind `#[cfg(test)]` or `#[cfg(any(test, ..))]`.
pub(crate) fn production<'a>(tokens: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&token) = tokens.get(at) {
        let gate = tokens.get(at..).unwrap_or_default();
        if matches!(
            gate,
            ["#", "[", "cfg", "(", "test", ")", "]", ..]
                | ["#", "[", "cfg", "(", "any", "(", "test", ..]
        ) {
            at = item_end(tokens, at);
        } else {
            out.push(token);
            at += 1;
        }
    }
    out
}

/// The index after the item whose attributes start at `at`: past its `;`,
/// or past the `}` closing its first block.
fn item_end(tokens: &[&str], mut at: usize) -> usize {
    while tokens.get(at) == Some(&"#") {
        at = group_end(tokens, at + 1);
    }
    let mut depth = 0_usize;
    while let Some(&token) = tokens.get(at) {
        at += 1;
        match token {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            ";" if depth == 0 => break,
            _ => {}
        }
    }
    at
}

/// The index after the bracket group opening at `at`.
pub(crate) fn group_end(tokens: &[&str], mut at: usize) -> usize {
    let mut depth = 0_usize;
    while let Some(&token) = tokens.get(at) {
        at += 1;
        match token {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            break;
        }
    }
    at
}

/// The field names of the braced `struct name` in `tokens`, `cfg`-gated
/// ones included; `None` when there is no such struct or a field of it
/// does not read as `[attributes] [pub[(..)]] name: Type`.
pub(crate) fn fields<'a>(tokens: &[&'a str], name: &str) -> Option<Vec<&'a str>> {
    let start = tokens
        .windows(2)
        .position(|pair| matches!(pair, ["struct", found] if *found == name))?;
    // Generics and a where clause, up to the body.
    let mut angle = 0_usize;
    let mut at = start + 2;
    loop {
        match *tokens.get(at)? {
            "<" => angle += 1,
            ">" => angle = angle.saturating_sub(1),
            "{" if angle == 0 => break,
            ";" | "(" if angle == 0 => return None,
            _ => {}
        }
        at += 1;
    }
    let body = tokens.get(at + 1..group_end(tokens, at).checked_sub(1)?)?;
    let mut names = Vec::new();
    for field in split_fields(body) {
        if !field.is_empty() {
            names.push(field_name(field)?);
        }
    }
    Some(names)
}

/// `body` split at the commas between fields, not those inside a type.
fn split_fields<'t, 'a>(body: &'t [&'a str]) -> Vec<&'t [&'a str]> {
    let mut depth = 0_usize;
    let mut from = 0;
    let mut out = Vec::new();
    for (at, token) in body.iter().enumerate() {
        match *token {
            "(" | "[" | "{" | "<" => depth += 1,
            ")" | "]" | "}" | ">" => depth = depth.saturating_sub(1),
            "," if depth == 0 => {
                out.push(body.get(from..at).unwrap_or_default());
                from = at + 1;
            }
            _ => {}
        }
    }
    out.push(body.get(from..).unwrap_or_default());
    out
}

fn field_name<'a>(field: &[&'a str]) -> Option<&'a str> {
    let mut at = 0;
    while field.get(at) == Some(&"#") {
        at = group_end(field, at + 1);
    }
    if field.get(at) == Some(&"pub") {
        at += 1;
        if field.get(at) == Some(&"(") {
            at = group_end(field, at);
        }
    }
    let name = *field.get(at)?;
    let named = name.bytes().all(is_word) && field.get(at + 1) == Some(&":");
    named.then_some(name)
}

#[test]
fn comments_and_literals_are_not_tokens() {
    let source = r##"
        // struct A { x: u8 }
        /* outer /* nested */ still */
        let a = "a // not a comment \" {";
        let b = r#"raw " { "#;
        let c = ['"', '\'', '{', 'é'];
        let d: &'static str = b"}";
        let e = br#"raw " bytes { "#;
        let r#type = 1;
    "##;
    let found = tokens(source).join(" ");
    assert_eq!(
        found,
        "let a = ; let b = ; let c = [ , , , ] ; let d : & ' static str = b ; let e = ; let type = 1 ;"
    );
}

#[test]
fn test_only_items_are_not_production() {
    let source = "fn a() {}\n#[cfg(test)]\n#[allow(x)]\nmod tests { fn b() { c(); } }\n\
                  #[cfg(test)]\nuse d::e;\n#[cfg(any(test, feature = \"t\"))]\nfn f() {}\nfn g() {}";
    assert_eq!(
        production(&tokens(source)).join(" "),
        "fn a ( ) { } fn g ( ) { }"
    );
}

#[test]
fn a_structs_fields_are_named() {
    let source = r#"
        struct Other { not_this: u8 }
        #[expect(clippy::x, reason = "a, b: c")]
        pub struct Desk<'a, T: Fn(u8, u8) -> u8>
        where
            T: Clone,
        {
            pub connection: connection::Connection,
            /// A doc, with: a colon, and a comma.
            toasts: Option<(u8, Vec<[u8; 16]>)>,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            pub(super) gated: BTreeMap<String, fn(u8, u8) -> Option<u8>>,
            #[expect(
                clippy::option_option,
                reason = "`None` is no preview; `Some(None)` previews over no theme"
            )]
            pub(crate) theme: Option<Option<&'a T>>,
            r#type: u8,
        }
        impl Desk { fn f(&self) { let Self { connection: c, .. } = self; } }
    "#;
    assert_eq!(
        fields(&tokens(source), "Desk"),
        Some(vec!["connection", "toasts", "gated", "theme", "type"])
    );
    assert_eq!(fields(&tokens(source), "Other"), Some(vec!["not_this"]));
}

#[test]
fn what_is_not_a_braced_struct_has_no_fields() {
    for source in [
        "struct Desk;",
        "struct Desk(u8, u8);",
        "struct Desktop { a: u8 }",
        "enum Desk { A }",
        "struct Desk { a: u8, oops }",
    ] {
        assert_eq!(fields(&tokens(source), "Desk"), None, "{source}");
    }
    assert_eq!(fields(&tokens("struct Desk {}"), "Desk"), Some(vec![]));
}
