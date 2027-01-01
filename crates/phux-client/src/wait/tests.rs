//! Tests of the conditions and the loop.

use phux_core::screen::{CellInfo, CellStyle, SoftWrap};

use super::*;

fn screen(lines: &[&str]) -> ScreenState {
    ScreenState {
        schema_version: phux_core::screen::SCHEMA_VERSION,
        pane: 1,
        cols: 80,
        rows: u16::try_from(lines.len()).unwrap_or(0),
        lines: lines.iter().map(|s| (*s).to_owned()).collect(),
        ..ScreenState::default()
    }
}

fn wrapped(rows: &[&str]) -> ScreenState {
    ScreenState {
        soft_wrap: Some(SoftWrap {
            lines: vec![0],
            scrollback: Vec::new(),
        }),
        ..screen(rows)
    }
}

fn lines(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|s| (*s).to_owned()).collect()
}

/// Run the loop's own predicate once against `screen` under `scope`.
fn met(condition: &Condition, screen: &ScreenState, scope: &MatchScope) -> bool {
    let mut idle = IdleTracker::new(Instant::now());
    condition_met(
        condition,
        &match_lines(screen, scope),
        &mut idle,
        Instant::now(),
    )
}

fn contains(needle: &str) -> Condition {
    Condition::Contains(needle.to_owned())
}

fn regex(pattern: &str) -> Condition {
    Condition::Matches(pattern.parse().expect("test pattern compiles"))
}

const fn tail(n: u32) -> MatchScope {
    MatchScope {
        tail: Some(n),
        output_only: false,
    }
}

const OUTPUT_ONLY: MatchScope = MatchScope {
    tail: None,
    output_only: true,
};

fn mark(row: u16, semantic: SemanticContent) -> CellInfo {
    CellInfo {
        col: 0,
        row,
        semantic: Some(semantic),
        style: CellStyle::default(),
    }
}

/// Text conditions match logical lines: across a soft wrap and the
/// history seam, one line at a time, and verbatim without wrap info.
#[test]
fn text_conditions_match_logical_lines() {
    let plain = screen(&["running 12 tests", "test result: ok. 12 passed"]);
    let wrap = wrapped(&["cargo test: 41 passed, 1 fai", "led, 0 skipped"]);
    let seam = ScreenState {
        scrollback: lines(&["quiet", "BUILD SUCC"]),
        soft_wrap: Some(SoftWrap {
            lines: Vec::new(),
            scrollback: vec![1],
        }),
        ..screen(&["ESSFUL in 4s"])
    };
    let default = MatchScope::default();
    assert!(!wrap.lines.iter().any(|l| l.contains("1 failed")));
    assert!(!plain.has_soft_wrap_info());
    for (condition, s, scope, want) in [
        (contains("12 passed"), &plain, default, true),
        (contains("MISSING"), &plain, default, false),
        (contains("tests test result"), &plain, default, false),
        (contains("1 failed"), &wrap, default, true),
        (contains("BUILD SUCCESSFUL"), &seam, tail(0), true),
        (
            regex(r"^test result: ok\. \d+ passed$"),
            &plain,
            default,
            true,
        ),
        (regex(r"tests\s*test result"), &plain, default, false),
        (regex(r"passed, \d+ failed"), &wrap, default, true),
    ] {
        assert_eq!(met(&condition, s, &scope), want, "{condition:?}");
    }
}

/// The command-echo footgun: waiting for text that also appears in the
/// typed command matches its own echo instantly without the filter.
#[test]
fn output_only_skips_the_echoed_command() {
    let s = ScreenState {
        cells: Some(vec![
            mark(0, SemanticContent::Prompt),
            mark(0, SemanticContent::Input),
        ]),
        ..screen(&["$ cargo test | grep 'test result: ok'", "running 12 tests"])
    };
    assert!(met(
        &contains("test result: ok"),
        &s,
        &MatchScope::default()
    ));
    assert!(!met(&contains("test result: ok"), &s, &OUTPUT_ONLY));
    assert!(met(&contains("running 12 tests"), &s, &OUTPUT_ONLY));

    // A wrapped command is input across its whole logical line.
    let long = ScreenState {
        cells: Some(vec![mark(0, SemanticContent::Input)]),
        ..wrapped(&["$ cargo test 2>&1 | tee log # test re", "sult: ok"])
    };
    assert!(!met(&contains("test result: ok"), &long, &OUTPUT_ONLY));

    // Prompt-marked text is not input.
    let prompt = ScreenState {
        cells: Some(vec![mark(1, SemanticContent::Prompt)]),
        ..screen(&["done", "user@host ~/src $"])
    };
    assert!(met(&contains("user@host"), &prompt, &OUTPUT_ONLY));
}

/// Without OSC-133 marks the filter fails open, and the caller can tell.
#[test]
fn output_only_without_semantic_marks_filters_nothing() {
    let s = ScreenState {
        cells: Some(vec![CellInfo {
            col: 0,
            row: 0,
            semantic: None,
            style: CellStyle::default(),
        }]),
        ..screen(&["$ cargo test", "running"])
    };
    assert!(!has_semantic_marks(&s));
    assert!(!has_semantic_marks(&screen(&["$ cargo test"])));
    assert!(met(&contains("cargo test"), &s, &OUTPUT_ONLY));
    let marked = ScreenState {
        cells: Some(vec![mark(0, SemanticContent::Input)]),
        ..screen(&["$ cargo test"])
    };
    assert!(has_semantic_marks(&marked));
}

#[test]
fn tail_scopes_the_search_to_the_last_n_logical_lines() {
    let s = ScreenState {
        scrollback: lines(&["MARKER far above", "noise"]),
        ..screen(&["still noise", "tail line"])
    };
    assert!(met(&contains("MARKER"), &s, &tail(0)));
    assert!(!met(&contains("MARKER"), &s, &tail(2)));
    assert_eq!(
        match_lines(&s, &tail(2)),
        lines(&["still noise", "tail line"])
    );
    // Logical lines, not painted rows.
    let wrap = wrapped(&["BUILD SUCC", "ESSFUL", "next"]);
    assert_eq!(
        match_lines(&wrap, &tail(2)),
        lines(&["BUILD SUCCESSFUL", "next"])
    );
}

/// Blank rows under the cursor do not count toward a window, and the
/// default projection is untrimmed.
#[test]
fn tail_does_not_count_the_blank_rows_under_the_cursor() {
    let s = screen(&["MARKER here", "$", "", "", ""]);
    assert_eq!(match_lines(&s, &tail(2)), lines(&["MARKER here", "$"]));
    assert_eq!(match_lines(&s, &MatchScope::default()).len(), s.lines.len());
}

/// The window applies before the input filter, and the mask survives
/// both the trimmed end and the windowed front.
#[test]
fn tail_and_output_only_compose_on_the_same_window() {
    let both = MatchScope {
        tail: Some(2),
        output_only: true,
    };
    let s = ScreenState {
        cells: Some(vec![mark(1, SemanticContent::Input)]),
        ..screen(&["older output", "$ echo MARKER", "fresh output"])
    };
    assert_eq!(match_lines(&s, &both), lines(&["fresh output"]));
    let padded = ScreenState {
        cells: Some(vec![mark(2, SemanticContent::Input)]),
        ..screen(&["oldest", "output line", "$ echo MARKER", "", ""])
    };
    assert_eq!(match_lines(&padded, &both), lines(&["output line"]));
}

#[test]
fn effective_interval_clamps_idle_polling() {
    let ms = Duration::from_millis;
    for (condition, requested, want) in [
        (regex("x"), DEFAULT_POLL_INTERVAL, DEFAULT_POLL_INTERVAL),
        (contains("x"), DEFAULT_POLL_INTERVAL, DEFAULT_POLL_INTERVAL),
        (
            Condition::Idle(ms(40)),
            DEFAULT_POLL_INTERVAL,
            MIN_POLL_INTERVAL,
        ),
        (Condition::Idle(ms(400)), DEFAULT_POLL_INTERVAL, ms(100)),
        (
            Condition::Idle(ms(10_000)),
            DEFAULT_POLL_INTERVAL,
            DEFAULT_POLL_INTERVAL,
        ),
        // A ceiling below the floor must not panic; the cap wins.
        (Condition::Idle(ms(400)), ms(10), ms(10)),
    ] {
        assert_eq!(
            effective_interval(&condition, requested),
            want,
            "{condition:?}"
        );
    }
}

#[test]
fn idle_settles_only_after_an_unchanged_dwell() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    let dwell = ms(100);
    let mut idle = IdleTracker::new(t0);
    // The first read only records a baseline, however late.
    assert!(!idle.observe(&lines(&["a"]), t0 + ms(10_000), dwell));
    assert!(!idle.observe(&lines(&["a"]), t0 + ms(10_060), dwell));
    assert!(idle.observe(&lines(&["a"]), t0 + ms(10_160), dwell));
    // Any change restarts the clock.
    assert!(!idle.observe(&lines(&["b"]), t0 + ms(10_500), dwell));
    assert!(!idle.observe(&lines(&["b"]), t0 + ms(10_560), dwell));
    assert!(idle.observe(&lines(&["b"]), t0 + ms(10_610), dwell));
}
