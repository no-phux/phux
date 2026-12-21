//! Optimal alignment of one query word inside a title.
//!
//! A greedy left-to-right match lights the first `t`, `a`, `b` it meets, so
//! "tab" scatters over "Toggle a sidebar" instead of landing on "Tabs". This
//! finds the subsequence placement with the best score in `O(word × title)`:
//! letters that start the title or a word, or continue a run, earn bonuses;
//! gaps between them cost.
//!
//! A placement is tight when every letter does one of those two things: it
//! starts a word, or follows the letter before it. "set" is tight in
//! "Settings" and loose in "Close Other Tabs", where it is three letters
//! picked out of the middle of three words.

/// Every matched character.
const MATCH: i32 = 16;
/// A match at the very first character.
const BONUS_START: i32 = 32;
/// A match right after a separator: the start of a word.
const BONUS_BOUNDARY: i32 = 24;
/// A match on a lower-to-upper (or letter-to-digit) hump.
const BONUS_CAMEL: i32 = 20;
/// A match directly after the previous one.
const BONUS_CONSECUTIVE: i32 = 18;
/// Opening a gap between two matched characters.
const GAP_OPEN: i32 = -6;
/// Each further skipped character in that gap.
const GAP_EXTEND: i32 = -1;
/// Each character skipped before the first match, capped by [`LEAD_CAP`].
const LEAD: i32 = -1;
/// The most a late start can cost: a word deep in a title still counts.
const LEAD_CAP: i32 = -8;

/// No placement: low enough to never win, far enough from `i32::MIN` that
/// adding a few bonuses cannot overflow.
const NONE: i32 = i32::MIN / 2;

/// Characters that end a word in a title.
const fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '-' | '_' | '/' | '.' | ':' | '(' | ')' | ',' | '…' | '·' | '@'
        )
}

/// What placing a match at `i` is worth beyond [`MATCH`].
fn position_bonus(chars: &[char], i: usize) -> i32 {
    let Some(prev) = i.checked_sub(1).map(|p| chars[p]) else {
        return BONUS_START;
    };
    let cur = chars[i];
    if is_separator(prev) {
        BONUS_BOUNDARY
    } else if (prev.is_lowercase() && cur.is_uppercase())
        || (prev.is_alphabetic() && cur.is_ascii_digit())
    {
        BONUS_CAMEL
    } else {
        0
    }
}

/// Whether query char `q` matches title char `t`. A query with an upper-case
/// letter is case-sensitive (smart case); otherwise case is ignored.
fn same(q: char, t: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        q == t
    } else {
        q == t || t.to_lowercase().eq(std::iter::once(q))
    }
}

/// How a word may be placed in a title.
#[derive(Debug, Clone, Copy)]
pub(super) struct Placing {
    /// Whether case must match exactly.
    pub case_sensitive: bool,
    /// Only a tight placement: each letter starts a word or continues a run.
    pub tight: bool,
}

/// The best placement of `word` in `title`: its score and the char indices
/// it lit, in order. `None` when `word` cannot be placed: it is not a
/// subsequence of `title`, or no placement is tight and one was asked for.
pub(super) fn align(word: &[char], title: &[char], placing: Placing) -> Option<(i32, Vec<usize>)> {
    let Placing {
        case_sensitive,
        tight,
    } = placing;
    let Some((&first, rest)) = word.split_first() else {
        return Some((0, Vec::new()));
    };
    // Column k counts skipped characters. Word character j lands at j + k,
    // leaving enough room for all remaining characters.
    let width = title.len().checked_sub(word.len())? + 1;
    let mut scores = initial_scores(first, title, width, placing);
    let mut from = Vec::with_capacity(rest.len().checked_mul(width)?);
    for (j, &ch) in rest.iter().enumerate() {
        let mut gap = (NONE, 0);
        for (k, score) in scores.iter_mut().enumerate() {
            // A run keeps k; ties prefer the closest predecessor (largest k).
            let i = j + 1 + k;
            let bonus = position_bonus(title, i);
            let run = (score.saturating_add(BONUS_CONSECUTIVE), k);
            // A tight letter inside a word can only continue a run.
            let (best, prev) = if tight && bonus == 0 {
                run
            } else {
                run.max(gap)
            };
            gap =
                (score.saturating_add(GAP_OPEN), k).max((gap.0.saturating_add(GAP_EXTEND), gap.1));
            from.push(prev);
            *score = if best > NONE / 2 && same(ch, title[i], case_sensitive) {
                best + MATCH + bonus
            } else {
                NONE
            };
        }
    }
    // max_by_key keeps the last tie, so scan backwards for the earliest end.
    let (mut k, total) = scores
        .into_iter()
        .enumerate()
        .rev()
        .filter(|&(_, s)| s > NONE / 2)
        .max_by_key(|&(_, s)| s)?;
    let mut positions = vec![0; word.len()];
    for j in (1..word.len()).rev() {
        positions[j] = j + k;
        k = from[(j - 1) * width + k];
    }
    positions[0] = k;
    Some((total, positions))
}

/// Where the first letter may land, among the first `width` characters.
fn initial_scores(first: char, title: &[char], width: usize, placing: Placing) -> Vec<i32> {
    let mut scores = vec![NONE; width];
    for (i, score) in scores.iter_mut().enumerate() {
        let bonus = position_bonus(title, i);
        let allowed = !placing.tight || bonus > 0;
        if allowed && same(first, title[i], placing.case_sensitive) {
            let lead = (LEAD * i32::try_from(i).unwrap_or(i32::MAX)).max(LEAD_CAP);
            *score = MATCH + bonus + lead;
        }
    }
    scores
}
