//! The parser's suggestions, said phux's way. usage-rs renders a failure
//! with `tip:` lines whose candidates run worst match first and include
//! aliases and two-letter names; phux prints `hint:` everywhere, best match
//! first, and suggests a subcommand only when one is genuinely close.

use crate::Cli;

/// The bar a candidate must clear to be suggested: usage-rs's (and clap's)
/// Jaro score, so phux never suggests something the parser thought too far.
const SIMILAR: f64 = 0.7;

/// Longest name the Jaro score flatters. Two matching letters put `on`
/// over the bar for `frobnicate`, so a name this short is suggested only
/// for a word at most one letter longer (`lss` is `ls`).
const SHORT_NAME_CHARS: usize = 2;

/// The marker usage-rs opens each suggestion line with.
const TIP: &str = "tip: ";

/// Verbs people bring from other multiplexers that phux spells as a flag:
/// the word, and the hint that replaces the near-miss list.
const ELSEWHERE: [(&str, &str); 1] = [(
    "split",
    "to split a pane, run `phux spawn --target PANE --split vertical` \
     (side by side) or `--split horizontal` (stacked)",
)];

/// Rewrite the rendered failure's tip lines as phux hints: subcommand
/// suggestions recomputed from the command tree, every other candidate
/// list best match first, and `tip:` spelled `hint:`.
pub(crate) fn rewrite_tips(rendered: &str, err: &usage::Error<'_, '_>, words: &[String]) -> String {
    let subcommands = unrecognized_subcommand(err, words);
    let mut out = String::with_capacity(rendered.len());
    for line in rendered.split_inclusive('\n') {
        let body = line.trim_start();
        let Some(tip) = body.strip_prefix(TIP) else {
            out.push_str(line);
            continue;
        };
        let indent = &line[..line.len() - body.len()];
        let newline = if line.ends_with('\n') { "\n" } else { "" };
        let tip = tip.trim_end_matches('\n');
        let rewritten = match (similar_list(tip), &subcommands) {
            (Some((noun, _)), Some(near)) if noun == "subcommand" => ELSEWHERE
                .iter()
                .find(|(word, _)| near.first() == Some(word))
                .map_or_else(
                    || similar_line(noun, near),
                    |(_, hint)| Some((*hint).to_owned()),
                ),
            (Some((noun, mut near)), _) => {
                near.reverse();
                similar_line(noun, &near)
            }
            (None, _) => Some(tip.to_owned()),
        };
        if let Some(text) = rewritten {
            out.extend([indent, "hint: ", &text, newline]);
        }
    }
    // A dropped suggestion leaves the blank line that opened it.
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out
}

/// `(noun, candidates)` from usage-rs's `a similar NOUN exists: 'a'` or
/// `some similar NOUNs exist: 'a', 'b'`.
fn similar_list(tip: &str) -> Option<(&str, Vec<&str>)> {
    let (noun, list) = if let Some(rest) = tip.strip_prefix("a similar ") {
        rest.split_once(" exists: ")?
    } else {
        let rest = tip.strip_prefix("some similar ")?;
        let (nouns, list) = rest.split_once(" exist: ")?;
        (nouns.strip_suffix('s')?, list)
    };
    let list = list.strip_prefix('\'')?.strip_suffix('\'')?;
    Some((noun, list.split("', '").collect()))
}

/// The hint text naming `near`, or `None` when nothing is close.
fn similar_line(noun: &str, near: &[&str]) -> Option<String> {
    let quoted: Vec<String> = near.iter().map(|word| format!("'{word}'")).collect();
    match quoted.as_slice() {
        [] => None,
        [one] => Some(format!("a similar {noun} exists: {one}")),
        many => Some(format!("some similar {noun}s exist: {}", many.join(", "))),
    }
}

/// For a word refused where a subcommand was expected, the visible
/// subcommands of that command close to it, best first. `None` for any
/// other failure.
fn unrecognized_subcommand(
    err: &usage::Error<'_, '_>,
    words: &[String],
) -> Option<Vec<&'static str>> {
    let usage::Error::UnexpectedArg { token } = err else {
        return None;
    };
    let typed = String::from_utf8_lossy(token);
    if typed.starts_with('-') {
        return None;
    }
    let at = words.iter().position(|word| *word == typed)?;
    let parent = command_at(&words[..at]);
    let elsewhere = ELSEWHERE
        .iter()
        .filter(|_| std::ptr::eq(parent, Cli::spec().root))
        .map(|(word, _)| *word);
    let names: Vec<&'static str> = parent
        .subcommands
        .iter()
        .filter(|sub| !sub.hide)
        .map(|sub| sub.cmd.name)
        .chain(elsewhere)
        .collect();
    Some(nearest(&typed, &names))
}

/// The command the typed words select, resolving aliases and passing over
/// flags and values.
fn command_at(words: &[String]) -> &'static usage::spec::CommandMeta<'static> {
    let mut meta = Cli::spec().root;
    for word in words {
        let found = meta
            .subcommands
            .iter()
            .find(|sub| sub.cmd.name == word || sub.cmd.aliases.contains(&word.as_str()));
        if let Some(sub) = found {
            meta = sub;
        }
    }
    meta
}

/// The candidates over the [`SIMILAR`] bar, best first (ties by name),
/// leaving out a [`SHORT_NAME_CHARS`] name unless `typed` is about as short.
pub(crate) fn nearest<'a>(typed: &str, candidates: &[&'a str]) -> Vec<&'a str> {
    let typed_chars = typed.chars().count();
    let mut scored: Vec<(f64, &str)> = candidates
        .iter()
        .filter(|name| {
            let chars = name.chars().count();
            chars > SHORT_NAME_CHARS || typed_chars <= chars + 1
        })
        .map(|name| (jaro(typed, name), *name))
        .filter(|(score, _)| *score > SIMILAR)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().map(|(_, name)| name).collect()
}

/// Jaro similarity, 0 (nothing alike) to 1 (the same word): the score
/// usage-rs suggests by, so the bar means the same thing on both sides.
fn jaro(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let window = (a.len().max(b.len()) / 2).saturating_sub(1);
    let mut a_hit = vec![false; a.len()];
    let mut b_hit = vec![false; b.len()];
    let mut matches = 0usize;
    for (i, ch) in a.iter().enumerate() {
        let end = (i + window + 1).min(b.len());
        for j in i.saturating_sub(window)..end {
            if !b_hit[j] && b[j] == *ch {
                a_hit[i] = true;
                b_hit[j] = true;
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0.0;
    }
    let mine = a
        .iter()
        .zip(&a_hit)
        .filter(|(_, hit)| **hit)
        .map(|(c, _)| c);
    let theirs = b
        .iter()
        .zip(&b_hit)
        .filter(|(_, hit)| **hit)
        .map(|(c, _)| c);
    let transpositions = mine.zip(theirs).filter(|(x, y)| x != y).count();
    #[allow(clippy::cast_precision_loss)]
    let (m, t, la, lb) = (
        matches as f64,
        transpositions as f64 / 2.0,
        a.len() as f64,
        b.len() as f64,
    );
    (m / la + m / lb + (m - t) / m) / 3.0
}

/// The plain expectation for a value Rust's own parsers refused, in place
/// of their message (`invalid digit found in string`). Anything else is
/// already phux's wording and passes through.
pub(crate) fn plain_reason(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "invalid digit found in string" | "cannot parse integer from empty string" => {
            "expected a whole number"
        }
        "number too large to fit in target type" => "the number is too large",
        "number too small to fit in target type" => "the number is too small",
        "number would be zero for non-zero type" => "expected a number above 0",
        "invalid float literal" | "cannot parse float from empty string" => "expected a number",
        "provided string was not `true` or `false`" => "expected true or false",
        "invalid IP address syntax" | "invalid socket address syntax" => "expected an address",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{jaro, nearest, plain_reason, rewrite_tips};

    fn words(argv: &[&str]) -> Vec<String> {
        argv.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn jaro_matches_the_parser_score() {
        assert!((jaro("fore", "force") - 0.933).abs() < 0.001);
        assert!((jaro("same", "same") - 1.0).abs() < f64::EPSILON);
        assert!(jaro("abc", "").abs() < f64::EPSILON);
        assert!(jaro("abc", "xyz").abs() < f64::EPSILON);
    }

    #[test]
    fn nearest_is_best_first_and_skips_short_names() {
        assert_eq!(
            nearest("kil", &["kit", "on", "kill", "ls"]),
            ["kill", "kit"]
        );
        assert!(nearest("frobnicate", &["on", "rm", "ls"]).is_empty());
        assert_eq!(nearest("lss", &["ls", "logs", "on"]), ["ls", "logs"]);
        assert!(nearest("zzz", &["kill"]).is_empty());
    }

    /// The real tree: `phux frobnicate` names nothing, `phux kil` puts
    /// `kill` first, and every suggestion line says `hint:`.
    #[test]
    fn unrecognized_subcommands_suggest_only_close_visible_names() {
        let render = |argv: &[&str]| {
            let os: Vec<&std::ffi::OsStr> = std::iter::once("phux")
                .chain(argv.iter().copied())
                .map(std::ffi::OsStr::new)
                .collect();
            let err = crate::Cli::parse_from_argv(&os).expect_err("must refuse");
            let plain = usage::render_failure_plain(crate::Cli::spec(), &os[1..], &err);
            rewrite_tips(&plain, &err, &words(argv))
        };
        let frob = render(&["frobnicate"]);
        assert!(!frob.contains("tip:"), "{frob}");
        assert!(!frob.contains("'on'"), "{frob}");
        let kil = render(&["kil"]);
        assert!(!kil.contains("tip:"), "{kil}");
        let hint = kil
            .lines()
            .find(|line| line.trim_start().starts_with("hint:"))
            .unwrap_or_else(|| panic!("no hint in {kil}"));
        assert!(
            hint.contains("exist") && hint.contains(": 'kill'"),
            "{hint}"
        );
        for typed in ["split", "splt"] {
            let split = render(&[typed]);
            assert!(
                split.contains("phux spawn --target PANE --split"),
                "{split}"
            );
            assert!(!split.contains("'slot'"), "{split}");
        }
    }

    #[test]
    fn other_candidate_lists_run_best_first() {
        let err = usage::Error::UnknownFlag { token: b"--forc" };
        let rendered = "error: x\n\n  tip: some similar arguments exist: '--fork', '--force'\n";
        assert_eq!(
            rewrite_tips(rendered, &err, &[]),
            "error: x\n\n  hint: some similar arguments exist: '--force', '--fork'\n"
        );
        let separator = "  tip: to pass '--zzz' as a value, use '-- --zzz'\n";
        assert_eq!(
            rewrite_tips(separator, &err, &[]),
            "  hint: to pass '--zzz' as a value, use '-- --zzz'\n"
        );
    }

    #[test]
    fn rust_parse_reasons_read_as_expectations() {
        let reason = "abc".parse::<u64>().expect_err("not a number").to_string();
        assert_eq!(plain_reason(&reason), Some("expected a whole number"));
        let reason = "x".parse::<f64>().expect_err("not a number").to_string();
        assert_eq!(plain_reason(&reason), Some("expected a number"));
        assert_eq!(plain_reason("expected SECS"), None);
    }
}
