//! The talk with the agent of a session, through the agent's own server.
//!
//! It is there while someone looks at the conversation, while the agent waits
//! for a person or while something is asked of it, and a little longer. Whoever looks gets at once what is known, and
//! hears the rest as it comes. The agent is looked for anew each time something
//! is asked of it: a pane may have another program by then, and a conversation
//! another agent.

use std::sync::{Arc, Weak};
use std::time::Duration;

use phux_core::OperationId;
use phux_core::block::{BlockKey, Open};
use phux_protocol::v2::agent::About;
use phux_protocol::v2::talk::{
    CONVERSATION, MAX_TELL_BYTES, Offer, Phase, STOP_ARGS, STOPPED, Stop, Stopped, TALK, TELL_ARGS,
    TOLD, Tell, Told,
};
use phux_resource::creator::{
    Answer, AnswerVerdict, Call, CallFailed, Local, OpenView, Refused, ViewFailed, ViewStart,
};
use phux_talk::{Heard, News, NoService, TURNED_OFF, Talk};
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use super::reach::Reach;
use super::talking::Talking;
use super::{Result, Session, args, json, lock, ready};

/// How long a talk outlasts the last one who looked at it or asked something
/// of it.
const OUTLASTS: Duration = Duration::from_secs(30);

/// How long until an agent that is not reached is looked for again, while
/// someone looks.
const LOOKS_AGAIN: Duration = Duration::from_secs(2);

/// Where an agent is found, and whether the talk was with another one.
type Found<S> = Result<(S, bool), NoService>;

/// A call that goes on. The talk is not over before it is.
struct Calls<R: Reach>(Arc<Session<R>>);

impl<R: Reach> Calls<R> {
    fn new(session: &Arc<Session<R>>) -> Self {
        lock(&session.talking).calls();
        Self(session.clone())
    }
}

impl<R: Reach> Drop for Calls<R> {
    fn drop(&mut self) {
        lock(&self.0.talking).called();
    }
}

impl<R: Reach> Session<R> {
    /// The server says that it is the newest session in this block.
    pub(super) fn is_newest_in(&self, host: BlockKey) {
        let mut talking = lock(&self.talking);
        let is_known = talking.host.replace(host) == Some(host);
        let is_unsure = talking.search.is_unsure;
        drop(talking);
        if !is_known || is_unsure {
            self.look_soon();
        }
    }

    /// The server says that it is not, or not any more.
    pub(super) fn is_not_newest_in(&self, host: BlockKey) {
        let mut talking = lock(&self.talking);
        if talking.host != Some(host) {
            return;
        }
        talking.host = None;
        talking.ends();
        drop(talking);
        self.offers(None);
    }

    /// Nobody can talk with it any more.
    pub(super) fn ends_talk(&self) {
        let mut talking = lock(&self.talking);
        talking.host = None;
        talking.ends();
    }

    /// Say whether the agent can be talked with.
    fn offers(&self, offer: Option<Offer>) {
        let mut log = lock(&self.log);
        if !log.offers(offer) {
            return;
        }
        let status = log.status();
        drop(log);
        self.port.status(status);
    }

    /// Look for the agent when there is time.
    pub(super) fn look_soon(&self) {
        if std::mem::replace(&mut lock(&self.talking).search.is_due, true) {
            return;
        }
        let me = self.me.clone();
        tokio::task::spawn_local(async move {
            if let Some(me) = me.upgrade() {
                drop(me.look().await);
            }
        });
    }

    /// Look for the agent, and begin or end the talk as it is found.
    async fn look(&self) -> Found<R::Service> {
        let _one_at_a_time = self.looks.lock().await;
        let host = {
            let mut talking = lock(&self.talking);
            talking.search.is_due = false;
            talking.host.ok_or(NoService::NotInFront)?
        };
        let about = lock(&self.log).about();
        let found = if subject(&about).is_empty() {
            // Nobody could say which of its conversations is meant.
            Err(NoService::NoApi)
        } else {
            self.reach.find(host, &about).await
        };
        let was_other = self.found(host, &found);
        found.map(|service| (service, was_other))
    }

    /// Whether the talk was with another one.
    fn found(&self, host: BlockKey, found: &Result<R::Service, NoService>) -> bool {
        let mut talking = lock(&self.talking);
        if talking.host != Some(host) || *self.is_carried.borrow() {
            return false;
        }
        talking.search.is_unsure = matches!(found, Err(NoService::NotInFront));
        let was_other = match found {
            Ok(service) => self.reaches(&mut talking, service),
            Err(why) => {
                self.does_not_reach(&mut talking, *why);
                false
            }
        };
        drop(talking);
        match found {
            Ok(service) => self.offers(Some(Offer {
                why: None,
                can: (!self.reach.takes_words(service)).then(Vec::new),
            })),
            Err(NoService::NoApi) => self.offers(None),
            Err(why @ NoService::Private) => self.offers(Some(Offer {
                why: Some(why.to_string()),
                can: None,
            })),
            Err(NoService::NotInFront) => {}
        }
        was_other
    }

    fn reaches(&self, talking: &mut Talking<R::Service>, service: &R::Service) -> bool {
        let line = talking.line.as_ref();
        let was_other = line.is_some_and(|line| line.service != *service);
        if was_other {
            talking.ends();
        }
        if talking.is_wanted() && talking.line.is_none() {
            self.begin(talking, service);
        }
        was_other
    }

    fn does_not_reach(&self, talking: &mut Talking<R::Service>, why: NoService) {
        let is_away = why == NoService::NotInFront;
        let phase = if is_away { Phase::Away } else { Phase::Refused };
        // The plugin's program says so too, and either can be first.
        let is_off = why == NoService::NoApi && talking.was_read;
        let why = if is_off {
            TURNED_OFF.to_owned()
        } else {
            why.to_string()
        };
        talking.is_away(phase, why);
        if is_away {
            self.seek(talking);
        }
    }

    /// Look again and again while someone waits for that.
    fn seek(&self, talking: &mut Talking<R::Service>) {
        if !talking.is_wanted() || std::mem::replace(&mut talking.search.goes_on, true) {
            return;
        }
        let me = self.me.clone();
        tokio::task::spawn_local(async move {
            loop {
                tokio::time::sleep(LOOKS_AGAIN).await;
                let Some(me) = me.upgrade().filter(|me| me.still_seeks()) else {
                    return;
                };
                drop(me.look().await);
            }
        });
    }

    fn still_seeks(&self) -> bool {
        let mut talking = lock(&self.talking);
        talking.search.goes_on = talking.is_wanted()
            && talking.host.is_some()
            && talking.line.is_none()
            && talking.phase() == Phase::Away;
        talking.search.goes_on
    }

    fn begin(&self, talking: &mut Talking<R::Service>, service: &R::Service) {
        let about = lock(&self.log).about();
        let session = subject(&about).to_owned();
        let (talk, heard) = self.reach.start(service.clone(), &session, about.fresh);
        talking.was_read = !self.reach.takes_words(service);
        let number = talking.begins(service.clone(), talk);
        tokio::task::spawn_local(follow(self.me.clone(), number, heard));
    }

    /// When the talk of this number ends if nobody wants it until then. `None`:
    /// it is over.
    fn ends_at(&self, number: u64) -> Option<Instant> {
        let mut talking = lock(&self.talking);
        if !talking.is_on(number) {
            return None;
        }
        let at = talking.idle_since() + OUTLASTS;
        if at <= Instant::now() {
            talking.ends();
            return None;
        }
        drop(talking);
        Some(at)
    }

    fn hears(&self, number: u64, news: News) {
        let mut talking = lock(&self.talking);
        if !talking.is_on(number) {
            return;
        }
        match news {
            News::Cut(cut) => talking.starts_over(cut),
            News::Changes(changes) => talking.changes(changes),
            News::Questions(all) => talking.questions.are(all),
        }
    }

    /// The talk of this number is over though nobody here ended it.
    fn is_lost(&self, number: u64) {
        let mut talking = lock(&self.talking);
        if !talking.is_on(number) {
            return;
        }
        if talking.phase() == Phase::Refused {
            talking.hangs_up();
        } else {
            talking.is_away(Phase::Away, "the connection to the agent ended".to_owned());
            self.seek(&mut talking);
        }
        drop(talking);
    }

    pub(super) fn is_watched(&self, is_watched: bool) {
        lock(&self.talking).watched(is_watched);
    }

    /// Its records say whether the agent waits for a person. They do not say
    /// for what, so the agent is asked.
    pub(super) fn is_asking(&self, is_asking: bool) {
        let mut talking = lock(&self.talking);
        if talking.is_asking == is_asking {
            return;
        }
        talking.asking(is_asking);
        drop(talking);
        if is_asking {
            self.look_soon();
        }
    }

    /// The conversation, for one who looks from now on.
    pub(super) fn shows(&self, view: &OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        let is_known = view.formats.iter().any(|format| format.as_str() == TALK);
        if view.output.as_str() != CONVERSATION || !is_known {
            return ready(Err(ViewFailed::NoFormat));
        }
        let Some(me) = self.me.upgrade() else {
            return ready(Err(refused("it is gone")));
        };
        if lock(&self.log).can_be_talked_with() {
            // Whether that is still so comes later.
            self.look_soon();
            return ready(self.start_view());
        }
        Box::pin(async move {
            me.is_the_one(None).map_err(|why| refused(&why.why))?;
            match me.look().await {
                Ok(_) | Err(NoService::NotInFront) => me.start_view(),
                Err(why) => Err(refused(&why.to_string())),
            }
        })
    }

    fn start_view(&self) -> Result<ViewStart, ViewFailed> {
        let cut = lock(&self.talking).cut();
        let cut = cut.ok_or_else(|| refused("it can't be written"))?;
        Ok(ViewStart::Shared { cut, adapt: None })
    }

    /// Refuse what is meant for another agent: this one is over, a newer one
    /// is there, or the one who asks looks at another block.
    fn is_the_one(&self, pane: Option<BlockKey>) -> Result<(), Refused> {
        if lock(&self.log).is_over() {
            return Err(Refused::new("the agent has ended this conversation"));
        }
        let Some(host) = lock(&self.talking).host else {
            return Err(Refused::new(
                "the agent has gone on to another conversation",
            ));
        };
        if pane.is_some_and(|pane| pane != host) {
            return Err(Refused::new("the agent does not run in that pane"));
        }
        Ok(())
    }

    /// The talk with the agent that is in front of `pane` now.
    async fn talk_in(&self, pane: BlockKey) -> Result<Talk> {
        self.is_the_one(Some(pane))?;
        let found = self.look().await;
        // That took a while.
        self.is_the_one(Some(pane))?;
        let (service, was_other) = found.map_err(|why| Refused::new(why.to_string()))?;
        if !self.reach.takes_words(&service) {
            let why = "phux only reads this conversation: use the agent's terminal";
            return Err(Refused::new(why).into());
        }
        if was_other {
            let why = "the agent was started again: look at what it says now, then send it again";
            return Err(Refused::new(why).into());
        }
        if *self.is_carried.borrow() {
            return Err(Refused::new("phux is being replaced: send it again").into());
        }
        let mut talking = lock(&self.talking);
        if talking.line.is_none() {
            self.begin(&mut talking, &service);
        }
        let line = talking.line.as_ref();
        let talk = line.map(|line| line.talk.clone());
        drop(talking);
        Ok(talk.ok_or_else(|| Refused::new("the agent is not connected"))?)
    }

    pub(super) fn tell(&self, call: Call) -> Local<Result> {
        let back = self.back();
        Box::pin(async move {
            let me = back.await?;
            let (operation, Tell { text, .. }) = asked(&call, TELL_ARGS)?;
            if text.trim().is_empty() {
                return Err(Refused::new("there is nothing to say").into());
            }
            if text.len() > MAX_TELL_BYTES {
                let why = format!("at most {} KiB are sent at once", MAX_TELL_BYTES / 1024);
                return Err(Refused::new(why).into());
            }
            let _goes_on = Calls::new(&me);
            let talk = me.talk_in(named(&call)?).await?;
            let entry = talk.tell(operation, text).await?;
            json(TOLD, &Told { entry })
        })
    }

    pub(super) fn stop_agent(&self, call: Call) -> Local<Result> {
        let back = self.back();
        Box::pin(async move {
            let me = back.await?;
            let (operation, Stop { .. }) = asked(&call, STOP_ARGS)?;
            let _goes_on = Calls::new(&me);
            // The same one again waits here for what became of the first.
            let _one_at_a_time = me.stops.lock().await;
            let had = lock(&me.log).stopped(operation);
            let stopped = if let Some(had) = had {
                had
            } else {
                let talk = me.talk_in(named(&call)?).await?;
                me.stop_once(operation, &talk).await
            };
            json(STOPPED, &Stopped { stopped: stopped? })
        })
    }

    async fn stop_once(&self, operation: OperationId, talk: &Talk) -> Result<bool> {
        // The next server process does not hear what becomes of it.
        let why = "phux was replaced meanwhile".to_owned();
        lock(&self.log).stops(operation, Err(CallFailed::Unknown { why }));
        let stopped = talk.stop().await;
        lock(&self.log).stops(operation, stopped.clone());
        stopped
    }

    pub(super) fn takes_answer(&self, answer: Answer) -> Local<AnswerVerdict> {
        let Answer {
            ask,
            revision,
            reply,
            ..
        } = answer;
        let Open::Known(reply) = reply else {
            let why = "this phux does not know such an answer".to_owned();
            return ready(AnswerVerdict::Refused { why });
        };
        let mut talking = lock(&self.talking);
        let waits = talking.questions.waits(&ask, revision);
        let line = talking.line.as_ref().filter(|_| waits);
        let verdict = line.map(|line| line.talk.answer(ask.clone(), reply));
        drop(talking);
        let Some((verdict, me)) = verdict.zip(self.me.upgrade()) else {
            return ready(AnswerVerdict::TooLate);
        };
        let goes_on = Calls::new(&me);
        Box::pin(async move {
            let verdict = verdict.await;
            if verdict == AnswerVerdict::Taken {
                let mut talking = lock(&goes_on.0.talking);
                talking.questions.is_answered(&ask, revision);
            }
            verdict
        })
    }

    /// End the talk, as the next server process has its own. When that does
    /// not come after all, it goes on.
    pub(super) fn hands_over(&self) {
        lock(&self.talking).ends();
        let back = self.back();
        tokio::task::spawn_local(async move {
            if let Ok(me) = back.await {
                me.look_soon();
            }
        });
    }
}

/// Hear what goes on in a talk until it is over, and end it when nobody wants
/// it any more. What was asked before that is still done.
async fn follow<R: Reach>(session: Weak<Session<R>>, number: u64, mut heard: Heard) {
    let ends_at = || session.upgrade()?.ends_at(number);
    while let Some(ends_at) = ends_at() {
        let news = tokio::select! {
            news = heard.next() => news,
            () = tokio::time::sleep_until(ends_at) => continue,
        };
        let Some(me) = session.upgrade() else {
            break;
        };
        match news {
            Some(news) => me.hears(number, news),
            None => return me.is_lost(number),
        }
    }
    while heard.next().await.is_some() {}
}

/// What the agent calls this session, or will call it. Empty when nobody knows.
fn subject(about: &About) -> &str {
    let fresh = about.fresh.as_ref().map(|fresh| &fresh.id);
    let id = about.native_id.as_ref().or(fresh);
    id.map_or("", String::as_str)
}

/// Its number, and what it asks.
fn asked<T: DeserializeOwned>(call: &Call, format: &str) -> Result<(OperationId, T)> {
    let operation = call.operation;
    let operation = operation.ok_or_else(|| Refused::new("it does more than read"))?;
    let asked = serde_json::from_slice(args(call, format)?);
    let asked = asked.map_err(|why| Refused::new(why.to_string()))?;
    Ok((operation, asked))
}

/// The block that a call names, which the server has checked.
fn named(call: &Call) -> Result<BlockKey, Refused> {
    let names = call.names.as_ref();
    let names = names.ok_or_else(|| Refused::new("it names no pane"))?;
    Ok(names.block)
}

fn refused(why: &str) -> ViewFailed {
    ViewFailed::Refused {
        why: why.to_owned(),
    }
}
