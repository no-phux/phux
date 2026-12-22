//! What people and programs ask of a block, on its way to its creator.

use phux_core::block::{
    ActsFor, Attribution, BlockKey, CreatorName, Evidence, FlavorName, Opaque, Party, Payload,
    Reach, RunId, RunState,
};
use phux_core::{OperationId, PrincipalId};
use phux_resource::creator::{
    Answer, AnswerBy, AnswerVerdict, Asked, Call, CallFailed, Cut, Effect, FromCreator, Input,
    InputVerdict, MethodTarget, OpenView, Refused, Reply, Review, RunAt, Size, Start, StartFailed,
    StartHints, Stop, Tag, ToCreator, ViewFailed,
};
use tokio::sync::oneshot;

use super::live::is_a_person;
use super::records::NewRow;
use super::{Host, PATIENCE, State, Wait};

/// One method to use, before core fills in the rest.
#[derive(Debug, Clone)]
pub struct Use {
    /// The method.
    pub method: Tag,
    /// Its arguments.
    pub args: Opaque,
    /// Who asks.
    pub from: Attribution,
}

/// The owner of this host, as core knows them.
#[must_use]
pub fn owner() -> Attribution {
    Attribution {
        party: Party::Principal(PrincipalId::Owner.into()).into(),
        evidence: Evidence::Issued.into(),
        label: None,
    }
}

/// Why nothing came back.
enum Silence {
    /// The creator is not there.
    Away,
    /// It went away, or never answered, after it was asked.
    Lost(&'static str),
}

impl Host {
    /// A new name for one request.
    #[must_use]
    pub fn operation(&self) -> OperationId {
        self.with(|state| OperationId::from_bytes(state.records.fresh()))
    }

    /// Queue a message for a creator and wait for what answers it.
    async fn ask_creator(
        &self,
        id: Option<u32>,
        wait: Wait,
        message: ToCreator,
    ) -> Result<FromCreator, Silence> {
        let id = id.ok_or(Silence::Away)?;
        let (send, recv) = oneshot::channel();
        self.with(|state| {
            state.waits.insert(wait, (id, send));
            state.say(id, &message);
        });
        let answer = tokio::time::timeout(PATIENCE, recv).await;
        match answer {
            Ok(Ok(said)) => Ok(said),
            Ok(Err(_)) => Err(Silence::Lost("the creator went away")),
            Err(_) => {
                self.with(|state| {
                    state.waits.remove(&wait);
                    state.faults.push(format!("never answered {wait:?}"));
                });
                Err(Silence::Lost("the creator never answered"))
            }
        }
    }

    fn request(&self) -> u32 {
        self.with(State::fresh_id)
    }

    fn owner_of(&self, block: BlockKey) -> Option<(u32, RunAt)> {
        self.see(|state| state.owner(block))
    }

    /// Open a block of one of a creator's flavors.
    ///
    /// # Errors
    ///
    /// Why it did not start.
    pub async fn open(
        &self,
        creator: &CreatorName,
        flavor: &FlavorName,
        options: Opaque,
        saved: Option<Opaque>,
    ) -> Result<(BlockKey, RunId), StartFailed> {
        let start = self.with(|state| state.commit(creator, flavor, options, saved));
        let start = start.map_err(|refused| not_started("refused", refused.why))?;
        self.start(&start).await?;
        Ok((start.block.block, start.run))
    }

    /// Ask again for a run that was already started.
    ///
    /// # Errors
    ///
    /// Why it did not start, or that this host never started it.
    pub async fn start_again(&self, block: BlockKey, run: RunId) -> Result<(), StartFailed> {
        let start = self.see(|state| state.starts.get(&(block, run)).cloned());
        let start = start.ok_or_else(|| not_started("refused", "never started".to_owned()))?;
        self.start(&start).await
    }

    async fn start(&self, start: &Start) -> Result<(), StartFailed> {
        let owner = self.owner_of(start.block.block);
        let (id, at) = owner.ok_or_else(|| not_started("away", "no creator".to_owned()))?;
        let message = ToCreator::BlockStart {
            generation: at.generation,
            start: Box::new(start.clone()),
        };
        let wait = Wait::Start(at.block, at.run);
        match self.ask_creator(Some(id), wait, message).await {
            Ok(FromCreator::BlockStarted { .. }) => Ok(()),
            Ok(FromCreator::BlockFailed { failed, .. }) => Err(failed),
            _ => Err(not_started("lost", "the creator never said".to_owned())),
        }
    }

    /// Ask what saved options would run.
    ///
    /// # Errors
    ///
    /// Why they can't.
    pub async fn review(
        &self,
        creator: &CreatorName,
        flavor: &FlavorName,
        saved: Opaque,
    ) -> Result<Review, Refused> {
        let request = self.request();
        let message = ToCreator::ReviewStart {
            request,
            flavor: flavor.clone(),
            saved,
        };
        let id = self.see(|state| state.conn_of(creator));
        match self.ask_creator(id, Wait::Request(request), message).await {
            Ok(FromCreator::StartReview { answer, .. }) => answer.into(),
            _ => Err(Refused::new("nobody can say what it would run")),
        }
    }

    /// Use a method that changes nothing.
    ///
    /// # Errors
    ///
    /// Why there is no result. A method that is not declared as a read is
    /// refused here and never reaches the creator.
    pub async fn read(&self, block: BlockKey, used: Use) -> Result<Opaque, CallFailed> {
        let of = self.owner_of(block);
        self.use_method(of.map(|(id, at)| (id, Some(at))), used, None)
            .await
    }

    /// Use a method that changes something.
    ///
    /// # Errors
    ///
    /// Why there is no result.
    pub async fn call(
        &self,
        block: BlockKey,
        used: Use,
        operation: OperationId,
    ) -> Result<Opaque, CallFailed> {
        let of = self.owner_of(block);
        let of = of.map(|(id, at)| (id, Some(at)));
        self.use_method(of, used, Some(operation)).await
    }

    /// Call a method the creator never declared, as a host with a fault
    /// would.
    ///
    /// # Errors
    ///
    /// Why there is no result.
    pub async fn call_undeclared(&self, block: BlockKey, used: Use) -> Result<Opaque, CallFailed> {
        let (id, at) = self.owner_of(block).ok_or_else(|| CallFailed::Unknown {
            why: "its creator is away".to_owned(),
        })?;
        let request = self.request();
        let message = ToCreator::BlockCall(Asked {
            request,
            of: Some(at),
            call: Call {
                method: used.method,
                args: used.args,
                from: used.from,
                operation: Some(self.operation()),
                within_ms: 1000,
            },
        });
        match self
            .ask_creator(Some(id), Wait::Request(request), message)
            .await
        {
            Ok(FromCreator::BlockResult { answer, .. }) => Result::from(answer).map(|text| text.0),
            _ => Err(CallFailed::Unknown {
                why: "the creator never answered".to_owned(),
            }),
        }
    }

    /// Use a method of a creator itself: a read unless `operation` names a
    /// call.
    ///
    /// # Errors
    ///
    /// Why there is no result.
    pub async fn ask_of(
        &self,
        creator: &CreatorName,
        used: Use,
        operation: Option<OperationId>,
    ) -> Result<Opaque, CallFailed> {
        let id = self.see(|state| state.conn_of(creator));
        self.use_method(id.map(|id| (id, None)), used, operation)
            .await
    }

    async fn use_method(
        &self,
        of: Option<(u32, Option<RunAt>)>,
        used: Use,
        operation: Option<OperationId>,
    ) -> Result<Opaque, CallFailed> {
        let refused = |why: &str| CallFailed::Refused { why: why.into() };
        let (id, of) = of.ok_or_else(|| refused("its creator is away"))?;
        let on = of.map_or(MethodTarget::Creator, |_| MethodTarget::Block);
        let spec = self.see(|state| {
            let declaration = state.conns.get(&id)?.declaration.as_ref()?;
            declaration.method(on, used.method.as_str()).cloned()
        });
        let spec = spec.ok_or_else(|| refused("no such method"))?;
        let reads = spec.effect == Effect::Read;
        if reads != operation.is_none() {
            return Err(refused("reads are read, and everything else is called"));
        }
        let request = self.request();
        let asked = Asked {
            request,
            of,
            call: Call {
                method: used.method,
                args: used.args,
                from: used.from,
                operation,
                within_ms: spec.timeout_ms,
            },
        };
        let message = if reads {
            ToCreator::BlockRead(asked)
        } else {
            ToCreator::BlockCall(asked)
        };
        match self
            .ask_creator(Some(id), Wait::Request(request), message)
            .await
        {
            Ok(FromCreator::BlockResult { answer, .. }) => Result::from(answer).map(|text| text.0),
            Err(Silence::Lost(why)) => Err(CallFailed::Unknown { why: why.into() }),
            _ => Err(refused("its creator is away")),
        }
    }

    /// Answer a question. Only one answer is ever sent for one operation.
    pub async fn answer(&self, block: BlockKey, answer: Answer) -> AnswerVerdict {
        let refused = |why: &str| AnswerVerdict::Refused { why: why.into() };
        let Some((id, at)) = self.owner_of(block) else {
            return refused("its creator is away");
        };
        let ask = self.see(|state| state.live.get(&block)?.asks.get(&answer.ask).cloned());
        let Some(ask) = ask else {
            return AnswerVerdict::TooLate;
        };
        if ask.answer_by == AnswerBy::Person && !is_a_person(&answer.by) {
            return refused("only a person may answer");
        }
        if let Err(error) = ask.accepts(&answer) {
            return refused(&error.why);
        }
        self.answer_unchecked(id, at, answer).await
    }

    /// Send an answer without looking at the question, as a host would that
    /// lost a race.
    pub async fn answer_late(&self, block: BlockKey, answer: Answer) -> AnswerVerdict {
        match self.owner_of(block) {
            Some((id, at)) => self.answer_unchecked(id, at, answer).await,
            None => AnswerVerdict::Unknown,
        }
    }

    async fn answer_unchecked(&self, id: u32, at: RunAt, answer: Answer) -> AnswerVerdict {
        let wait = Wait::Answer(answer.operation);
        let message = ToCreator::BlockAnswer {
            at,
            answer: Box::new(answer),
        };
        match self.ask_creator(Some(id), wait, message).await {
            Ok(FromCreator::AnswerTaken { verdict, .. }) => verdict,
            _ => AnswerVerdict::Unknown,
        }
    }

    /// Say `reply` to the current revision of a question.
    #[must_use]
    pub fn reply_to(
        &self,
        ask: &phux_resource::creator::Ask,
        reply: Reply,
        by: Attribution,
    ) -> Answer {
        Answer {
            ask: ask.id.clone(),
            revision: ask.revision,
            operation: self.operation(),
            by,
            reply: reply.into(),
        }
    }

    /// Send input. One with an operation is waited for.
    ///
    /// # Errors
    ///
    /// It was never judged.
    pub async fn input(
        &self,
        block: BlockKey,
        input: Input,
    ) -> Result<Option<InputVerdict>, String> {
        let operation = input.operation;
        self.tell(block, |at| ToCreator::BlockInput { at, input });
        let Some(operation) = operation else {
            return Ok(None);
        };
        let judged = |host: &Self| host.live(block, |live| live.inputs.get(&operation).cloned());
        self.until("the input was judged", judged).await.map(Some)
    }

    /// Set a size.
    pub fn resize(&self, block: BlockKey, size: Size) {
        self.tell(block, |at| ToCreator::BlockResize { at, size });
    }

    /// Ask for a stream's picture.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub async fn view(&self, block: BlockKey, view: OpenView) -> Result<Cut, ViewFailed> {
        let request = self.request();
        let owner = self.owner_of(block);
        let gone = || ViewFailed::Refused {
            why: "its creator is away".to_owned(),
        };
        let (id, at) = owner.ok_or_else(gone)?;
        let message = ToCreator::BlockView { request, at, view };
        match self
            .ask_creator(Some(id), Wait::Request(request), message)
            .await
        {
            Ok(FromCreator::BlockCut { answer, .. }) => answer.into(),
            _ => Err(gone()),
        }
    }

    /// Ask for what a later run would need.
    ///
    /// # Errors
    ///
    /// Why it can't be saved.
    pub async fn save(&self, block: BlockKey) -> Result<Option<Opaque>, Refused> {
        let request = self.request();
        let owner = self.owner_of(block);
        let (id, at) = owner.ok_or_else(|| Refused::new("its creator is away"))?;
        let message = ToCreator::BlockSave { request, at };
        match self
            .ask_creator(Some(id), Wait::Request(request), message)
            .await
        {
            Ok(FromCreator::BlockSaved { answer, .. }) => {
                let saved = Result::from(answer)?;
                Ok(saved.map(|text| text.0))
            }
            _ => Err(Refused::new("its creator never answered")),
        }
    }

    /// Ask a run to stop.
    pub fn stop(&self, block: BlockKey, how: Stop) {
        self.tell(block, |at| ToCreator::BlockStop { at, how });
    }

    /// Close an announced block here, the way a person does.
    ///
    /// # Errors
    ///
    /// Why it stays.
    pub fn close(&self, block: BlockKey) -> Result<(), Refused> {
        self.with(|state| {
            let run = state.records.run(block).map(|run| run.id);
            let run = run.ok_or_else(|| Refused::new("no such block"))?;
            let owner = state.owner(block);
            state.records.remove(block, true)?;
            state.live.remove(&block);
            state.closed.insert((block, run));
            if let Some((id, at)) = owner {
                state.say(id, &ToCreator::BlockClosed { at });
            }
            Ok(())
        })
    }

    /// Give a block a tab of its own, the way a person does.
    ///
    /// # Errors
    ///
    /// Why it stays where it was.
    pub fn place(&self, block: BlockKey) -> Result<(), Refused> {
        self.with(|state| state.records.place(block))
    }

    /// Rename a block, the way a person does.
    ///
    /// # Errors
    ///
    /// Why it keeps its name.
    pub fn rename(&self, block: BlockKey, name: &str) -> Result<(), Refused> {
        self.with(|state| {
            let name = Some(name.to_owned());
            state.records.change(block, |block| block.name = name)
        })
    }

    fn tell(&self, block: BlockKey, message: impl FnOnce(RunAt) -> ToCreator) {
        self.with(|state| {
            if let Some((id, at)) = state.owner(block) {
                state.say(id, &message(at));
            }
        });
    }
}

fn not_started(stage: &str, why: String) -> StartFailed {
    StartFailed {
        stage: stage.to_owned(),
        errno: None,
        why,
    }
}

impl State {
    /// Record a block before its creator hears about it.
    fn commit(
        &mut self,
        creator: &CreatorName,
        flavor: &FlavorName,
        options: Opaque,
        saved: Option<Opaque>,
    ) -> Result<Start, Refused> {
        let conn = self.registered(creator);
        let declared = conn.and_then(|conn| {
            let flavor = conn.declaration.as_ref()?.flavor(flavor)?;
            Some((flavor.clone(), conn.generation?))
        });
        let (flavor, generation) = declared.ok_or_else(|| Refused::new("no such flavor"))?;
        if !flavor.opens {
            return Err(Refused::new("it only ever begins at its creator"));
        }
        let (block, run) = self.records.add(NewRow {
            key: None,
            creator: creator.clone(),
            flavor: flavor.name.clone(),
            facts: flavor.facts,
            name: None,
            session: None,
            bound_to: None,
            runs_in: None,
            started_by: owner(),
            acts_for: ActsFor::One(owner().into()),
            reach: Reach::Granted,
            external: None,
            generation,
            state: RunState::Starting,
        })?;
        let payload = Payload {
            options: options.clone(),
            saved: saved.clone(),
        };
        self.records.payloads.insert(block, payload);
        let start = Start {
            block: self.records.here(block),
            run,
            flavor: flavor.name,
            options,
            saved,
            size: None,
            hints: StartHints::default(),
        };
        self.starts.insert((block, run), start.clone());
        Ok(start)
    }
}
