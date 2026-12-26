//! What 1.x says of one pane outside its records: metadata, events and the
//! state snapshot, brought together as a block's [`Live`].

use phux_core::Stamp;
use phux_core::block::{Attribution, Evidence, Open, Outcome, Party};
use phux_protocol::ids::{ClientId, ResourceId};
use phux_protocol::wire::frame::{
    AgentEvent, CloseReason, PaneUnseen, RESOURCE_AGENT_KEY, RESOURCE_ASKED_KEY, RESOURCE_NOTE_KEY,
    RESOURCE_SIZED_BY_KEY, RESOURCE_UNSEEN_KEY,
};
use phux_protocol::wire::info::ResourceInfo;

use crate::agent_record::{AgentState, parse_agent_record};
use crate::ask::parse_ask_title;
use crate::blocks::ask::{AnswerBy, Ask, AskForm, AskOption};
use crate::blocks::live::{
    Activity, ClientRef, Down, DownWhy, Happened, InputLease, Live, Size, SizeOwner, SizeUnit,
    Status, Unseen,
};
use crate::blocks::port::LeftWhy;
use crate::note::parse_note;
use crate::sized_by::SizedBy;

#[derive(Debug, Clone, Default)]
pub(super) struct Facts {
    /// What it was started in.
    pub(super) parent: Option<ResourceId>,
    title: Option<String>,
    directory: Option<String>,
    note: Option<String>,
    size: Option<(u16, u16)>,
    sized_by: Option<ClientRef>,
    typed_by: Option<ClientId>,
    /// From the record its agent keeps, else from the snapshot.
    record: Option<Activity>,
    facet: Option<Activity>,
    away: bool,
    ask: Option<Asked>,
    unseen: Option<Unseen>,
    /// Whether a mark was heard before, so that the next is news.
    marked: bool,
    finished: Option<Stamp>,
    /// Why it is gone, once it is.
    pub(super) over: Option<LeftWhy>,
}

#[derive(Debug, Clone)]
struct Asked {
    ask: Ask,
    /// It is the pane's title, and goes with it.
    titled: bool,
}

impl Facts {
    pub(super) fn info(&mut self, info: &ResourceInfo) {
        self.parent.clone_from(&info.parent);
        self.titled(info.title.as_deref());
        self.directory.clone_from(&info.cwd);
        self.size = info.kind.is_terminal().then_some((info.cols, info.rows));
        self.typed_by = info.input_holder;
        self.facet = info.agent.as_ref().map(|agent| activity(&agent.state));
        self.away = info.producer_connected == Some(false);
    }

    /// The title is where some programs ask. That one is no title.
    fn titled(&mut self, title: Option<&str>) {
        let marker = title.and_then(parse_ask_title);
        let Some(marker) = marker else {
            self.title = title.map(str::to_owned);
            if self.ask.as_ref().is_some_and(|asked| asked.titled) {
                self.ask = None;
            }
            return;
        };
        self.ask(marker.id, marker.question, &marker.suggestions, true);
    }

    fn ask(&mut self, id: String, title: String, suggestions: &[String], titled: bool) {
        let form = if suggestions.is_empty() {
            AskForm::Text { multiline: false }
        } else {
            let option = |(at, label): (usize, &String)| AskOption {
                id: (at + 1).to_string(),
                label: label.clone(),
                note: None,
            };
            AskForm::Choice {
                options: suggestions.iter().enumerate().map(option).collect(),
                many: false,
                custom: true,
            }
        };
        let form = form.into();
        let old = self.ask.take().filter(|old| old.ask.id == id);
        let same = |old: &Asked| old.ask.title == title && old.ask.form == form;
        let revision = old.as_ref().map_or(1, |old| {
            let old_one = old.ask.revision;
            if same(old) { old_one } else { old_one + 1 }
        });
        let titled = titled || old.is_some_and(|old| old.titled);
        let ask = Ask {
            // An answer to one without an id could reach the next one.
            answerable: !id.is_empty(),
            id,
            revision,
            title,
            body: None,
            form,
            open_in: None,
            answer_by: AnswerBy::Anyone.into(),
            until: None,
            // An event doesn't say who read it where.
            exact: titled,
        };
        self.ask = Some(Asked { ask, titled });
    }

    pub(super) fn metadata(&mut self, key: &str, value: Option<&[u8]>, now: Stamp) {
        match key {
            RESOURCE_AGENT_KEY => {
                let record = value.and_then(parse_agent_record);
                self.record = record.map(|record| doing(record.state));
            }
            RESOURCE_ASKED_KEY if value.is_none() => self.ask = None,
            RESOURCE_NOTE_KEY => {
                self.note = value.and_then(parse_note).map(|note| note.title);
            }
            RESOURCE_SIZED_BY_KEY => {
                let sized = value.and_then(SizedBy::parse);
                self.sized_by = sized.and_then(|sized| {
                    let id = u32::try_from(sized.client).ok()?;
                    let name = sized.client_name.unwrap_or_default();
                    Some(ClientRef { id, name })
                });
            }
            RESOURCE_UNSEEN_KEY => self.mark(value.and_then(PaneUnseen::decode), now),
            _ => {}
        }
    }

    /// 1.x says what happened, not when. A mark that comes while this client
    /// listens is of now; one that was there before is of no known time.
    fn mark(&mut self, mark: Option<PaneUnseen>, now: Stamp) {
        let what = mark.and_then(|mark| match mark {
            PaneUnseen::Seen => None,
            PaneUnseen::Output => Some(Happened::Output),
            PaneUnseen::Bell => Some(Happened::Bell),
            PaneUnseen::Finished => Some(Happened::Finished),
        });
        let what = what.map(Open::from);
        let news = std::mem::replace(&mut self.marked, true);
        if self.unseen.as_ref().map(|unseen| &unseen.what) == what.as_ref() {
            return;
        }
        let since = if news { now } else { Stamp(0) };
        if news && what == Some(Open::Known(Happened::Finished)) {
            self.finished = Some(now);
        }
        self.unseen = what.map(|what| Unseen { what, since });
    }

    /// Something may have been missed: the next mark may be old.
    pub(super) const fn missed(&mut self) {
        self.marked = false;
    }

    pub(super) fn event(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::TitleChanged { title } => self.titled(Some(title)),
            AgentEvent::CwdChanged { cwd } => self.directory = Some(cwd.clone()),
            AgentEvent::ResourceSpawned { parent, .. } => self.parent.clone_from(parent),
            AgentEvent::TerminalControl { input_holder, .. } => self.typed_by = *input_holder,
            AgentEvent::Asked {
                id,
                question,
                suggestions,
                ..
            } => {
                let suggestions = phux_protocol::text::plain_answers(suggestions);
                self.ask(id.clone(), question.clone(), &suggestions, false);
            }
            _ => {}
        }
    }

    pub(super) const fn resized(&mut self, size: (u16, u16)) {
        self.size = Some(size);
    }

    pub(super) fn closed(&mut self, how: Option<Outcome>, reason: CloseReason) {
        self.over = match reason {
            CloseReason::Exited => how.map(|how| LeftWhy::Ended {
                outcome: how.into(),
            }),
            CloseReason::Killed => Some(LeftWhy::Closed),
            _ => None,
        };
    }

    /// The question it asks now.
    pub(super) fn asks(&self) -> Option<&Ask> {
        self.ask.as_ref().map(|asked| &asked.ask)
    }

    pub(super) const fn unseen(&self) -> Option<&Unseen> {
        self.unseen.as_ref()
    }

    /// All of it. `name` says what a client calls itself.
    pub(super) fn live(&self, name: &dyn Fn(u32) -> String) -> Live {
        let named = |who: &ClientRef| ClientRef {
            id: who.id,
            name: Some(name(who.id))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| who.name.clone()),
        };
        let size = self.size.map(|(cols, rows)| SizeOwner {
            size: Size {
                width: cols.into(),
                height: rows.into(),
                unit: SizeUnit::Cells.into(),
                cell: None,
                scale: None,
            },
            owner: self.sized_by.as_ref().map(named),
            pinned: false,
            waiting: Vec::new(),
        });
        let lease = self.typed_by.map(|holder| InputLease {
            holder: ClientRef {
                id: holder.get(),
                name: name(holder.get()),
            },
            by: unknown(),
            until: None,
        });
        let down = self.away.then(|| Down {
            why: DownWhy::CreatorAway.into(),
            note: None,
            again: None,
        });
        Live {
            down,
            status: self.status(),
            size,
            lease,
            asks: self.asks().cloned().into_iter().collect(),
            finished: self.finished,
            unseen: self.unseen.clone(),
        }
    }

    fn status(&self) -> Option<Status> {
        let activity = self.record.or(self.facet);
        let said = self.title.is_some() || self.directory.is_some() || self.note.is_some();
        (said || activity.is_some()).then(|| Status {
            title: self.title.clone(),
            activity: activity.unwrap_or(Activity::Unknown).into(),
            directory: self.directory.clone(),
            progress: None,
            note: self.note.clone(),
        })
    }
}

fn activity(word: &str) -> Activity {
    doing(AgentState::from_word(word).unwrap_or_default())
}

const fn doing(state: AgentState) -> Activity {
    match state {
        AgentState::Unknown => Activity::Unknown,
        AgentState::Idle => Activity::Idle,
        AgentState::Working => Activity::Working,
        AgentState::Blocked => Activity::NeedsYou,
        AgentState::Done => Activity::Done,
    }
}

/// 1.x doesn't say, and nothing guesses.
pub(super) fn unknown() -> Attribution {
    Attribution {
        party: Party::Unknown.into(),
        evidence: Evidence::Imported.into(),
        label: None,
    }
}
