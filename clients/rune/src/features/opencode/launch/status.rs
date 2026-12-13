//! The factual states of an in-app launch, in the person's words.

/// The factual state of the window's in-app launch, in the person's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Checking,
    Starting,
    NoSession,
    NoCwd,
    Unavailable,
    Refused,
    Cancelled,
    Unknown,
    NoAnswer,
    Disabled,
    Elsewhere,
    Off,
}

/// One line per variant, in declaration order: a table, not a branch chain.
const WORDS: [&str; 12] = [
    "Checking OpenCode…",
    "Starting OpenCode…",
    "Select one of this computer's sessions to start OpenCode.",
    "Open a terminal on this computer first: OpenCode starts in its folder.",
    "OpenCode isn't available on this computer.",
    "OpenCode didn't start. Check that it is installed and signed in.",
    "OpenCode didn't start: the window changed connections.",
    "OpenCode may have started. Check Sessions before trying again.",
    "OpenCode didn't answer the check. Try again.",
    "OpenCode timeline is off, so nothing started.",
    "OpenCode started. Open it from Sessions.",
    "OpenCode started, but OpenCode timeline is off.",
];

impl Status {
    pub(crate) const fn words(self) -> &'static str {
        WORDS[self as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table's place for each state, spelled out: a reorder or a new
    /// variant without its line would otherwise silently shift every word.
    #[test]
    fn every_state_reads_its_own_factual_line() {
        for (status, words) in [
            (Status::Checking, "Checking OpenCode…"),
            (Status::Starting, "Starting OpenCode…"),
            (
                Status::NoSession,
                "Select one of this computer's sessions to start OpenCode.",
            ),
            (
                Status::NoCwd,
                "Open a terminal on this computer first: OpenCode starts in its folder.",
            ),
            (
                Status::Unavailable,
                "OpenCode isn't available on this computer.",
            ),
            (
                Status::Refused,
                "OpenCode didn't start. Check that it is installed and signed in.",
            ),
            (
                Status::Cancelled,
                "OpenCode didn't start: the window changed connections.",
            ),
            (
                Status::Unknown,
                "OpenCode may have started. Check Sessions before trying again.",
            ),
            (
                Status::NoAnswer,
                "OpenCode didn't answer the check. Try again.",
            ),
            (
                Status::Disabled,
                "OpenCode timeline is off, so nothing started.",
            ),
            (
                Status::Elsewhere,
                "OpenCode started. Open it from Sessions.",
            ),
            (
                Status::Off,
                "OpenCode started, but OpenCode timeline is off.",
            ),
        ] {
            assert_eq!(status.words(), words, "{status:?}");
        }
    }
}
