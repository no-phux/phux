//! How long what a person said waits for a computer, and for which one.

use std::time::{Duration, Instant};

use crate::desk::Desk;

/// How long words wait once it is their turn, before they are given up.
const WAIT: Duration = Duration::from_secs(30);

/// The wait of one task or dictation.
#[derive(Debug, Clone, Default)]
pub(super) struct Wait {
    /// When its turn came. What waits behind something else has all its time.
    since: Option<Instant>,
    /// The computer this phone was paired with when it was said, once known.
    paired: Option<String>,
}

/// Why a wait is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Over {
    /// Nothing took the words in time.
    Late,
    /// The person went from that computer to another one.
    Left(String),
}

impl Wait {
    /// It has the whole wait again.
    #[cfg(feature = "line2")]
    pub(super) fn begins(&mut self) {
        self.since = Some(Instant::now());
    }
}

impl Desk {
    /// Look at a wait whose turn it is.
    pub(super) fn wait_over(&self, wait: &mut Wait) -> Option<Over> {
        if let Some(now) = &self.machines.current {
            let was = wait.paired.get_or_insert_with(|| now.clone());
            if was != now {
                return Some(Over::Left(was.clone()));
            }
        }
        let since = wait.since.get_or_insert_with(Instant::now);
        (since.elapsed() > WAIT).then_some(Over::Late)
    }

    /// The words whose turn it is have waited long enough.
    #[cfg(all(test, feature = "line2"))]
    pub(crate) fn words_run_out(&mut self) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let agent = phone.agents.front_mut().map(|agent| &mut agent.wait);
        let words = phone.dictations.front_mut().map(|words| &mut words.wait);
        if let Some(wait) = words.or(agent) {
            wait.since = Instant::now().checked_sub(WAIT + Duration::from_secs(1));
        }
    }

    /// The wait of something that is said now.
    pub(super) fn new_wait(&self) -> Wait {
        Wait {
            since: None,
            paired: self.machines.current.clone(),
        }
    }
}
