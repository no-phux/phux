//! The names closest to a mistyped one.

/// The bar a candidate must clear to be suggested: usage-rs's (and clap's)
/// Jaro score, so phux never suggests something the parser thought too far.
const SIMILAR: f64 = 0.7;

/// Longest name the Jaro score flatters. Two matching letters put `on`
/// over the bar for `frobnicate`, so a name this short is suggested only
/// for a word at most one letter longer (`lss` is `ls`).
const SHORT_NAME_CHARS: usize = 2;

/// The candidates over the similarity bar, best first (ties by name),
/// leaving out a one- or two-letter name unless `typed` is about as short.
#[must_use]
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
    let real = |count: usize| f64::from(u32::try_from(count).unwrap_or(u32::MAX));
    let (m, t) = (real(matches), real(transpositions) / 2.0);
    let (la, lb) = (real(a.len()), real(b.len()));
    (m / la + m / lb + (m - t) / m) / 3.0
}

#[cfg(test)]
mod tests {
    use super::{jaro, nearest};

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
}
