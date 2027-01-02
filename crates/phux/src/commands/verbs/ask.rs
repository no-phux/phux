//! `phux ask`: whoever asks reads the answer.
//!
//! It is never typed into the block, where a shell could run it. The dialog of
//! an agent, which `--for-program` tells of, is answered there alone.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::terminal::{
    ANSWER, ANSWER_ARGS, ASK, ASK_ARGS, AskRef, AskState, Asked, RENEW_SECS, UNASK,
};
use serde_json::{Value, json};
use tokio::time::{Duration, Instant, timeout, timeout_at};

use super::asks::{at_of, call, written};
use super::{Done, EXIT_FAILURE, Refusal, Server, agents, codes, without};
use crate::commands::AskArgs;
use crate::commands::attach::far::Coming;
use crate::commands::upgrade::all::remedy_at;
use crate::exit_codes::EXIT_WAIT_TIMEOUT;

/// How long a server has to take a question back once its asker is stopped.
const TAKEN_BACK_WITHIN: Duration = Duration::from_secs(5);

/// How long a wait whose time is up looks once more whether there is an answer.
const LAST_LOOK: Duration = Duration::from_secs(1);

const LEAVE: &str = "leave it out; the words of the question can say it";

/// `--elapsed-seconds` and `--surface` are not on this server.
pub(super) async fn run(mut server: Server, args: AskArgs) -> Done {
    without(&[
        ("--elapsed-seconds", args.elapsed_seconds.is_some(), LEAVE),
        ("--surface", args.surface.is_some(), LEAVE),
    ])?;
    let question = args.asks()?.map(str::to_owned);
    let deadline = args.timeout.map(|time| Instant::now() + time.get());
    let block = server.block(&args.target).await?;
    if args.wait || args.result.is_some() {
        keeps_answers(&mut server, &block).await?;
    }
    if args.wait {
        // Before it is asked, so that its end is not missed.
        agents::watched(&mut server, &block).await?;
    }
    let at = at_of(block.alias.0);
    let is_new = question.is_some();
    // Whoever only came for the answer leaves the question when it is ended.
    let mut stopped = (args.wait && is_new).then(Coming::to_the_verb);
    let mut is_kept = true;
    let (of, doc) = if let Some(question) = question {
        let id = args.id.filter(|id| !id.is_empty());
        let asked = Asked {
            id: id.unwrap_or_else(|| format!("ask-{}", std::process::id())),
            question,
            suggestions: args.suggestions,
            for_program: args.for_program,
            link: None,
        };
        let said = match &mut stopped {
            Some(stopped) => ask(&mut server, &block, &asked, stopped).await,
            None => call(&mut server, &block, ASK, ASK_ARGS, &asked).await,
        };
        let said = said.map_err(|mut why| {
            if args.for_program {
                // A hook tells it from a phux that does not know the flag.
                why.exit = EXIT_FAILURE;
            }
            why
        })?;
        let doc = json!({
            "schema_version": 1,
            "event": "asked",
            "terminal": at,
            "id": asked.id,
            "question": asked.question,
            "suggestions": asked.suggestions,
            // Published integrations refuse an answer without it.
            "elapsed_seconds": null,
        });
        // A server that keeps no answers says only that it was asked.
        let of = if said.bytes.is_empty() {
            None
        } else {
            Some(read(&said)?)
        };
        is_kept = of.is_some() && !args.for_program;
        (of.unwrap_or_else(|| by_name(&asked.id)), doc)
    } else {
        let id = args.result.unwrap_or_default();
        let doc = json!({ "schema_version": 1, "terminal": at, "id": id });
        (by_name(&id), doc)
    };
    let one = One { block, at, of };
    if !args.wait && is_new {
        if server.json {
            return Ok(crate::output::json(&doc));
        }
        outln!("reported ask {} to {}", one.of.id, one.at);
        if is_kept {
            info!("{} reads the answer", one.command());
        }
        return Ok(ExitCode::SUCCESS);
    }
    let state = match &mut stopped {
        Some(stopped) => {
            one.wait_unless(&mut server, deadline, stopped.come())
                .await?
        }
        None if args.wait => {
            let interrupted = tokio::signal::ctrl_c();
            one.wait_unless(&mut server, deadline, interrupted).await?
        }
        None => one.state(&mut server).await?,
    };
    told(state, doc, server.json)
}

/// A question of which only the name is known.
fn by_name(id: &str) -> AskRef {
    AskRef {
        id: id.to_owned(),
        revision: None,
        waits: None,
    }
}

/// Print the answer, or say why there is none.
fn told(state: AskState, mut doc: Value, json: bool) -> Done {
    let why = match state {
        AskState::Answered { answer } if json => {
            doc["answer"] = Value::String(answer);
            return Ok(crate::output::json(&doc));
        }
        AskState::Answered { answer } => {
            outln!("{answer}");
            return Ok(ExitCode::SUCCESS);
        }
        AskState::Open => "nobody has answered it yet",
        AskState::Withdrawn => "it was taken back, and nobody has answered it",
    };
    Err(Refusal::new(codes::NOT_ANSWERED, why, "", EXIT_FAILURE))
}

/// Ask, and take it back by its name if whoever asks is stopped before the
/// server has said anything.
pub(super) async fn ask(
    server: &mut Server,
    block: &wire::Match,
    asked: &Asked,
    stopped: &mut Coming,
) -> Result<wire::Opaque, Refusal> {
    tokio::select! {
        said = call(server, block, ASK, ASK_ARGS, asked) => return said,
        _ = stopped.come() => {}
    }
    let one = One {
        block: block.clone(),
        at: at_of(block.alias.0),
        of: by_name(&asked.id),
    };
    one.stop(server).await?;
    let why = "it was taken back, and nobody has answered it";
    Err(Refusal::new(codes::NOT_ANSWERED, why, "", EXIT_FAILURE))
}

/// Refuse a server that would type the answer, before anything is asked.
async fn keeps_answers(server: &mut Server, block: &wire::Match) -> Result<(), Refusal> {
    let flavor = server.declared(block).await?;
    let has = |name| {
        let mut flavors = flavor.iter();
        flavors.any(|flavor| flavor.methods.iter().any(|one| one.name == name))
    };
    if !has(ASK) || has(ANSWER) {
        return Ok(());
    }
    let message = format!(
        "nothing was asked: the server runs an older phux ({}), which keeps no answers",
        server.link.version()
    );
    let remedy = remedy_at(&server.socket, ", and what runs in it goes on");
    let code = codes::UNSUPPORTED_SERVER;
    Err(Refusal::new(code, message, remedy, EXIT_FAILURE))
}

/// One question, and the block it is asked in.
pub(super) struct One {
    pub(super) block: wire::Match,
    pub(super) at: String,
    pub(super) of: AskRef,
}

impl One {
    /// What prints its answer.
    fn command(&self) -> String {
        format!("phux ask --result {} {}", self.of.id, self.at)
    }

    async fn state(&self, server: &mut Server) -> Result<AskState, Refusal> {
        read(&self.said(server, None).await??)
    }

    /// `waits` as in [`AskRef::waits`]. It is said only by whoever asked, which
    /// alone knows the number: a question that nobody waited for stays open
    /// when somebody who came to read its answer goes again.
    async fn said(
        &self,
        server: &mut Server,
        waits: Option<bool>,
    ) -> Result<Result<wire::Opaque, LinkError>, Refusal> {
        let of = AskRef {
            waits: waits.filter(|_| self.of.revision.is_some()),
            ..self.of.clone()
        };
        let args = wire::Opaque::new(ANSWER_ARGS, written(&of)?);
        Ok(server.link.read_block(self.block.block, ANSWER, args).await)
    }

    /// Ask no more. Gives what became of it, which may be an answer that was
    /// just given.
    pub(super) async fn take_back(&self, server: &mut Server) -> Result<AskState, Refusal> {
        call(server, &self.block, UNASK, ANSWER_ARGS, &self.of).await?;
        self.state(server).await
    }

    /// [`Self::take_back`] for whoever is stopped, and does not wait long. It
    /// may come while the question is asked: a server that is silent reads
    /// both in turn, and has no question then.
    async fn stop(&self, server: &mut Server) -> Result<AskState, Refusal> {
        let back = async {
            let args = wire::Opaque::new(ANSWER_ARGS, written(&self.of)?);
            let to = self.block.block;
            match server.link.call_block(to, UNASK, args, false).await {
                // The server may just have been replaced.
                Err(why) if why.is_lost() => {
                    self.back(server).await?;
                    self.take_back(server).await
                }
                back => {
                    back?;
                    self.state(server).await
                }
            }
        };
        timeout(TAKEN_BACK_WITHIN, back).await.unwrap_or_else(|_| {
            Err(Refusal::new(
                codes::NOT_ANSWERED,
                "the server has not said that it took the question back",
                format!(
                    "`phux agent questions {}` shows whether it is open",
                    self.at
                ),
                EXIT_FAILURE,
            ))
        })
    }

    /// [`Self::wait`], or what becomes of it once this is stopped.
    pub(super) async fn wait_unless<T>(
        &self,
        server: &mut Server,
        deadline: Option<Instant>,
        stopped: impl Future<Output = T>,
    ) -> Result<AskState, Refusal> {
        tokio::select! {
            state = self.wait(server, deadline) => state,
            _ = stopped => self.stop(server).await,
        }
    }

    /// Whether the session's records say that it is open. The server says so
    /// before it says that it is over.
    fn is_open(&self, server: &Server, key: BlockKey) -> bool {
        let live = server.view().ok().and_then(|view| view.live_of(key));
        live.is_some_and(|live| {
            live.asks.iter().any(|ask| {
                ask.id == self.of.id && self.of.revision.is_none_or(|of| of == ask.revision)
            })
        })
    }

    /// Go on with the server that takes the place of the one that went away.
    async fn back(&self, server: &mut Server) -> Result<(), Refusal> {
        if agents::watched(server, &self.block).await.is_ok() {
            return Ok(());
        }
        let next = server.next_server().await;
        server.link = next.ok_or_else(|| unanswered("the server"))?;
        agents::watched(server, &self.block).await.map(drop)
    }

    /// Its answer, or that it was taken back, or until `deadline`, also while
    /// the server is away. The block is [watched](agents::watched) since before
    /// it was asked.
    async fn wait(
        &self,
        server: &mut Server,
        deadline: Option<Instant>,
    ) -> Result<AskState, Refusal> {
        server.waits = true;
        let Some(at) = deadline else {
            return self.over(server).await;
        };
        if let Ok(state) = timeout_at(at, self.over(server)).await {
            return state;
        }
        // The answer may have come just now.
        let last = timeout(LAST_LOOK, self.said(server, Some(false))).await;
        if let Ok(Ok(Ok(said))) = last
            && let state @ AskState::Answered { .. } = read(&said)?
        {
            return Ok(state);
        }
        Err(Refusal::new(
            codes::TIMED_OUT,
            "nobody has answered it yet, and it stays open",
            format!("`{}` reads the answer", self.command()),
            EXIT_WAIT_TIMEOUT,
        ))
    }

    /// What ended it.
    async fn over(&self, server: &mut Server) -> Result<AskState, Refusal> {
        let key = same(&self.block.block.block).map_err(LinkError::from)?;
        let mut renews = Instant::now();
        loop {
            if !self.is_open(server, key) || renews <= Instant::now() {
                match self.said(server, Some(true)).await? {
                    Ok(said) => match read(&said)? {
                        AskState::Open => {
                            renews = Instant::now() + Duration::from_secs(RENEW_SECS);
                        }
                        state => return Ok(state),
                    },
                    Err(why) if why.is_lost() => {
                        self.back(server).await?;
                        continue;
                    }
                    // What runs there now does not know of it, or nothing does.
                    Err(LinkError::Refused(_)) => {
                        return Err(unanswered("what ran there"));
                    }
                    Err(why) => return Err(why.into()),
                }
            }
            tokio::select! {
                () = tokio::time::sleep_until(renews) => {}
                next = server.link.next() => match next {
                    // Asking it again finds the next server.
                    Err(why) if why.is_lost() => renews = Instant::now(),
                    next => drop(next?),
                },
            }
        }
    }
}

fn unanswered(gone: &str) -> Refusal {
    let why = format!("{gone} went away, and nobody had answered it");
    Refusal::new(codes::NOT_ANSWERED, why, "", EXIT_FAILURE)
}

pub(super) fn read<T: serde::de::DeserializeOwned>(said: &wire::Opaque) -> Result<T, Refusal> {
    serde_json::from_slice(&said.bytes).map_err(|why| {
        let why = format!("the server answered something else: {why}");
        Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE)
    })
}
