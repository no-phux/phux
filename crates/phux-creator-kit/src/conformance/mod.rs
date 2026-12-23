//! The same checks for every creator.
//!
//! ```ignore
//! let verdict = conformance::check(Clock::Real, MySubject::new);
//! assert_eq!(verdict.failures(), []);
//! assert_eq!(verdict.skipped(), ["serves_a_picture_of_its_stream"]);
//! ```
//!
//! Assert what was skipped too: a check that can't run proves nothing.

mod asking;
mod bench;
mod life;
mod returning;
mod rig;
mod using;

use std::fmt;
use std::time::Duration;

use crate::core::Core;
use crate::host::Host;
use crate::subject::Subject;
use bench::{Bench, Checked};

/// What one check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// It passed.
    Passed,
    /// It does not apply, and why.
    Skipped(String),
    /// It failed, and how.
    Failed(String),
}

/// What every check found, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict(pub Vec<(&'static str, Found)>);

impl Verdict {
    /// Each check that failed, and how.
    #[must_use]
    pub fn failures(&self) -> Vec<String> {
        let failed = self.0.iter().filter_map(|(name, found)| match found {
            Found::Failed(why) => Some(format!("{name}: {why}")),
            _ => None,
        });
        failed.collect()
    }

    /// The names of the checks that did not apply.
    #[must_use]
    pub fn skipped(&self) -> Vec<&'static str> {
        let skipped = self.0.iter();
        skipped
            .filter(|(_, found)| matches!(found, Found::Skipped(_)))
            .map(|(name, _)| *name)
            .collect()
    }

    /// Whether the check `name` failed.
    #[must_use]
    pub fn failed(&self, name: &str) -> bool {
        let mut all = self.0.iter();
        all.any(|(check, found)| *check == name && matches!(found, Found::Failed(_)))
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, found) in &self.0 {
            writeln!(f, "{name}: {found:?}")?;
        }
        Ok(())
    }
}

/// How time passes during the checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    /// It stands still while anyone is working and jumps when all wait. For
    /// creators that live in this process.
    Paused,
    /// As usual. For creators with a process or a thread of their own.
    Real,
}

/// Run every check on the kit's own host, each against a new creator from
/// `make`.
#[must_use]
pub fn check<S: Subject>(clock: Clock, make: impl Fn() -> S) -> Verdict {
    check_on(clock, Host::new, make)
}

/// Run every check, each on a new core and against a new creator. It is how
/// a real server shows that it keeps its side.
#[must_use]
pub fn check_on<S: Subject, C: Core>(
    clock: Clock,
    core: impl Fn() -> C,
    make: impl Fn() -> S,
) -> Verdict {
    let mut found = Vec::new();
    macro_rules! checks {
        ($($group:ident::$name:ident),* $(,)?) => {
            $(found.push((stringify!($name), one(clock, &core, &make, async |bench: &Bench<S, C>| {
                $group::$name(bench).await
            })));)*
        };
    }
    checks! {
        life::registers_the_same_way_twice,
        life::starts_once_however_often_it_is_asked,
        life::starts_once_across_a_cut,
        life::says_why_it_can_not_start,
        life::reviews_without_starting,
        life::stops_when_asked_and_ends_once,
        life::stops_at_once_when_told_to,
        life::saves_what_a_later_run_can_start_from,
        life::says_again_how_a_run_ended,
        life::heeds_only_its_own_registration_and_run,
        life::answers_for_what_was_closed_while_it_was_away,
        life::stops_what_was_stopped_while_it_was_away,
        using::answers_every_read_and_changes_nothing,
        using::loses_no_record,
        using::does_a_repeated_call_once,
        using::answers_a_method_it_does_not_have,
        using::refuses_a_stranger_core_let_through,
        using::believes_no_name_without_evidence,
        using::takes_input_in_order,
        using::takes_a_size_and_goes_on,
        using::serves_a_picture_of_its_stream,
        using::keeps_to_its_credit,
        asking::takes_one_answer_and_no_second,
        asking::asks_again_after_it_comes_back,
        returning::comes_back_to_the_same_blocks,
        returning::repeats_no_record_after_it_comes_back,
        returning::leaves_alone_what_was_closed_here,
        returning::takes_over_from_itself,
        returning::stays_away_once_it_was_replaced,
        returning::returns_from_a_cut_after_any_message,
        returning::leaves_no_name_when_it_goes_private,
        returning::goes_on_beside_a_newer_host,
    }
    Verdict(found)
}

/// No check may hang, whatever a creator or a core does.
const LONGEST: Duration = Duration::from_secs(60);

/// Run one check on its own runtime. Whatever the creator said that it may
/// not say fails it, whatever else it found.
fn one<S: Subject, C: Core>(
    clock: Clock,
    core: &impl Fn() -> C,
    make: &impl Fn() -> S,
    check: impl AsyncFnOnce(&Bench<S, C>) -> Checked,
) -> Found {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(clock == Clock::Paused)
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => return Found::Failed(error.to_string()),
    };
    let local = tokio::task::LocalSet::new();
    runtime.block_on(local.run_until(async {
        let bench = Bench::new(core(), make());
        let checked = tokio::time::timeout(LONGEST, check(&bench)).await;
        let result = checked.unwrap_or_else(|_| {
            let why = format!("the check itself took over {} s", LONGEST.as_secs());
            Err(Stopped::Failed(why))
        });
        bench.host.settle().await;
        let faults = bench.host.tap.faults();
        match result {
            Err(Stopped::Failed(why)) if faults.is_empty() => Found::Failed(why),
            Err(Stopped::Failed(why)) => {
                Found::Failed(format!("{why}; it also: {}", faults.join("; ")))
            }
            _ if !faults.is_empty() => Found::Failed(faults.join("; ")),
            Err(Stopped::Skipped(why)) => Found::Skipped(why),
            Ok(()) => Found::Passed,
        }
    }))
}

/// Why a check stopped before its end.
#[derive(Debug)]
enum Stopped {
    /// It does not apply.
    Skipped(String),
    /// The creator failed it.
    Failed(String),
}

impl From<String> for Stopped {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}
