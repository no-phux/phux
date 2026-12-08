//! The one grammar every time-valued flag takes: `DURATION`.
//!
//! A duration is a number with a unit, `750ms`, `30s`, `10m`, `2h` or
//! `30d`, or a run of them (`1h30m`). Fractions are allowed (`1.5s`). A bare
//! number keeps the unit the flag always took, so `--timeout 30` still
//! means thirty seconds and `--interval 500` still means 500 milliseconds:
//! the type parameter names that unit. Bounds are part of the type, so an
//! out-of-range value is a usage error (exit 2) like any other bad flag.

use std::fmt;
use std::marker::PhantomData;
use std::str::FromStr;

/// The unit a bare number is read in.
pub(crate) trait Unit {
    /// One of this unit, in milliseconds.
    const MILLIS: u64;
}

/// A bare number is seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Secs {}
/// A bare number is milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Millis {}
/// A bare number is minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Minutes {}

impl Unit for Secs {
    const MILLIS: u64 = 1_000;
}
impl Unit for Millis {
    const MILLIS: u64 = 1;
}
impl Unit for Minutes {
    const MILLIS: u64 = 60_000;
}

/// One day, in milliseconds.
pub(crate) const DAY_MS: u64 = 86_400_000;
/// One hour, in milliseconds.
pub(crate) const HOUR_MS: u64 = 3_600_000;

/// A `DURATION` flag value: bare numbers in `U`, within `MIN_MS..=MAX_MS`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DurationArg<U = Secs, const MIN_MS: u64 = 0, const MAX_MS: u64 = { u64::MAX }> {
    value: std::time::Duration,
    unit: PhantomData<fn() -> U>,
}

// By hand: the unit marker is never a value, so copying needs no bound on it.
impl<U, const MIN_MS: u64, const MAX_MS: u64> Clone for DurationArg<U, MIN_MS, MAX_MS> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<U, const MIN_MS: u64, const MAX_MS: u64> Copy for DurationArg<U, MIN_MS, MAX_MS> {}

impl<U, const MIN_MS: u64, const MAX_MS: u64> DurationArg<U, MIN_MS, MAX_MS> {
    /// The value as a standard duration.
    pub(crate) const fn get(self) -> std::time::Duration {
        self.value
    }

    /// Whole seconds, rounded down.
    pub(crate) const fn secs(self) -> u64 {
        self.value.as_secs()
    }

    /// Whole seconds, rounded up so a sub-second value never becomes zero.
    pub(crate) const fn secs_ceil(self) -> u64 {
        let whole = self.value.as_secs();
        if self.value.subsec_nanos() == 0 {
            whole
        } else {
            whole.saturating_add(1)
        }
    }

    /// Whole seconds as a signed count, rounded down and saturating.
    pub(crate) fn secs_i64(self) -> i64 {
        i64::try_from(self.value.as_secs()).unwrap_or(i64::MAX)
    }

    /// Whole milliseconds, saturating.
    pub(crate) fn millis(self) -> u64 {
        u64::try_from(self.value.as_millis()).unwrap_or(u64::MAX)
    }
}

impl<U: Unit, const MIN_MS: u64, const MAX_MS: u64> FromStr for DurationArg<U, MIN_MS, MAX_MS> {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let value = parse(text, U::MILLIS).ok_or_else(|| {
            format!(
                "expected a duration such as 30s or 10m, got {}",
                crate::output::quoted(text)
            )
        })?;
        if value < ms(MIN_MS) || (MAX_MS != u64::MAX && value > ms(MAX_MS)) {
            return Err(range_error(MIN_MS, MAX_MS));
        }
        Ok(Self {
            value,
            unit: PhantomData,
        })
    }
}

const fn ms(millis: u64) -> std::time::Duration {
    std::time::Duration::from_millis(millis)
}

fn range_error(min: u64, max: u64) -> String {
    match (min, max) {
        (min, u64::MAX) => format!("must be at least {}", human(min)),
        (0, max) => format!("must be at most {}", human(max)),
        (min, max) => format!("must be between {} and {}", human(min), human(max)),
    }
}

/// `millis` in the largest unit that divides it evenly.
pub(crate) fn human(millis: u64) -> String {
    const UNITS: [(u64, &str); 5] = [
        (DAY_MS, "d"),
        (HOUR_MS, "h"),
        (60_000, "m"),
        (1_000, "s"),
        (1, "ms"),
    ];
    if millis == 0 {
        return "0s".to_owned();
    }
    let (size, suffix) = UNITS
        .iter()
        .find(|(size, _)| millis.is_multiple_of(*size))
        .copied()
        .unwrap_or((1, "ms"));
    format!("{}{suffix}", millis / size)
}

/// A unit suffix, in milliseconds.
fn suffix_millis(suffix: &str) -> Option<u64> {
    Some(match suffix {
        "ms" => 1,
        "s" => 1_000,
        "m" => 60_000,
        "h" => HOUR_MS,
        "d" => DAY_MS,
        _ => return None,
    })
}

/// Parse `text`; a lone bare number is in units of `bare_millis`.
fn parse(text: &str, bare_millis: u64) -> Option<std::time::Duration> {
    let text = text.trim();
    if let Some(number) = number(text) {
        return scaled(number, bare_millis);
    }
    let mut total = std::time::Duration::ZERO;
    let mut rest = text;
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let unit = rest[digits..]
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .map_or(rest.len(), |end| digits + end);
        let value = number(&rest[..digits])?;
        total = total.checked_add(scaled(value, suffix_millis(&rest[digits..unit])?)?)?;
        rest = &rest[unit..];
    }
    (!text.is_empty()).then_some(total)
}

/// A plain non-negative decimal: digits with at most one point inside.
fn number(text: &str) -> Option<f64> {
    let shaped = !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
        && text.bytes().filter(|byte| *byte == b'.').count() <= 1
        && !text.starts_with('.')
        && !text.ends_with('.');
    shaped.then(|| text.parse().ok()).flatten()
}

#[allow(
    clippy::cast_precision_loss,
    reason = "a unit is at most a day of milliseconds, exact in f64"
)]
fn scaled(value: f64, unit_millis: u64) -> Option<std::time::Duration> {
    std::time::Duration::try_from_secs_f64(value * unit_millis as f64 / 1_000.0).ok()
}

impl<U, const MIN_MS: u64, const MAX_MS: u64> fmt::Display for DurationArg<U, MIN_MS, MAX_MS> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&human(self.millis()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(text: &str) -> Result<std::time::Duration, String> {
        text.parse::<DurationArg<Secs>>().map(DurationArg::get)
    }

    #[test]
    fn a_bare_number_keeps_the_flags_legacy_unit() {
        assert_eq!(secs("30"), Ok(ms(30_000)));
        assert_eq!(
            "500".parse::<DurationArg<Millis>>().map(DurationArg::get),
            Ok(ms(500))
        );
        assert_eq!(
            "10".parse::<DurationArg<Minutes>>().map(DurationArg::get),
            Ok(ms(600_000))
        );
        assert_eq!(secs("1.5"), Ok(ms(1_500)));
        assert_eq!(secs("0"), Ok(std::time::Duration::ZERO));
    }

    #[test]
    fn every_suffix_and_compound_parses_whatever_the_unit() {
        for (text, expect) in [
            ("750ms", 750),
            ("30s", 30_000),
            ("10m", 600_000),
            ("2h", 7_200_000),
            ("30d", 30 * DAY_MS),
            ("1h30m", 5_400_000),
            ("1.5s", 1_500),
            (" 2m ", 120_000),
        ] {
            assert_eq!(secs(text), Ok(ms(expect)), "{text}");
            assert_eq!(
                text.parse::<DurationArg<Millis>>().map(DurationArg::get),
                Ok(ms(expect)),
                "{text}"
            );
        }
    }

    #[test]
    fn garbage_and_overflow_say_what_a_duration_looks_like() {
        for text in [
            "", "nonsense", "10x", "-5", "s", "1..5s", ".5s", "5.", "1h 30m", "1e3",
        ] {
            let err = secs(text).unwrap_err();
            assert!(
                err.starts_with("expected a duration such as 30s or 10m"),
                "{text}: {err}"
            );
        }
        let huge = format!("{}d", u64::MAX);
        assert!(secs(&huge).is_err());
        assert!(secs("999999999999999999999999h").is_err());
    }

    #[test]
    fn bounds_refuse_with_the_range_in_duration_words() {
        type Bounded = DurationArg<Secs, 60_000, { 20 * 365 * DAY_MS }>;
        assert!("1m".parse::<Bounded>().is_ok());
        assert_eq!(
            "59".parse::<Bounded>().unwrap_err(),
            "must be between 1m and 7300d"
        );
        assert!("7301d".parse::<Bounded>().is_err());
        assert_eq!(
            "0".parse::<DurationArg<Secs, 1_000>>().unwrap_err(),
            "must be at least 1s"
        );
        assert_eq!(
            "2h".parse::<DurationArg<Secs, 0, HOUR_MS>>().unwrap_err(),
            "must be at most 1h"
        );
    }

    #[test]
    fn whole_seconds_round_as_their_names_say() {
        let half: DurationArg = "1.5s".parse().unwrap();
        assert_eq!(
            (half.secs(), half.secs_ceil(), half.millis()),
            (1, 2, 1_500)
        );
        assert_eq!(half.to_string(), "1500ms");
        let whole: DurationArg = "2h".parse().unwrap();
        assert_eq!(whole.to_string(), "2h");
        assert!("0".parse::<DurationArg>().unwrap().get().is_zero());
    }
}
