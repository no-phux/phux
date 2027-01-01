//! A mission and its tasks, as they are kept: values of the session, so they
//! are there after a restart, and who may see the session sees them.

use std::fmt::Write as _;

use phux_client::blocks::LinkError;
use phux_core::PrincipalId;
use phux_core::block::Open;
use phux_protocol::v2 as wire;
use phux_protocol::v2::DataAt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::super::{EXIT_FAILURE, Refusal, Server, codes};
use phux_resource::now_unix_ms;

/// The key of the goal. A task's is this, a slash and its number.
pub(super) const KEY: &str = "mission";
/// What stands for a goal that a later phux wrote otherwise.
const UNREAD_GOAL: &str = "a goal that this phux can't read";
/// Of what was said of a task, this many of the newest are kept.
const SAID: usize = 50;
/// The most bytes the server keeps of one value.
const MOST: usize = 64 * 1024;

/// What all of it is for.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Goal {
    pub(super) goal: String,
    /// What a later phux wrote.
    #[serde(flatten)]
    more: Map<String, Value>,
}

/// See the [module](self). What its block does is not here: that is read from
/// the block.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Task {
    pub(super) title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) brief: String,
    /// The block that does it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) block: Option<wire::BlockRef>,
    /// The block that `phux mission start` opened for it last. It stays when its
    /// agent ends, until the next start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) opened: Option<wire::BlockRef>,
    /// The person who does it, in no block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) taken: Option<Taken>,
    /// A block was asked for and is not known yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) starting: Option<Starting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) said: Vec<Said>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) done: Option<Finished>,
    /// When it was taken off the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) dropped: Option<u64>,
    /// What it was called in phux 1.x, so that it is brought once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) old: Option<String>,
    /// What a later phux wrote.
    #[serde(flatten)]
    pub(super) more: Map<String, Value>,
}

/// Written before the block is asked for, so that asking again after a lost
/// answer finds the same block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Starting {
    pub(super) operation: wire::OperationId,
    pub(super) at: u64,
}

/// A person said that they do it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Taken {
    pub(super) at: u64,
    #[serde(flatten)]
    pub(super) by: Person,
}

/// A person, as the server knew them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Person {
    #[serde(rename = "by")]
    pub(super) name: String,
    pub(super) principal: Open<PrincipalId>,
}

/// One line about a task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Said {
    /// Milliseconds since 1970, as all times here.
    pub(super) at: u64,
    /// The block it was typed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) by: Option<String>,
    pub(super) text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Finished {
    pub(super) at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) note: Option<String>,
    /// The block it was typed in, or the name of the person who typed it
    /// elsewhere or pressed it on the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) by: Option<String>,
    /// That person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) principal: Option<Open<PrincipalId>>,
    /// Absent: somebody said so, and nothing was run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) proof: Option<Proof>,
}

/// A check that phux ran itself and that passed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Proof {
    pub(super) command: Vec<String>,
    pub(super) ms: u64,
    pub(super) folder: String,
    /// The commit that was checked out. Absent outside of Git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) commit: Option<String>,
    /// Whether the files were those of that commit, before and after.
    #[serde(default)]
    pub(super) clean: bool,
}

impl Task {
    pub(super) const fn is_open(&self) -> bool {
        self.done.is_none() && self.dropped.is_none()
    }

    pub(super) fn say(&mut self, by: Option<String>, text: impl Into<String>) {
        let text = text.into();
        let at = now_unix_ms();
        self.said.push(Said { at, by, text });
        let over = self.said.len().saturating_sub(SAID);
        self.said.drain(..over);
    }
}

impl Finished {
    /// `just lint: ok in 40s at 0c5c850, by @7`, or `not checked, says @7`.
    pub(super) fn words(&self) -> String {
        self.said_by(self.by.as_deref())
    }

    /// The same, with these words for who it was, or without any.
    pub(super) fn said_by(&self, by: Option<&str>) -> String {
        let mut words = self.proof.as_ref().map_or_else(
            || "not checked".to_owned(),
            |proof| {
                let command = phux_core::escape_command(&proof.command);
                let mut words = format!("{command}: ok in {}", super::board::span(proof.ms));
                if let Some(commit) = &proof.commit {
                    let short = commit.get(..9).unwrap_or(commit);
                    let _ = write!(words, " at {short}");
                }
                if proof.commit.is_some() && !proof.clean {
                    words.push_str(" with changes");
                }
                words
            },
        );
        if let Some(by) = by {
            let said = if self.proof.is_some() {
                ", by"
            } else {
                ", says"
            };
            let _ = write!(words, "{said} {by}");
        }
        if let Some(note) = &self.note {
            let _ = write!(words, "; {note}");
        }
        words
    }
}

/// The mission of one session.
#[derive(Debug, Clone)]
pub(super) struct Mission {
    pub(super) at: wire::SessionKey,
    pub(super) session: String,
    pub(super) goal: String,
    /// By their numbers.
    pub(super) tasks: Vec<(u32, Task)>,
    /// Tasks that this phux can't read, as a later one may write them.
    pub(super) unread: Vec<u32>,
}

impl Mission {
    /// The number of the next task. All count on from the last one, so who
    /// gets it has seen every task there is.
    fn next(&self) -> u32 {
        let read = self.tasks.iter().map(|(number, _)| *number);
        let last = read.chain(self.unread.iter().copied()).max();
        last.unwrap_or(0) + 1
    }
}

fn key_of(task: u32) -> String {
    format!("{KEY}/{task}")
}

fn number_of(key: &str) -> Option<u32> {
    key.strip_prefix(KEY)?.strip_prefix('/')?.parse().ok()
}

/// Whether somebody else wrote it since it was read.
fn is_stale(why: &LinkError) -> bool {
    matches!(why, LinkError::Refused(no)
        if no.refusal.as_ref().is_some_and(|why| why.reason == "changed"))
}

fn cannot_read(what: &str, why: &serde_json::Error) -> Refusal {
    let message = format!("{what} is not as this phux writes it: {why}");
    let remedy = "`phux update` gets the newest phux";
    Refusal::new(codes::MISSION_STORE, message, remedy, EXIT_FAILURE)
}

pub(super) fn no_task(task: u32) -> Refusal {
    let message = format!("this mission has no task {task}");
    let remedy = "`phux mission` lists them";
    Refusal::new(codes::MISSION_NOT_FOUND, message, remedy, EXIT_FAILURE)
}

impl Server {
    /// The mission of a session, if it has one.
    pub(super) async fn mission_at(
        &mut self,
        at: wire::SessionKey,
        session: &str,
    ) -> Result<Option<Mission>, Refusal> {
        let rows = self.link.data_read(DataAt::Session(at), KEY, true).await?;
        let mut goal = None;
        let (mut tasks, mut unread) = (Vec::new(), Vec::new());
        for row in rows {
            let Some(value) = row.value else { continue };
            if row.key == KEY {
                let read = serde_json::from_slice(&value).map(|read: Goal| read.goal);
                goal = Some(read.unwrap_or_else(|_| UNREAD_GOAL.to_owned()));
            } else if let Some(number) = number_of(&row.key) {
                match serde_json::from_slice(&value) {
                    Ok(task) => tasks.push((number, task)),
                    Err(_) => unread.push(number),
                }
            }
        }
        tasks.sort_by_key(|(number, _)| *number);
        Ok(goal.map(|goal| Mission {
            at,
            session: session.to_owned(),
            goal,
            tasks,
            unread,
        }))
    }

    pub(super) async fn set_goal(
        &mut self,
        at: wire::SessionKey,
        goal: &str,
    ) -> Result<(), Refusal> {
        let at = DataAt::Session(at);
        let rows = self.link.data_read(at, KEY, false).await?;
        let kept = rows.into_iter().next().and_then(|row| row.value);
        let mut value = match kept {
            Some(kept) => {
                serde_json::from_slice(&kept).map_err(|why| cannot_read("the goal", &why))?
            }
            None => Goal::default(),
        };
        goal.clone_into(&mut value.goal);
        let value = json(&value)?;
        Ok(self.link.data_write(at, KEY, Some(&value), None).await?)
    }

    /// Keep a new task, under the first number that is free.
    pub(super) async fn add_task(
        &mut self,
        mission: &Mission,
        task: &Task,
    ) -> Result<u32, Refusal> {
        let mut number = mission.next();
        // Somebody may add one at the same time.
        while !self.is_added(mission.at, number, task).await? {
            number += 1;
        }
        Ok(number)
    }

    /// Bring a task of phux 1.x, unless it is there. Another import at the same
    /// time wants the same number, so one of the two looks again.
    pub(super) async fn bring_task(
        &mut self,
        mission: &mut Mission,
        task: &Task,
    ) -> Result<bool, Refusal> {
        loop {
            if mission.tasks.iter().any(|(_, one)| one.old == task.old) {
                return Ok(false);
            }
            let number = mission.next();
            if self.is_added(mission.at, number, task).await? {
                mission.tasks.push((number, task.clone()));
                return Ok(true);
            }
            let again = self.mission_at(mission.at, &mission.session).await?;
            *mission = again.ok_or_else(|| no_task(number))?;
        }
    }

    /// Keep it under this number. False when there is one of that number.
    async fn is_added(
        &mut self,
        at: wire::SessionKey,
        number: u32,
        task: &Task,
    ) -> Result<bool, Refusal> {
        let (at, key, value) = (DataAt::Session(at), key_of(number), json(task)?);
        let write = self.link.data_write(at, &key, Some(&value), Some(0));
        match write.await {
            Ok(()) => Ok(true),
            Err(why) if is_stale(&why) => Ok(false),
            Err(why) => Err(why.into()),
        }
    }

    /// Change a task. `change` may be called again with what somebody else
    /// wrote meanwhile, and may refuse.
    pub(super) async fn change_task(
        &mut self,
        at: wire::SessionKey,
        number: u32,
        mut change: impl FnMut(&mut Task) -> Result<(), Refusal>,
    ) -> Result<Task, Refusal> {
        let key = key_of(number);
        loop {
            let rows = self
                .link
                .data_read(DataAt::Session(at), &key, false)
                .await?;
            let row = rows.into_iter().next().ok_or_else(|| no_task(number))?;
            let value = row.value.unwrap_or_default();
            let task = serde_json::from_slice(&value);
            let mut task = task.map_err(|why| cannot_read(&format!("task {number}"), &why))?;
            change(&mut task)?;
            let value = fitting(&mut task)?;
            let at = DataAt::Session(at);
            let write = self.link.data_write(at, &key, Some(&value), row.revision);
            match write.await {
                Ok(()) => return Ok(task),
                Err(why) if is_stale(&why) => {}
                Err(why) => return Err(why.into()),
            }
        }
    }
}

/// As it is kept. The oldest lines go when it is too large for one value, so
/// that a task of many words can still be done.
fn fitting(task: &mut Task) -> Result<Vec<u8>, Refusal> {
    loop {
        let value = json(task)?;
        if value.len() <= MOST || task.said.is_empty() {
            return Ok(value);
        }
        task.said.remove(0);
    }
}

fn json(value: &impl Serialize) -> Result<Vec<u8>, Refusal> {
    Ok(serde_json::to_vec(value).map_err(|why| LinkError::Nonsense(why.to_string()))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_later_phux_wrote_stays() -> serde_json::Result<()> {
        let written = r#"{"title":"a","due":"friday"}"#;
        let task: Task = serde_json::from_str(written)?;
        let again = serde_json::to_value(&task)?;
        assert_eq!(again["due"], "friday");
        Ok(())
    }

    #[test]
    fn the_newest_lines_are_kept() {
        let mut task = Task::default();
        for n in 0..=SAID {
            task.say(None, n.to_string());
        }
        assert_eq!(task.said.len(), SAID);
        assert_eq!(task.said[0].text, "1");
    }

    /// Many long lines do not keep a task from being done.
    #[test]
    fn a_full_task_drops_its_oldest_lines() {
        let mut task = Task::default();
        for n in 0..SAID {
            task.say(None, format!("{n} {}", "a".repeat(1990)));
        }
        let kept = fitting(&mut task).map(|value| value.len());
        assert!(kept.is_ok_and(|size| size <= MOST));
        let last = task.said.last().map(|said| said.text.starts_with("49 "));
        assert_eq!(last, Some(true));
    }

    #[test]
    fn a_key_is_that_of_a_task_or_of_nothing() {
        assert_eq!(number_of("mission/12"), Some(12));
        assert_eq!(number_of("mission"), None);
        assert_eq!(number_of("missions/1"), None);
    }

    #[test]
    fn a_proof_says_what_it_was_made_on() {
        let mut proof = Proof {
            command: vec!["just".into(), "lint".into()],
            ms: 40_000,
            folder: "/a".into(),
            commit: Some("0c5c850a812345".into()),
            clean: true,
        };
        let words = |proof: &Proof| {
            let proof = Some(proof.clone());
            let (at, note, by) = (0, None, Some("@7".to_owned()));
            Finished {
                at,
                note,
                by,
                principal: None,
                proof,
            }
            .words()
        };
        assert_eq!(words(&proof), "just lint: ok in 40s at 0c5c850a8, by @7");
        proof.clean = false;
        assert!(words(&proof).ends_with("with changes, by @7"));
    }
}
