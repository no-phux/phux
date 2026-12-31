//! `phux ask`: whoever asks reads the answer.
//!
//! It is never typed into the block, where a shell could run it. The dialog of
//! an agent, which `--for-program` tells of, is answered there alone.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::terminal::{
    ANSWER, ANSWER_ARGS, ASK, ASK_ARGS, AskRef, AskState, Asked, UNASK,
};
use serde_json::{Value, json};
use tokio::time::{Duration, Instant, timeout, timeout_at};

use super::asks::{at_of, call, written};
use super::{Done, EXIT_FAILURE, Refusal, Server, agents, codes, without};
use crate::commands::AskArgs;
use crate::commands::attach::far::Coming;
use crate::commands::update::handoff::command_at;
use crate::exit_codes::EXIT_WAIT_TIMEOUT;

/// How long a server has to take a question back once its asker is stopped.
const TAKEN_BACK_WITHIN: Duration = Duration::from_secs(5);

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
    // Whoever only waits for the answer to a question leaves it to its asker.
    let mut stopped = (args.wait && is_new).then(Coming::to_the_verb);
    let mut is_stopped = false;
    let mut is_kept = true;
    let (of, mut doc) = if let Some(question) = question {
        let id = args.id.filter(|id| !id.is_empty());
        let asked = Asked {
            id: id.unwrap_or_else(|| format!("ask-{}", std::process::id())),
            question,
            suggestions: args.suggestions,
            for_program: args.for_program,
            link: None,
        };
        let said = tokio::select! {
            said = call(&mut server, &block, ASK, ASK_ARGS, &asked) => Some(said),
            () = stop_of(&mut stopped) => None,
        };
        is_stopped = said.is_none();
        let said = said.transpose().map_err(|mut why| {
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
        let said = said.filter(|said| !said.bytes.is_empty());
        let of = said.map(|said| read(&said)).transpose()?;
        is_kept = of.is_some() && !args.for_program;
        let nameless = AskRef {
            id: asked.id,
            revision: None,
        };
        (of.unwrap_or(nameless), doc)
    } else {
        let id = args.result.unwrap_or_default();
        let doc = json!({ "schema_version": 1, "terminal": at, "id": id });
        (AskRef { id, revision: None }, doc)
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
    let state = if is_stopped {
        one.stop(&mut server).await?
    } else if args.wait {
        tokio::select! {
            state = one.wait(&mut server, deadline) => state?,
            () = stop_of(&mut stopped) => one.stop(&mut server).await?,
            // Any other signal just ends the command.
            _ = tokio::signal::ctrl_c(), if !is_new => one.stop(&mut server).await?,
        }
    } else {
        one.state(&mut server).await?
    };
    let why = match state {
        AskState::Answered { answer } if server.json => {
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
    let upgrade = command_at(&server.socket);
    let remedy = format!("`{upgrade}` takes it along, and what runs in it goes on");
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
        read(&self.said(server).await??)
    }

    async fn said(&self, server: &mut Server) -> Result<Result<wire::Opaque, LinkError>, Refusal> {
        let args = wire::Opaque::new(ANSWER_ARGS, written(&self.of)?);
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
    pub(super) async fn stop(&self, server: &mut Server) -> Result<AskState, Refusal> {
        let back = async {
            let args = wire::Opaque::new(ANSWER_ARGS, written(&self.of)?);
            let to = self.block.block;
            match server.link.call_block(to, UNASK, args, false).await {
                // The server may just have been replaced.
                Err(why) if why.is_lost() => {
                    agents::watched(server, &self.block).await?;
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

    fn late(&self) -> Refusal {
        Refusal::new(
            codes::TIMED_OUT,
            "nobody has answered it yet, and it stays open",
            format!("`{}` reads the answer", self.command()),
            EXIT_WAIT_TIMEOUT,
        )
    }

    /// Its answer, or that it was taken back. The block is
    /// [watched](agents::watched) since before it was asked. Whoever drops this
    /// can still [stop](Self::stop) it.
    pub(super) async fn wait(
        &self,
        server: &mut Server,
        deadline: Option<Instant>,
    ) -> Result<AskState, Refusal> {
        let key = same(&self.block.block.block).map_err(LinkError::from)?;
        server.waits = true;
        let back = async |server: &mut Server| {
            let back = agents::watched(server, &self.block);
            match deadline {
                Some(at) => timeout_at(at, back).await.ok(),
                None => Some(back.await),
            }
        };
        loop {
            if !self.is_open(server, key) {
                match self.said(server).await? {
                    Ok(said) => match read(&said)? {
                        AskState::Open => {}
                        state => return Ok(state),
                    },
                    Err(why) if why.is_lost() => {
                        let Some(back) = back(server).await else {
                            return Err(self.late());
                        };
                        back?;
                        continue;
                    }
                    // What runs there now does not know of it, or nothing does.
                    Err(LinkError::Refused(_)) => {
                        let why = "what ran there went away, and nobody had answered it";
                        return Err(Refusal::new(codes::NOT_ANSWERED, why, "", EXIT_FAILURE));
                    }
                    Err(why) => return Err(why.into()),
                }
            }
            let slept = async {
                match deadline {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = slept => return Err(self.late()),
                next = server.link.next() => match next {
                    Err(why) if why.is_lost() => {
                        let Some(back) = back(server).await else {
                            return Err(self.late());
                        };
                        back?;
                    }
                    next => drop(next?),
                },
            }
        }
    }
}

/// Until a signal comes that the verb hears itself.
async fn stop_of(stopped: &mut Option<Coming>) {
    match stopped {
        Some(stopped) => drop(stopped.come().await),
        None => std::future::pending().await,
    }
}

pub(super) fn read<T: serde::de::DeserializeOwned>(said: &wire::Opaque) -> Result<T, Refusal> {
    serde_json::from_slice(&said.bytes).map_err(|why| {
        let why = format!("the server answered something else: {why}");
        Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE)
    })
}
