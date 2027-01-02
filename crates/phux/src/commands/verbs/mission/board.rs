//! The board: each task with what its block does at this moment.

use std::collections::BTreeMap;

use anstyle::{AnsiColor, Style};
use phux_client::blocks::{BlockRow, LinkError, row, same};
use phux_client_core::blocks::{self as cards, card};
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_resource::now_unix_ms;
use serde_json::{Value, json};

use super::super::{Refusal, Server};
use super::auto::{Look, Seen};
use super::record::{Mission, Task};
use crate::commands::attach::far;
use crate::human::{Table, printable};

/// Where a task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Open,
    /// A person does it, in no block.
    Taken,
    Starting,
    /// It runs, and says nothing of how it goes.
    Running,
    Working,
    AsksYou,
    Idle,
    /// The agent says that it finished, and the task is not marked done.
    SaysDone,
    Stopped,
    /// A person killed it, and can still undo that.
    Closing,
    /// Its creator or computer can't be reached now.
    Away,
    Done,
    Dropped,
}

impl State {
    pub(super) const fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Taken => "taken",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Working => "working",
            Self::AsksYou => "asks_you",
            Self::Idle => "idle",
            Self::SaysDone => "says_done",
            Self::Stopped => "stopped",
            Self::Closing => "closing",
            Self::Away => "away",
            Self::Done => "done",
            Self::Dropped => "dropped",
        }
    }

    /// In the terminal's own colours: what waits for a person stands out, and
    /// what nobody does is quiet.
    const fn style(self) -> Style {
        match self {
            Self::AsksYou => AnsiColor::Yellow.on_default().bold(),
            Self::SaysDone => AnsiColor::Yellow.on_default(),
            Self::Stopped | Self::Away => AnsiColor::Red.on_default(),
            Self::Taken | Self::Starting | Self::Running | Self::Working => {
                AnsiColor::Blue.on_default()
            }
            Self::Done => AnsiColor::Green.on_default(),
            Self::Open | Self::Idle | Self::Closing | Self::Dropped => Style::new().dimmed(),
        }
    }
}

/// `text` in `style`, when there is colour. An empty cell stays empty.
fn styled(text: String, style: Style, colour: bool) -> String {
    if !colour || text.is_empty() {
        return text;
    }
    format!("{style}{text}{style:#}")
}

/// The block of a task, as it is now.
#[derive(Debug, Clone)]
struct Doer {
    row: BlockRow,
    /// What it asks.
    question: Option<String>,
    /// How it ended, in words, once it has.
    ended: Option<String>,
    /// It is in the session of the mission.
    is_here: bool,
}

/// A mission with the blocks that do its tasks.
#[derive(Debug)]
pub(super) struct Board {
    mission: Mission,
    doers: BTreeMap<wire::BlockKey, Doer>,
}

impl Server {
    /// Look at every block that does a task. The records of the mission's own
    /// session are read last, so that they are the ones that are followed.
    pub(super) async fn board(&mut self, mission: Mission) -> Result<Board, Refusal> {
        let mut places: BTreeMap<wire::SessionKey, Vec<wire::BlockKey>> = BTreeMap::new();
        for (_, task) in &mission.tasks {
            let Some(block) = task.block else { continue };
            if let Some(session) = self.session_of_block(block.block).await? {
                places.entry(session).or_default().push(block.block);
            }
        }
        let own = places.remove(&mission.at).unwrap_or_default();
        let mut doers = BTreeMap::new();
        for (session, blocks) in places.into_iter().chain([(mission.at, own)]) {
            let key = same(&session).map_err(LinkError::from)?;
            if self.link.watched() != Some(key) {
                self.keep(key).await?;
            }
            for block in blocks {
                if let Some(doer) = self.doer(block)? {
                    let is_here = session == mission.at;
                    doers.insert(block, Doer { is_here, ..doer });
                }
            }
        }
        Ok(Board { mission, doers }.named_from_here())
    }

    /// The session a block is in. Nothing when it has gone.
    pub(super) async fn session_of_block(
        &mut self,
        block: wire::BlockKey,
    ) -> Result<Option<wire::SessionKey>, Refusal> {
        let said = super::super::aim::read(&format!("^{block}"))?;
        let found = self.link.resolve(&said).await;
        match found {
            Ok(found) => Ok(found.first().map(|found| found.session)),
            Err(LinkError::Refused(no)) if no.code == super::NOT_FOUND => Ok(None),
            Err(why) => Err(why.into()),
        }
    }

    fn doer(&self, block: wire::BlockKey) -> Result<Option<Doer>, Refusal> {
        let key: BlockKey = same(&block).map_err(LinkError::from)?;
        let view = self.view()?;
        if view.block(key).is_none() {
            return Ok(None);
        }
        let ask = view.live_of(key).and_then(|live| live.asks.first());
        let how = card(view, key).state;
        Ok(Some(Doer {
            row: row(view, key),
            question: ask.map(|ask| ask.title.clone()),
            ended: matches!(how, cards::State::Ended(_)).then(|| how.words()),
            is_here: false,
        }))
    }
}

impl Doer {
    fn state(&self) -> State {
        match self.row.state {
            "ended" | "lost" | "not_started" => return State::Stopped,
            "closing" => return State::Closing,
            "down" | "no_access" => return State::Away,
            "starting" => return State::Starting,
            _ => {}
        }
        match self.row.activity {
            _ if self.row.needs_you => State::AsksYou,
            Some("needs_you") => State::AsksYou,
            Some("done") => State::SaysDone,
            Some("idle") => State::Idle,
            Some("working") => State::Working,
            _ => State::Running,
        }
    }

    fn at(&self) -> String {
        self.row.at.clone().unwrap_or_default()
    }
}

impl Board {
    /// One whose tasks nobody does.
    #[cfg(test)]
    pub(super) const fn with_nobody(mission: Mission) -> Self {
        let doers = BTreeMap::new();
        Self { mission, doers }
    }

    /// Every block with the address that means it on this computer. What is
    /// kept has only its number, which is another block here or none.
    fn named_from_here(mut self) -> Self {
        let rows = self
            .doers
            .values_mut()
            .filter_map(|doer| doer.row.at.as_mut());
        let tasks = self.mission.tasks.iter_mut();
        let typed_in = tasks.flat_map(|(_, task)| {
            // A person did the one that has a principal.
            let done = task.done.iter_mut().filter(|done| done.principal.is_none());
            let said = task.said.iter_mut().filter_map(|said| said.by.as_mut());
            said.chain(done.filter_map(|done| done.by.as_mut()))
        });
        for at in rows.chain(typed_in) {
            *at = far::as_written(at);
        }
        self
    }

    pub(super) const fn mission(&self) -> &Mission {
        &self.mission
    }

    fn doer(&self, task: &Task) -> Option<&Doer> {
        self.doers.get(&task.block?.block)
    }

    /// The block that does this task now, as `@7`. One that has stopped or
    /// was killed does nothing any more.
    pub(super) fn who_is_at(&self, number: u32) -> Option<String> {
        let mut tasks = self.mission.tasks.iter();
        let (_, task) = tasks.find(|(one, _)| *one == number)?;
        let doer = self.doer(task)?;
        let is_over = matches!(doer.state(), State::Stopped | State::Closing);
        (!is_over).then(|| doer.at())
    }

    /// Blocks that have ended and that the next start of this task takes away:
    /// what it opened for this task before, and for those that are over.
    pub(super) fn left_by(&self, number: u32) -> Vec<BlockKey> {
        let tasks = self.mission.tasks.iter();
        let tasks = tasks.filter(|(one, task)| *one == number || !task.is_open());
        let ended = tasks.filter_map(|(_, task)| {
            // One that somebody took the task with is theirs.
            let doer = self.doer(task).filter(|_| task.block == task.opened)?;
            (doer.state() == State::Stopped).then_some(task.block?.block)
        });
        ended.filter_map(|block| same(&block).ok()).collect()
    }

    /// The block of this task that was killed and could come back.
    pub(super) fn closing(&self, number: u32) -> Option<BlockKey> {
        let mut tasks = self.mission.tasks.iter();
        let (_, task) = tasks.find(|(one, _)| *one == number)?;
        let doer = self.doer(task)?;
        let block = task.block.filter(|_| doer.state() == State::Closing)?;
        same(&block.block).ok()
    }

    pub(super) fn state(&self, task: &Task) -> State {
        match (&task.done, task.dropped) {
            (Some(_), _) => State::Done,
            (None, Some(_)) => State::Dropped,
            (None, None) => match self.doer(task) {
                Some(doer) => doer.state(),
                None if task.starting.is_some() => State::Starting,
                None if task.taken.is_some() => State::Taken,
                None => State::Open,
            },
        }
    }

    /// What the rules of the next task by itself know of it.
    pub(super) fn look(&self) -> Look {
        let mission = self.mission();
        let tasks = mission.tasks.iter().map(|(number, task)| Seen {
            number: *number,
            state: self.state(task),
            at: self.at(task),
            is_begun: task.block.is_some(),
            said: task.said.last().map(|said| said.at),
            print: task.print(),
        });
        Look {
            session: mission.at,
            tasks: tasks.collect(),
        }
    }

    /// The block that does it, as `@7`.
    pub(super) fn at(&self, task: &Task) -> Option<String> {
        self.doer(task)?.row.at.clone()
    }

    /// Who does it: the block, or a person. Else who said that it is done.
    pub(super) fn who(&self, task: &Task) -> String {
        let person = || task.taken.as_ref().map(|taken| taken.by.name.clone());
        let finished = || task.done.as_ref().and_then(|done| done.by.clone());
        let who = self.at(task).or_else(person).or_else(finished);
        who.unwrap_or_default()
    }

    /// The same board without what blocks elsewhere ask and say of themselves:
    /// who may see this session may not see those.
    pub(super) fn of_this_session(mut self) -> Self {
        for doer in self.doers.values_mut().filter(|doer| !doer.is_here) {
            doer.question = None;
            doer.row.note = None;
        }
        self
    }

    /// What a person wants to know of it next, in one line.
    pub(super) fn line(&self, task: &Task) -> String {
        if let Some(done) = &task.done {
            let who = self.who(task);
            let other = done.by.as_deref().filter(|by| *by != who);
            return done.said_by(other);
        }
        let said = task.said.last().map(|said| said.text.clone());
        let Some(doer) = self.doer(task) else {
            let gone = task.block.is_some() && task.is_open();
            let gone = gone.then(|| "the block that did it has gone".to_owned());
            return gone.or(said).unwrap_or_default();
        };
        let line = match self.state(task) {
            State::AsksYou => doer.question.clone().or(said),
            // `phux relaunch` refuses most of what a mission starts: only a
            // person has a command run again.
            State::Stopped => Some(format!("press Enter in {} to start it again", doer.at())),
            State::SaysDone => Some(said.or_else(|| doer.row.note.clone()).map_or_else(
                || "nothing is checked yet".to_owned(),
                |said| format!("{said} (nothing is checked yet)"),
            )),
            State::Closing => Some("killed; `phux reopen` can still bring it back".to_owned()),
            _ => said.or_else(|| doer.row.note.clone()),
        };
        let parts = [doer.ended.clone(), line];
        parts.into_iter().flatten().collect::<Vec<_>>().join("; ")
    }

    /// When something last became of it, or was said of it.
    pub(super) fn last(task: &Task) -> Option<u64> {
        let done = task.done.as_ref().map(|done| done.at);
        let taken = task.taken.as_ref().map(|taken| taken.at);
        let said = task.said.last().map(|said| said.at);
        done.or(task.dropped).or_else(|| said.max(taken))
    }

    fn age(task: &Task, now: u64) -> String {
        Self::last(task).map_or_default(|at| format!("{} ago", span(now.saturating_sub(at))))
    }

    /// The board in lines. Dropped tasks are left out and counted.
    pub(super) fn lines(&self, colour: bool) -> Vec<String> {
        let mission = &self.mission;
        let goal = styled(printable(&mission.goal), Style::new().bold(), colour);
        let mut lines = vec![format!(
            "{goal} ({}, {} of {} done)",
            printable(&mission.session),
            self.count(State::Done),
            mission.tasks.len() - self.count(State::Dropped),
        )];
        let now = now_unix_ms();
        let mut table = Table::headless();
        for (number, task) in &mission.tasks {
            let state = self.state(task);
            if state == State::Dropped {
                continue;
            }
            table.row([
                number.to_string(),
                printable(&task.title),
                styled(state.word().replace('_', " "), state.style(), colour),
                printable(&self.who(task)),
                styled(Self::age(task, now), Style::new().dimmed(), colour),
                printable(&self.line(task)),
            ]);
        }
        if mission.tasks.is_empty() {
            table.line("No task yet: `phux mission add TITLE`");
        }
        lines.extend(table.lines());
        let dropped = mission.tasks.iter().filter(|(_, task)| {
            // By name, for a count reads like the number of a task.
            self.state(task) == State::Dropped
        });
        let dropped: Vec<_> = dropped
            .map(|(number, task)| format!("{number} {}", printable(&task.title)))
            .collect();
        if !dropped.is_empty() {
            lines.push(format!("dropped: {}", dropped.join(", ")));
        }
        if !mission.unread.is_empty() {
            let each: Vec<_> = mission.unread.iter().map(u32::to_string).collect();
            let each = each.join(", ");
            lines.push(format!(
                "this phux can't read {each}; `phux update` gets the newest"
            ));
        }
        lines
    }

    pub(super) fn count(&self, state: State) -> usize {
        let tasks = self.mission.tasks.iter();
        tasks.filter(|(_, task)| self.state(task) == state).count()
    }

    pub(super) fn json(&self) -> Value {
        let tasks = self.mission.tasks.iter();
        let tasks = tasks.map(|(number, task)| self.task_json(*number, task));
        json!({
            "session": self.mission.session,
            "session_id": self.mission.at,
            "goal": self.mission.goal,
            "tasks": tasks.collect::<Vec<_>>(),
            "unread": self.mission.unread,
        })
    }

    pub(super) fn task_json(&self, number: u32, task: &Task) -> Value {
        let doer = self.doer(task);
        json!({
            "task": number,
            "title": task.title,
            "brief": task.brief,
            "state": self.state(task).word(),
            "line": self.line(task),
            "question": doer.and_then(|doer| doer.question.as_ref()),
            "block": doer.map(|doer| &doer.row),
            "taken": task.taken,
            "said": task.said,
            "done": task.done,
            "dropped": task.dropped,
        })
    }

    /// One task as a person reads it, whole.
    pub(super) fn task_lines(&self, number: u32, task: &Task) -> Vec<String> {
        let state = self.state(task).word().replace('_', " ");
        let who = printable(&self.who(task));
        let mut lines = vec![
            format!("{number}  {}", printable(&task.title)),
            format!("{state} {who}").trim_end().to_owned(),
        ];
        let line = self.line(task);
        if !line.is_empty() && task.said.last().is_none_or(|said| said.text != line) {
            lines.push(printable(&line));
        }
        // The commit is that of the folder, which may be another repository.
        if let Some(proof) = task.done.as_ref().and_then(|done| done.proof.as_ref()) {
            lines.push(printable(&format!("checked in {}", proof.folder)));
        }
        if !task.brief.is_empty() {
            lines.push(String::new());
            lines.extend(task.brief.lines().map(printable));
        }
        if !task.said.is_empty() {
            lines.push(String::new());
        }
        let now = now_unix_ms();
        lines.extend(task.said.iter().map(|said| {
            let ago = span(now.saturating_sub(said.at));
            let by = said.by.as_deref().unwrap_or("-");
            printable(&format!("{ago} ago  {by}  {}", said.text))
        }));
        lines
    }
}

/// `40s`, `12m`, `3h`, `2d`.
pub(super) fn span(ms: u64) -> String {
    let secs = ms / 1000;
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        3600..86_400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86_400),
    }
}
