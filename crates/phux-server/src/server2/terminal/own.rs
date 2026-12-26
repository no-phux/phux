//! What a program says of itself (OSC 7501, `docs/program-protocol.md`). It
//! knows better than whoever looks at its screen, so while it says something,
//! that is what is told.

use phux_protocol::v2::terminal::Detail;
use phux_resource::creator::{Activity, Progress, Status};
use phux_terminal_api::agent_detect::ProgramStatusRecord;
use tokio::sync::watch;

use super::found::line;
use super::run::Told;

/// Its records, the one that counts first.
#[derive(Debug)]
pub(super) struct Own(watch::Receiver<Vec<ProgramStatusRecord>>);

impl Own {
    pub(super) const fn new(said: watch::Receiver<Vec<ProgramStatusRecord>>) -> Self {
        Self(said)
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

    /// What it says that it does.
    pub(super) fn activity(&self) -> Option<Activity> {
        self.0.borrow().first().map(does)
    }

    /// The status of its block: what was found out, and what it says over that.
    pub(super) fn over(&self, told: &Told) -> Status {
        let status = told.status.clone();
        match self.0.borrow().first() {
            Some(said) => with(status, said, &told.detail),
            None => status,
        }
    }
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
        let detail = Detail {
            agent: Some(app),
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
            id: "main".to_owned(),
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
        let own = Own::new(heard);
        let mut told = Told::default();
        told.status.activity = Activity::Working;
        told.detail.agent = Some("claude".to_owned());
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
        assert_eq!(status.detail.unwrap_or_default()["agent"], "deploy");

        says.send_replace(Vec::new());
        assert_eq!(own.over(&told), told.status);
    }

    #[test]
    fn a_failure_is_told_and_a_frozen_one_says_nothing_else() {
        let (_says, heard) = watch::channel(vec![said("error")]);
        let own = Own::new(heard);
        let mut told = Told::default();
        let status = own.over(&told);
        assert_eq!(status.activity, Activity::Done);
        assert_eq!(status.note.as_deref(), Some("it failed"));
        told.status.note = Some("frozen".to_owned());
        assert_eq!(own.over(&told).note, told.status.note);
    }
}
