//! What people and programs ask of a block, on its way to its creator, and
//! who waits for which answer.

use std::collections::BTreeMap;

use phux_core::block::{Attribution, BlockKey, CreatorName, FlavorName, Opaque, RunId};
use phux_core::{OperationId, Stamp};
use phux_resource::creator::{
    Answer, AnswerBy, AnswerVerdict, Asked, Call, CallFailed, Cut, Effect, FromCreator, Input,
    InputVerdict, NamedBlock, OpenView, Refused, Review, RunAt, Size, StartFailed, Tag, ToCreator,
    ViewFailed,
};
use tokio::sync::oneshot::{self, Receiver, Sender};

use super::registry::{ConnId, Registry, base_of};
use super::ties::Binding;
use super::{Around, Keep};

/// Someone who waits for an answer. Dropping one says that none will come.
#[derive(Debug)]
pub(super) enum Wait {
    Start(BlockKey, RunId, Sender<Result<(), StartFailed>>),
    Review(u32, Sender<Result<Review, Refused>>),
    Result(u32, Sender<Result<Opaque, CallFailed>>, Option<Binding>),
    Cut(u32, Sender<Result<Cut, ViewFailed>>),
    Saved(u32, Sender<Result<Option<Opaque>, Refused>>),
    Answer(OperationId, Sender<AnswerVerdict>),
    Input(OperationId, Sender<InputVerdict>),
}

/// What an answer is an answer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum To {
    Request(u32),
    Start(BlockKey, RunId),
    Answer(OperationId),
    Input(OperationId),
}

impl Wait {
    const fn to(&self) -> To {
        match self {
            Self::Start(block, run, _) => To::Start(*block, *run),
            Self::Review(request, _)
            | Self::Result(request, ..)
            | Self::Cut(request, _)
            | Self::Saved(request, _) => To::Request(*request),
            Self::Answer(operation, _) => To::Answer(*operation),
            Self::Input(operation, _) => To::Input(*operation),
        }
    }

    fn is_given_up(&self) -> bool {
        match self {
            Self::Start(_, _, send) => send.is_closed(),
            Self::Review(_, send) => send.is_closed(),
            Self::Result(_, send, _) => send.is_closed(),
            Self::Cut(_, send) => send.is_closed(),
            Self::Saved(_, send) => send.is_closed(),
            Self::Answer(_, send) => send.is_closed(),
            Self::Input(_, send) => send.is_closed(),
        }
    }
}

/// So many may wait before it is worth looking for those nobody waits for.
const FEW: usize = 64;

/// Everyone who waits, by the connection that was asked. A number is easy to
/// guess, so an answer from any other counts for nothing.
#[derive(Debug, Default)]
pub(super) struct Waits {
    all: BTreeMap<(ConnId, To), Wait>,
    /// How many were left when those nobody waits for were last dropped.
    swept: usize,
    last: u32,
}

impl Waits {
    const fn request(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.last
    }

    pub(super) fn add(&mut self, id: ConnId, wait: Wait) {
        // Not each time: thousands of keys may wait for a program.
        if self.all.len() >= FEW.max(2 * self.swept) {
            self.all.retain(|_, wait| !wait.is_given_up());
            self.swept = self.all.len();
        }
        self.all.insert((id, wait.to()), wait);
    }

    /// The tie of these two that somebody waits for. A creator may make it once,
    /// before it answers the call.
    pub(super) fn binding(
        &mut self,
        id: ConnId,
        at: RunAt,
        parent: BlockKey,
    ) -> Option<&mut Binding> {
        let mut waits = self.all.iter_mut();
        waits.find_map(|((asked, _), wait)| match wait {
            Wait::Result(_, send, Some(binding)) if *asked == id && !send.is_closed() => {
                binding.matches(at, parent).then_some(binding)
            }
            _ => None,
        })
    }

    /// The tie that this call was for.
    pub(super) fn binding_of(&self, id: ConnId, request: u32) -> Option<&Binding> {
        match self.all.get(&(id, To::Request(request)))? {
            Wait::Result(_, _, binding) => binding.as_ref(),
            _ => None,
        }
    }

    pub(super) fn drop_of(&mut self, id: ConnId) {
        self.all.retain(|(asked, _), _| *asked != id);
    }

    pub(super) fn started(&mut self, id: ConnId, at: RunAt, how: Result<(), StartFailed>) {
        let start = To::Start(at.block, at.run);
        if let Some(Wait::Start(_, _, send)) = self.all.remove(&(id, start)) {
            drop(send.send(how));
        }
    }

    pub(super) fn is_asked(&self, id: ConnId, operation: OperationId) -> bool {
        self.all.contains_key(&(id, To::Answer(operation)))
    }

    pub(super) fn answered(&mut self, id: ConnId, operation: OperationId, verdict: AnswerVerdict) {
        if let Some(Wait::Answer(_, send)) = self.all.remove(&(id, To::Answer(operation))) {
            drop(send.send(verdict));
        }
    }

    /// Whether anyone had asked for this verdict.
    pub(super) fn judged(
        &mut self,
        id: ConnId,
        operation: OperationId,
        verdict: InputVerdict,
    ) -> bool {
        let Some(Wait::Input(_, send)) = self.all.remove(&(id, To::Input(operation))) else {
            return false;
        };
        drop(send.send(verdict));
        true
    }

    /// The creator does not know what it was asked.
    pub(super) fn unsupported(&mut self, id: ConnId, request: u32) {
        self.all.remove(&(id, To::Request(request)));
    }

    /// Hand an answer to whoever waits for it. Not taken when nobody asked
    /// this connection that, or asked for something else.
    pub(super) fn hand_over(&mut self, id: ConnId, said: FromCreator) -> bool {
        let request = match &said {
            FromCreator::StartReview { request, .. }
            | FromCreator::BlockResult { request, .. }
            | FromCreator::BlockCut { request, .. }
            | FromCreator::BlockSaved { request, .. } => *request,
            _ => return false,
        };
        let key = (id, To::Request(request));
        match (self.all.remove(&key), said) {
            (Some(Wait::Review(_, send)), FromCreator::StartReview { answer, .. }) => {
                drop(send.send(answer.into()));
            }
            (Some(Wait::Result(_, send, _)), FromCreator::BlockResult { answer, .. }) => {
                let result: Result<_, _> = answer.into();
                drop(send.send(result.map(|text: phux_resource::creator::OpaqueText| text.0)));
            }
            (Some(Wait::Cut(_, send)), FromCreator::BlockCut { answer, .. }) => {
                drop(send.send(answer.into()));
            }
            (Some(Wait::Saved(_, send)), FromCreator::BlockSaved { answer, .. }) => {
                let saved: Result<Option<phux_resource::creator::OpaqueText>, _> = answer.into();
                drop(send.send(saved.map(|saved| saved.map(|text| text.0))));
            }
            (Some(wait), _) => {
                self.all.insert(key, wait);
                return false;
            }
            (None, _) => return false,
        }
        true
    }
}

/// One use of a method, before the registry fills in the rest. Whoever asks
/// was allowed to ([`phux_resource::creator::MethodSpec::needs`]).
#[derive(Debug, Clone)]
pub struct Method {
    /// The method.
    pub name: Tag,
    /// Its arguments.
    pub args: Opaque,
    /// The block that they name. Whoever asks may do there what was declared.
    pub names: Option<NamedBlock>,
    /// Who asks, as the server knows them.
    pub from: Attribution,
    /// Names a call. Absent for a read.
    pub operation: Option<OperationId>,
}

/// Every wait below ends with an answer, or with nothing once the connection
/// that was asked is gone. How long to wait is the caller's to say: dropping
/// the receiver gives up.
impl<K: Keep, A: Around> Registry<K, A> {
    /// Ask what a block with these options would run, which an earlier run of
    /// kept this.
    ///
    /// # Errors
    ///
    /// Nobody is there to ask.
    pub fn review(
        &mut self,
        creator: &CreatorName,
        flavor: &FlavorName,
        saved: Opaque,
        kept: Option<Opaque>,
    ) -> Result<Receiver<Result<Review, Refused>>, Refused> {
        let asked = self.newest(creator).map(|(id, _)| id);
        let id = asked.ok_or_else(away)?;
        let request = self.waits.request();
        let (send, recv) = oneshot::channel();
        self.waits.add(id, Wait::Review(request, send));
        let flavor = flavor.clone();
        self.say(
            id,
            ToCreator::ReviewStart {
                request,
                flavor,
                saved,
                kept,
            },
        );
        Ok(recv)
    }

    /// Ask what a block would run if it were started now.
    ///
    /// # Errors
    ///
    /// Its creator is away, or how to start it is not on record.
    pub fn review_block(
        &mut self,
        block: BlockKey,
    ) -> Result<Receiver<Result<Review, Refused>>, Refused> {
        let gone = || Refused::new("how to start it is not on record");
        let payload = self.keep.payload(block);
        let payload = payload.map_err(|error| Refused::new(error.to_string()))?;
        let payload = payload.ok_or_else(gone)?;
        let of = self.model.block(block).ok_or_else(gone)?;
        let (creator, flavor) = (of.made_by.creator.clone(), base_of(of).clone());
        let payload = self.around.starts_with(block, of.run.is_some(), payload);
        self.review(&creator, &flavor, payload.options, payload.saved)
    }

    /// Use a method of a block.
    ///
    /// # Errors
    ///
    /// [`CallFailed::Refused`]: nothing was sent.
    pub fn call(
        &mut self,
        block: BlockKey,
        method: Method,
    ) -> Result<Receiver<Result<Opaque, CallFailed>>, CallFailed> {
        let (id, at) = self.owner(block).ok_or_else(away)?;
        self.use_method(id, Some(at), method)
    }

    /// Use a method of a creator itself.
    ///
    /// # Errors
    ///
    /// [`CallFailed::Refused`]: nothing was sent.
    pub fn call_creator(
        &mut self,
        creator: &CreatorName,
        method: Method,
    ) -> Result<Receiver<Result<Opaque, CallFailed>>, CallFailed> {
        let id = self.newest(creator).map(|(id, _)| id).ok_or_else(away)?;
        self.use_method(id, None, method)
    }

    fn use_method(
        &mut self,
        id: ConnId,
        of: Option<RunAt>,
        method: Method,
    ) -> Result<Receiver<Result<Opaque, CallFailed>>, CallFailed> {
        let name = method.name.as_str();
        let declaration = self.registration(id).map(|at| &at.declaration);
        let block = of.and_then(|at| self.model.block(at.block));
        let spec = declaration.and_then(|declaration| match block {
            Some(block) => declaration.flavor(base_of(block))?.method(name),
            None => declaration.method(name),
        });
        let spec = spec.ok_or_else(|| Refused::new("no such method"))?;
        let reads = spec.effect == Effect::Read;
        if reads != method.operation.is_none() {
            let why = "a method that changes nothing is read, and every other is called";
            return Err(Refused::new(why).into());
        }
        if spec.names.is_some() != method.names.is_some() {
            return Err(Refused::new("nobody looked up the block that it names").into());
        }
        let binding = Binding::authorized(spec, of, method.names);
        let within_ms = spec.timeout_ms;
        let request = self.waits.request();
        let asked = Asked {
            request,
            of,
            call: Call {
                method: method.name,
                args: method.args,
                names: method.names,
                from: method.from,
                operation: method.operation,
                within_ms,
            },
        };
        let (send, recv) = oneshot::channel();
        self.waits.add(id, Wait::Result(request, send, binding));
        self.say(
            id,
            if reads {
                ToCreator::BlockRead(asked)
            } else {
                ToCreator::BlockCall(asked)
            },
        );
        Ok(recv)
    }

    /// Answer a question. The creator decides, and the first answer it takes
    /// closes the question. `as_person`: whether it is from the person whom some
    /// questions are for, or why not.
    ///
    /// # Errors
    ///
    /// The verdict, when it was not sent.
    pub fn answer(
        &mut self,
        block: BlockKey,
        answer: Answer,
        as_person: Result<(), String>,
        now: Stamp,
    ) -> Result<Receiver<AnswerVerdict>, AnswerVerdict> {
        let refused = |why: String| AnswerVerdict::Refused { why };
        let owner = self.owner(block);
        let (id, at) = owner.ok_or_else(|| refused(away().why))?;
        let live = self.live.get(&block);
        let ask = live.and_then(|live| live.asks.get(&answer.ask));
        let ask = ask.ok_or(AnswerVerdict::TooLate)?;
        if ask.answer_by == AnswerBy::Person {
            as_person.map_err(refused)?;
        }
        ask.accepts(&answer, now)
            .map_err(|error| refused(error.why))?;
        let (send, recv) = oneshot::channel();
        self.waits.add(id, Wait::Answer(answer.operation, send));
        let answer = Box::new(answer);
        self.say(id, ToCreator::BlockAnswer { at, answer });
        Ok(recv)
    }

    /// Send input. For one with an operation, what became of it comes back.
    ///
    /// # Errors
    ///
    /// Nobody took it.
    pub fn input(
        &mut self,
        block: BlockKey,
        input: Input,
    ) -> Result<Option<Receiver<InputVerdict>>, Refused> {
        let (id, at) = self.owner(block).ok_or_else(away)?;
        let judged = input.operation.map(|operation| {
            let (send, recv) = oneshot::channel();
            self.waits.add(id, Wait::Input(operation, send));
            recv
        });
        self.say(id, ToCreator::BlockInput { at, input });
        Ok(judged)
    }

    /// Set a size.
    ///
    /// # Errors
    ///
    /// Nobody is there to take it.
    pub fn resize(&mut self, block: BlockKey, size: Size) -> Result<(), Refused> {
        let told = self.tell(block, |at| ToCreator::BlockResize { at, size });
        if told { Ok(()) } else { Err(away()) }
    }

    /// Say whether anyone looks at an output of a run, if that is the one the
    /// block has.
    pub fn watched(&mut self, block: BlockKey, run: RunId, output: &Tag, watched: bool) {
        if self.owner(block).is_some_and(|(_, at)| at.run == run) {
            let output = output.clone();
            self.tell(block, |at| ToCreator::BlockWatched {
                at,
                output,
                watched,
            });
        }
    }

    /// Ask for a stream's picture.
    ///
    /// # Errors
    ///
    /// Nobody is there to draw it.
    pub fn view(
        &mut self,
        block: BlockKey,
        view: OpenView,
    ) -> Result<Receiver<Result<Cut, ViewFailed>>, Refused> {
        let (id, at) = self.owner(block).ok_or_else(away)?;
        let request = self.waits.request();
        let (send, recv) = oneshot::channel();
        self.waits.add(id, Wait::Cut(request, send));
        self.say(id, ToCreator::BlockView { request, at, view });
        Ok(recv)
    }

    /// Ask for what a later run would need.
    ///
    /// # Errors
    ///
    /// Nobody is there to say.
    pub fn save(
        &mut self,
        block: BlockKey,
    ) -> Result<Receiver<Result<Option<Opaque>, Refused>>, Refused> {
        let (id, at) = self.owner(block).ok_or_else(away)?;
        let request = self.waits.request();
        let (send, recv) = oneshot::channel();
        self.waits.add(id, Wait::Saved(request, send));
        self.say(id, ToCreator::BlockSave { request, at });
        Ok(recv)
    }
}

fn away() -> Refused {
    Refused::new("its creator is away")
}
