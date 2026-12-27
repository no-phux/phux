use std::process::ExitCode;
use std::time::Duration;

use phux_client::wait::{Condition, DEFAULT_IDLE_DWELL, MatchRegex};

use crate::commands::json_err;

/// Row count a bare `--tail` requests; pinned to the attribute literal and
/// the `phux-core` constant by [`tests::bare_tail_matches_the_documented_constant`].
#[cfg(test)]
const BARE_TAIL_ROWS: u32 = phux_core::screen::ROW_WINDOW_DEFAULT;

/// What is waited for: text beats `--idle` (milliseconds); `--until` and
/// `--regex` are exclusive at the parser.
pub(crate) fn condition_for(
    until: Option<String>,
    regex: Option<MatchRegex>,
    idle: Option<u64>,
) -> Condition {
    if let Some(text) = until {
        return Condition::Contains(text);
    }
    if let Some(pattern) = regex {
        return Condition::Matches(pattern);
    }
    Condition::Idle(idle.map_or(DEFAULT_IDLE_DWELL, Duration::from_millis))
}

/// The note when `--output-only` has no shell marks to filter on: fail open
/// rather than hang or refuse.
pub(crate) const NO_MARKS_NOTE: &str = "wait --output-only: this pane reports no OSC-133 shell marks, \
     so no line can be identified as your typed input; matching every line. \
     Enable shell integration, or match on text that appears only in output.";

/// What a wait that timed out never saw, in the caller's own terms.
pub(crate) fn missed(subject: &str, condition: &Condition) -> String {
    match condition {
        Condition::Contains(text) => {
            format!("{subject} never showed {}", crate::output::quoted(text))
        }
        Condition::Matches(pattern) => format!(
            "{subject} never matched {}",
            crate::output::quoted(pattern.as_str())
        ),
        Condition::Idle(dwell) => format!(
            "{subject} was never idle for {}",
            crate::commands::duration::human(u64::try_from(dwell.as_millis()).unwrap_or(u64::MAX))
        ),
    }
}

pub(crate) fn report_result(
    result: &phux_client::wait::WaitResult,
    missed: &str,
    json: bool,
) -> ExitCode {
    use phux_client::wait::WaitOutcome;

    let document = phux_client::wait::WaitDocument::from(result);
    if json && let Ok(s) = serde_json::to_string_pretty(&document) {
        outln!("{s}");
    }
    match result.outcome {
        WaitOutcome::Met => ExitCode::SUCCESS,
        // The screen above is still printed: what the pane shows when the
        // budget ran out is the evidence a caller needs next.
        WaitOutcome::TimedOut => json_err::Refusal::new(
            json_err::codes::TIMED_OUT,
            format!("wait timed out: {missed}"),
            "raise `--timeout`, or read the pane with `phux snapshot` to see why the \
                 condition never held",
            crate::exit_codes::EXIT_WAIT_TIMEOUT,
        )
        .emit(json),
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    /// Parse a `phux wait …` invocation into its variant fields.
    fn parse_wait(argv: &[&str]) -> crate::commands::Command {
        crate::parse_cli(argv)
            .expect("invocation should parse")
            .command
            .expect("a subcommand")
    }

    #[test]
    fn until_takes_precedence_over_idle() {
        assert!(matches!(
            condition_for(Some("DONE".to_owned()), None, Some(750)),
            Condition::Contains(text) if text == "DONE"
        ));
    }

    #[test]
    fn regex_takes_precedence_over_idle() {
        let pattern = "ok$".parse().expect("valid pattern");
        assert!(matches!(
            condition_for(None, Some(pattern), Some(750)),
            Condition::Matches(pattern) if pattern.as_str() == "ok$"
        ));
    }

    #[test]
    fn no_text_condition_settles_on_idle() {
        assert!(matches!(
            condition_for(None, None, Some(750)),
            Condition::Idle(dwell) if dwell == Duration::from_millis(750)
        ));
        assert!(matches!(
            condition_for(None, None, None),
            Condition::Idle(dwell) if dwell == DEFAULT_IDLE_DWELL
        ));
    }

    /// An invalid pattern is rejected by clap's value parser — a usage error
    /// with clap's own exit code 2, raised while parsing argv, so the
    /// process never connects to a server or performs a single poll.
    #[test]
    fn an_invalid_regex_is_a_usage_error_before_any_poll() {
        let err = crate::parse_cli(["phux", "wait", "--regex", "(unclosed", "build"])
            .expect_err("an invalid regex must not parse");
        assert!(
            err.contains("regex") || err.contains("Invalid"),
            "the usage error should name the offending flag, got: {err}"
        );
    }

    /// The two text conditions are alternatives, not a precedence puzzle the
    /// operator has to remember.
    #[test]
    fn until_and_regex_cannot_be_combined() {
        crate::parse_cli(["phux", "wait", "--until", "ok", "--regex", "ok"])
            .expect_err("--until and --regex must conflict");
    }

    #[test]
    fn bare_tail_matches_the_documented_constant() {
        let cmd = parse_wait(["phux", "wait", "--tail"].as_slice());
        let crate::commands::Command::Wait(crate::commands::WaitArgs { tail, .. }) = cmd else {
            panic!("expected the wait variant");
        };
        assert_eq!(tail, Some(BARE_TAIL_ROWS));
        assert_eq!(BARE_TAIL_ROWS, 80, "the flag help spells this literally");
    }

    /// A bare `--tail` before TARGET swallows it (as `--scrollback` always has);
    /// it must be a loud usage error, not a silent misparse.
    #[test]
    fn a_bare_tail_before_target_is_a_loud_usage_error() {
        crate::parse_cli(["phux", "wait", "--tail", "build"])
            .expect_err("`--tail build` reads `build` as N");
        let cmd = parse_wait(["phux", "wait", "--tail", "80", "build"].as_slice());
        let crate::commands::Command::Wait(crate::commands::WaitArgs { tail, session, .. }) = cmd
        else {
            panic!("expected the wait variant");
        };
        assert_eq!(tail, Some(80));
        assert_eq!(session.as_deref(), Some("build"));
    }

    #[test]
    fn tail_zero_means_all_retained_history() {
        let cmd = parse_wait(["phux", "wait", "--tail", "0", "build"].as_slice());
        let crate::commands::Command::Wait(crate::commands::WaitArgs { tail, .. }) = cmd else {
            panic!("expected the wait variant");
        };
        assert_eq!(tail, Some(phux_core::screen::ROW_WINDOW_ALL));
    }
}
