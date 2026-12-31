//! What a program says of itself (OSC 7501, `docs/program-protocol.md`). It
//! knows better than whoever looks at its screen, so while it says something,
//! that is what is told.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use phux_agent_rules::explain::resolve_kind;
use phux_protocol::v2::terminal::{Detail, Occupant};
use phux_resource::creator::{Activity, Progress, Status};
use phux_terminal_api::agent_detect::ProgramStatusRecord;
use tokio::sync::watch;

use super::found::line;
use super::run::Told;

/// Its records, the one that counts first, and whether its agent has a session.
#[derive(Debug)]
pub(super) struct Own(watch::Receiver<Vec<ProgramStatusRecord>>, Arc<AtomicBool>);

impl Own {
    pub(super) const fn new(
        said: watch::Receiver<Vec<ProgramStatusRecord>>,
        session: Arc<AtomicBool>,
    ) -> Self {
        Self(said, session)
    }

    /// Until it says something else.
    pub(super) async fn next(&mut self) {
        if self.0.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// What it says that it is.
    pub(super) fn name(&self) -> Option<String> {
        self.0.borrow().first()?.app.as_deref().and_then(line)
    }

    /// What it says that it does, while it is there.
    pub(super) fn activity(&self, found: &Detail) -> Option<Activity> {
        let said = self.0.borrow();
        said.first().filter(|said| !is_over(said, found)).map(does)
    }

    /// The status of its block: what was found out, and what it says over that.
    pub(super) fn over(&self, told: &Told) -> Status {
        let status = told.status.clone();
        let is_told = |said: &&ProgramStatusRecord| self.is_told(said);
        match self.0.borrow().iter().find(is_told) {
            Some(said) if !is_over(said, &told.detail) => with(status, said, &told.detail),
            _ => status,
        }
    }

    /// A session says what goes on in the conversation that a person sees. What
    /// the program says of the others then counts only if one needs somebody.
    fn is_told(&self, said: &ProgramStatusRecord) -> bool {
        let is_of_another = !said.id.is_empty() && said.state != "blocked";
        !(is_of_another && self.1.load(Ordering::Relaxed))
    }
}

/// At the shell's prompt nothing works or waits any more: the program ended
/// without a word, and this shell marks no prompt (OSC 133 `A`).
fn is_over(said: &ProgramStatusRecord, found: &Detail) -> bool {
    let at_prompt = |here: &Occupant| here.is_pane_shell && !here.line_mode;
    matches!(said.state, "working" | "blocked") && found.occupant.as_ref().is_some_and(at_prompt)
}

fn does(said: &ProgramStatusRecord) -> Activity {
    match said.state {
        "idle" => Activity::Idle,
        "working" => Activity::Working,
        "blocked" => Activity::NeedsYou,
        _ => Activity::Done,
    }
}

fn with(mut status: Status, said: &ProgramStatusRecord, found: &Detail) -> Status {
    status.activity = does(said);
    status.progress = said.progress.map(|percent| Progress {
        done: percent.into(),
        total: Some(100),
    });
    // That it is frozen counts more: then it does nothing of this.
    if status.note.is_none() {
        let mut words = [&said.msg, &said.title].into_iter().flatten();
        let failed = (said.state == "error").then(|| "it failed".to_owned());
        status.note = words.find_map(|text| line(text)).or(failed);
    }
    if let Some(app) = said.app.as_deref().and_then(line) {
        // The detector's word for it, so that it is one kind whoever tells.
        let kind = resolve_kind(&app).unwrap_or_else(|| app.clone());
        let detail = Detail {
            agent: Some(app),
            agent_kind: Some(kind),
            ..found.clone()
        };
        status.detail = serde_json::to_value(detail).ok();
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(state: &'static str) -> ProgramStatusRecord {
        ProgramStatusRecord {
            id: String::new(),
            state,
            kind: None,
            progress: None,
            app: None,
            title: None,
            msg: None,
        }
    }

    #[test]
    fn its_own_word_is_told_while_it_has_one() {
        let (says, heard) = watch::channel(Vec::new());
        let own = Own::new(heard, Arc::default());
        let mut told = Told::default();
        told.status.activity = Activity::Working;
        told.detail.agent = Some("claude".to_owned());
        told.detail.agent_kind = Some("claude".to_owned());
        assert_eq!(own.over(&told), told.status);

        let mut asks = said("blocked");
        asks.app = Some("deploy".to_owned());
        asks.msg = Some("push to\nall?".to_owned());
        asks.progress = Some(40);
        says.send_replace(vec![asks, said("working")]);
        let status = own.over(&told);
        assert_eq!(status.activity, Activity::NeedsYou);
        assert_eq!(status.note.as_deref(), Some("push toall?"));
        let progress = status.progress.map(|at| (at.done, at.total));
        assert_eq!(progress, Some((40, Some(100))));
        let detail = status.detail.unwrap_or_default();
        assert_eq!(detail["agent"], "deploy");
        assert_eq!(detail["agent_kind"], "deploy", "not the one found before");

        says.send_replace(Vec::new());
        assert_eq!(own.over(&told), told.status);
    }

    #[test]
    fn its_kind_is_the_word_that_the_detector_has_for_it() {
        let mut works = said("working");
        works.app = Some("claude-code".to_owned());
        let (_says, heard) = watch::channel(vec![works]);
        let status = Own::new(heard, Arc::default()).over(&Told::default());
        let detail = status.detail.unwrap_or_default();
        assert_eq!(detail["agent"], "claude-code");
        assert_eq!(detail["agent_kind"], "claude");
    }

    #[test]
    fn a_program_that_is_gone_no_longer_asks() {
        let (says, heard) = watch::channel(vec![said("blocked")]);
        let own = Own::new(heard, Arc::default());
        let mut told = Told::default();
        told.detail.occupant = Some(Occupant {
            is_pane_shell: true,
            ..Occupant::default()
        });
        assert_eq!(own.over(&told).activity, Activity::Unknown);
        assert_eq!(own.activity(&told.detail), None);
        says.send_replace(vec![said("done")]);
        assert_eq!(own.over(&told).activity, Activity::Done);
        // The shell runs a function that reads an answer.
        says.send_replace(vec![said("blocked")]);
        told.detail.occupant.get_or_insert_default().line_mode = true;
        assert_eq!(own.over(&told).activity, Activity::NeedsYou);
    }

    #[test]
    fn a_session_counts_more_than_what_is_said_of_another_conversation() {
        let of_another = |state| ProgramStatusRecord {
            id: "s0".to_owned(),
            ..said(state)
        };
        let (says, heard) = watch::channel(vec![of_another("done"), said("working")]);
        let session = Arc::new(AtomicBool::new(false));
        let own = Own::new(heard, session.clone());
        let told = Told::default();
        assert_eq!(own.over(&told).activity, Activity::Done);
        session.store(true, Ordering::Relaxed);
        assert_eq!(own.over(&told).activity, Activity::Working);
        says.send_replace(vec![of_another("blocked"), said("working")]);
        assert_eq!(own.over(&told).activity, Activity::NeedsYou);
        says.send_replace(vec![of_another("done")]);
        assert_eq!(own.over(&told), told.status);
    }

    #[test]
    fn a_failure_is_told_and_a_frozen_one_says_nothing_else() {
        let (_says, heard) = watch::channel(vec![said("error")]);
        let own = Own::new(heard, Arc::default());
        let mut told = Told::default();
        let status = own.over(&told);
        assert_eq!(status.activity, Activity::Done);
        assert_eq!(status.note.as_deref(), Some("it failed"));
        told.status.note = Some("frozen".to_owned());
        assert_eq!(own.over(&told).note, told.status.note);
    }
}
