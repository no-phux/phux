//! `phux agent session open|close`, `emit` and `log`.
//!
//! An agent's session is a block of the creator [`phux.agent`](CREATOR), bound
//! to the block that the agent runs in, of whatever kind that is. What is said
//! here, and with which exit code, is what the verbs of a 1.x server say.

use std::path::Path;
use std::process::ExitCode;

use phux_client::agent::detect::AgentSessionJson;
use phux_client::agent::document::{
    AgentEmitDocument, AgentLogDocument, AgentSessionCloseDocument, AgentSessionOpenDocument, V1,
};
use phux_client::agent_session::{AgentEventRecord, AgentSessionError, EmitRecord};
use phux_client::blocks::{LinkError, same};
use phux_client::resource::{AGENT_SESSION, TERMINAL};
use phux_client_core::blocks::{Activity, LeftWhy, Opening, Request, SessionView};
use phux_core::block::{
    Block, BlockKey, CloseTarget, FlavorRef, Opaque, Open as Known, Outcome, PlaceAt, RunState, Why,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::agent::{ADD, About, Added, CREATOR, Detail, OPTIONS, RECORDS, SESSION};
use phux_protocol::v2::terminal::{ASK, ASK_ARGS, CONVERSATION, CONVERSATION_ARGS, Conversation};
use phux_protocol::wire::frame::ErrorCode;
use uuid::Uuid;

use super::agent_read::{End, Reader};
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::agent::action_flags::{EmitFlags, LogFlags};
use crate::commands::agent::resource_session::{SessionAction, read_data, report_session_error};
use crate::commands::attach::far::address;

/// An agent's session, and the block it is bound to.
pub(super) struct Found {
    pub(super) block: wire::BlockRef,
    pub(super) key: BlockKey,
    at: ResourceId,
    host: Option<(BlockKey, ResourceId)>,
}

const fn id_of(block: &Block) -> ResourceId {
    ResourceId::local(block.alias.0)
}

pub(super) fn is_session(block: &Block) -> bool {
    block.made_by.creator.as_str() == CREATOR && block.made_by.flavor.as_str() == SESSION
}

/// Say it as 1.x does.
fn no(server: &Server, verb: &str, why: &AgentSessionError) -> ExitCode {
    report_session_error(server.json, why, Path::new(""), verb)
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(
    answer: &wire::Opaque,
) -> Result<T, LinkError> {
    serde_json::from_slice(&answer.bytes).map_err(|why| LinkError::Nonsense(why.to_string()))
}

pub(super) fn json(format: &str, value: &impl serde::Serialize) -> Result<wire::Opaque, LinkError> {
    let bytes = serde_json::to_vec(value).map_err(|why| LinkError::Nonsense(why.to_string()))?;
    Ok(wire::Opaque::new(format, bytes))
}

pub(super) async fn session(mut server: Server, action: SessionAction) -> Done {
    match action {
        SessionAction::Open {
            target,
            provider,
            native_id,
            json,
        } => {
            server.json |= json;
            let about = About {
                provider,
                native_id,
            };
            open(server, &target, about).await
        }
        SessionAction::Close { target, json } => {
            server.json |= json;
            close(server, &target).await
        }
    }
}

/// A session to open for the agent in `host`.
fn opening(host: BlockKey, about: &About) -> Result<Opening, LinkError> {
    let broken = |why: String| LinkError::Nonsense(why);
    let made_by = FlavorRef {
        creator: CREATOR.parse().map_err(|_| broken(CREATOR.to_owned()))?,
        flavor: SESSION.parse().map_err(|_| broken(SESSION.to_owned()))?,
        from: None,
        base: None,
    };
    let options = serde_json::to_vec(about).map_err(|why| broken(why.to_string()))?;
    let options = Opaque {
        format: OPTIONS.into(),
        bytes: options.into(),
    };
    let mut opening = Opening::new(made_by, options);
    opening.block.bound_to = Some(host);
    Ok(opening)
}

async fn open(mut server: Server, target: &str, about: About) -> Done {
    if about.provider.trim().is_empty() {
        return Err(Refusal::new(
            codes::RECORD_INVALID,
            "--provider must not be empty",
            "name the harness, e.g. `--provider claude`",
            EXIT_USAGE,
        ));
    }
    let found = server.block(target).await?;
    let (key, session) = watched(&mut server, &found).await?;
    let host = server.view()?.block(key).ok_or_else(gone)?;
    let parent = id_of(host);
    if !host.facts.can_be_bound_to {
        let why = wrong_kind(host, TERMINAL);
        return Ok(no(&server, "agent session open", &why));
    }
    let at = PlaceAt::Detached {
        session,
        why: Why::NoView,
    };
    let open = Request::open(&opening(key, &about)?, at, None);
    let applied = server.link.done(&open).await?;
    let made = applied.blocks.first().ok_or_else(gone)?;
    let resource = address(&ResourceId::local(made.alias.0));
    let session = same(&made.block.block).map_err(LinkError::from)?;
    if let Some(stage) = server.not_started(session).await? {
        // What never was is not to stand there. It may be gone already.
        let close = Request::close(CloseTarget::Block(session), 0);
        drop(server.link.done(&close).await);
        let why = AgentSessionError::Refused(format!("the session did not start: {stage}"));
        return Ok(no(&server, "agent session open", &why));
    }
    let first = first_in(server.view()?, key, None);
    server
        .talks(key, first.as_ref().unwrap_or(&about), false)
        .await?;
    if !server.json {
        outln!("{resource}");
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&AgentSessionOpenDocument {
        schema_version: V1,
        resource,
        parent: address(&parent),
        provider: about.provider,
        native_id: about.native_id,
    }))
}

async fn close(mut server: Server, target: &str) -> Done {
    let session = match server.agent_session(target).await? {
        Ok(session) => session,
        Err(why) => return Ok(no(&server, "agent session close", &why)),
    };
    let view = server.view()?;
    let about = detail_of(view, session.key).map(|detail| detail.about);
    let host = session.host.as_ref().map(|(host, _)| *host);
    let next = host.and_then(|host| first_in(view, host, Some(session.key)));
    let close = Request::close(CloseTarget::Block(session.key), 0);
    server.link.done(&close).await?;
    let is_last = next.is_none();
    if let Some((host, about)) = host.zip(next.or(about)) {
        server.talks(host, &about, is_last).await?;
    }
    let resource = address(&session.at);
    if !server.json {
        outln!("{resource}\tclosed");
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&AgentSessionCloseDocument {
        schema_version: V1,
        resource,
        closed: true,
    }))
}

pub(super) async fn emit(mut server: Server, target: &str, flags: &EmitFlags) -> Done {
    const VERB: &str = "agent emit";
    let record =
        read_data(flags.data.as_deref()).and_then(|data| EmitRecord::new(&flags.event_type, data));
    let record = match record {
        Ok(record) => record,
        Err(why) => return Ok(no(&server, VERB, &why)),
    };
    let session = match server.agent_session(target).await? {
        Ok(session) => session,
        Err(why) => return Ok(no(&server, VERB, &why)),
    };
    let added = match server.add(&session, &record).await? {
        Ok(added) => added,
        Err(why) => return Ok(no(&server, VERB, &why)),
    };
    server.tell_host(&session, &added).await?;
    if !server.json {
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&AgentEmitDocument {
        schema_version: V1,
        resource: address(&session.at),
        seq: Some(added.seq),
        ts_ms: Some(added.ts_ms),
        kind: record.kind().to_owned(),
    }))
}

pub(super) async fn log(mut server: Server, target: &str, flags: &LogFlags) -> Done {
    let LogFlags { follow, tail, json } = *flags;
    let session = match server.agent_session(target).await? {
        Ok(session) => session,
        Err(why) => return Ok(no(&server, "agent log", &why)),
    };
    let mut kept = Vec::new();
    let mut reader = Reader::new(&session, tail, |record| {
        if json && !follow {
            kept.push(record);
        } else {
            print(&record, json);
        }
    });
    // Ctrl-C is a clean stop, as for `watch`.
    let end = tokio::select! {
        end = reader.run(&mut server, follow) => end?,
        _ = tokio::signal::ctrl_c() => End::Stopped,
    };
    let about = reader.about.take();
    match end {
        End::Read | End::Closed | End::Stopped => {}
        End::Disconnected => {
            error!("server closed the connection while following {target}");
            return Ok(ExitCode::from(EXIT_FAILURE));
        }
        End::Lost { after, next } => {
            error!(
                "{target} evicted records {}..{next} before this follower read them; rerun to \
                 read what is retained",
                after.saturating_add(1)
            );
            return Ok(ExitCode::from(EXIT_FAILURE));
        }
    }
    if !json || follow {
        return Ok(ExitCode::SUCCESS);
    }
    let (provider, native_id) = about.map_or((None, None), |about| {
        (Some(about.provider), about.native_id)
    });
    Ok(crate::output::json(&AgentLogDocument {
        schema_version: V1,
        resource: address(&session.at),
        parent: session.host.as_ref().map(|(_, at)| address(at)),
        provider,
        native_id,
        records: kept,
    }))
}

fn print(record: &AgentEventRecord, json: bool) {
    if json {
        match serde_json::to_string(record) {
            Ok(line) => outln!("{line}"),
            Err(why) => error!("could not render record: {why}"),
        }
        return;
    }
    outln!(
        "{}\t{}\t{}\t{}",
        record.seq,
        record.ts_ms,
        record.kind,
        serde_json::to_string(&record.data).unwrap_or_default()
    );
}

fn gone() -> Refusal {
    Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE)
}

pub(super) fn is_missing(why: &LinkError) -> bool {
    matches!(why, LinkError::Refused(no) if no.code == ErrorCode::NotFound)
}

fn wrong_kind(block: &Block, expected: &'static str) -> AgentSessionError {
    let actual = if is_session(block) {
        AGENT_SESSION.to_owned()
    } else {
        block.made_by.flavor.to_string()
    };
    AgentSessionError::WrongKind {
        resource: id_of(block),
        expected,
        actual,
    }
}

/// The key of a block, and that of its session, whose records are read.
async fn watched(
    server: &mut Server,
    found: &wire::Match,
) -> Result<(BlockKey, phux_core::SessionKey), Refusal> {
    let session = same(&found.session).map_err(LinkError::from)?;
    let key = same(&found.block.block).map_err(LinkError::from)?;
    server.link.watch(session).await?;
    Ok((key, session))
}

/// The sessions of agents in a block.
fn sessions_of(view: &SessionView, host: BlockKey) -> Vec<&Block> {
    let bound = |block: &&Block| block.bound_to == Some(host) && is_session(block);
    let mut found: Vec<_> = view.blocks().filter(bound).collect();
    found.sort_by_key(|block| block.alias);
    found
}

/// What the first agent in a block says that it is, `but` for one. Another
/// that it runs for a while, as a tool, does not take its place, and one from
/// before the block's program was started again is gone.
fn first_in(view: &SessionView, host: BlockKey, but: Option<BlockKey>) -> Option<About> {
    let since = view.block(host)?.run.as_ref()?.started;
    let sessions = sessions_of(view, host).into_iter();
    let mut sessions = sessions.filter(|session| {
        let run = session.run.as_ref();
        Some(session.key) != but && run.is_some_and(|run| run.started >= since)
    });
    sessions.find_map(|session| {
        let about = detail_of(view, session.key)?.about;
        about.native_id.is_some().then_some(about)
    })
}

/// What a session says of itself.
fn detail_of(view: &SessionView, session: BlockKey) -> Option<Detail> {
    let status = view.live_of(session)?.status.as_ref()?;
    serde_json::from_value(status.detail.clone()?).ok()
}

/// The session of the agent in a block, when it has one, and what that says it
/// does.
pub(super) fn session_in(
    view: &SessionView,
    host: BlockKey,
) -> Option<(AgentSessionJson, Activity)> {
    let sessions = sessions_of(view, host);
    let [only] = sessions.as_slice() else {
        return None;
    };
    let Detail {
        about, activity, ..
    } = detail_of(view, only.key)?;
    let session = AgentSessionJson {
        resource: only.alias.to_string(),
        provider: about.provider,
        native_id: about.native_id,
    };
    Some((session, same(&activity).ok()?))
}

/// `block` if it is a session, or the only one that is bound to it.
fn the_session<'a>(
    view: &'a SessionView,
    block: &'a Block,
) -> Result<&'a Block, AgentSessionError> {
    if is_session(block) {
        return Ok(block);
    }
    if !block.facts.can_be_bound_to {
        return Err(wrong_kind(block, AGENT_SESSION));
    }
    let terminal = id_of(block);
    match sessions_of(view, block.key).as_slice() {
        [only] => Ok(only),
        [] => Err(AgentSessionError::NoSession { terminal }),
        several => Err(AgentSessionError::AmbiguousSession {
            terminal,
            candidates: several.iter().map(|one| id_of(one)).collect(),
        }),
    }
}

fn why_over(outcome: Option<&Known<Outcome>>) -> String {
    match outcome.and_then(Known::known) {
        Some(Outcome::NotStarted { stage, .. }) => stage.clone(),
        _ => "it has just ended".to_owned(),
    }
}

impl Server {
    /// Wait until a session was started, and say how far it got when it was not.
    async fn not_started(&mut self, session: BlockKey) -> Result<Option<String>, Refusal> {
        loop {
            let view = self.view()?;
            let run = view.block(session).and_then(|block| block.run.as_deref());
            match run.map(|run| run.state) {
                Some(RunState::Starting) | None => {}
                Some(RunState::Failed | RunState::Ended) => {
                    return Ok(Some(why_over(run.and_then(|run| run.outcome.as_ref()))));
                }
                Some(RunState::Running | RunState::Stopping | RunState::Lost) => return Ok(None),
            }
            // Before it is heard of, it is in neither.
            if let Some(left) = view.left().iter().find(|left| left.block == session) {
                let Known::Known(LeftWhy::Ended { outcome }) = &left.why else {
                    return Ok(Some("somebody closed it".to_owned()));
                };
                return Ok(Some(why_over(Some(outcome))));
            }
            self.link.next().await?;
        }
    }

    /// The agent's session a target means: itself, or the only one in the block
    /// that it names.
    async fn agent_session(
        &mut self,
        target: &str,
    ) -> Result<Result<Found, AgentSessionError>, Refusal> {
        let found = self.block(target).await?;
        let (key, _) = watched(self, &found).await?;
        let view = self.view()?;
        let session = match the_session(view, view.block(key).ok_or_else(gone)?) {
            Ok(session) => session,
            Err(why) => return Ok(Err(why)),
        };
        let host = session.bound_to.and_then(|host| view.block(host));
        Ok(Ok(Found {
            block: self.link.block(session.key)?,
            key: session.key,
            at: id_of(session),
            host: host.map(|host| (host.key, id_of(host))),
        }))
    }

    /// Add one record. A server that is replaced just then is asked again, and
    /// has it only once.
    async fn add(
        &mut self,
        session: &Found,
        record: &EmitRecord,
    ) -> Result<Result<Added, AgentSessionError>, Refusal> {
        let operation = wire::OperationId::from_bytes(*Uuid::new_v4().as_bytes());
        let mut is_first = true;
        loop {
            let args = wire::Opaque::new(RECORDS, record.encode_line());
            let call = self.link.call_block_as(operation, session.block, ADD, args);
            let no = match call.await {
                Ok(answer) => return Ok(Ok(read_json(&answer)?)),
                Err(why) if why.is_lost() && is_first => {
                    is_first = false;
                    self.again().await?;
                    continue;
                }
                Err(LinkError::Refused(no)) => no,
                Err(why) => return Err(why.into()),
            };
            return match no.code {
                ErrorCode::InvalidCommand => Ok(Err(refused(no.message))),
                ErrorCode::PermissionDenied => Ok(Err(AgentSessionError::NotProducer {
                    resource: session.at.clone(),
                    message: no.message,
                })),
                _ => Err(LinkError::Refused(no).into()),
            };
        }
    }

    /// Tell the block that the agent runs in which conversation it has, or has
    /// no more, so that it goes on with that one after the server was stopped.
    /// Not every kind of block keeps this.
    async fn talks(&mut self, host: BlockKey, about: &About, closed: bool) -> Result<(), Refusal> {
        let Some(native_id) = about.native_id.clone() else {
            return Ok(());
        };
        let said = Conversation {
            provider: about.provider.clone(),
            native_id,
            closed,
        };
        let args = json(CONVERSATION_ARGS, &said)?;
        let host = self.link.block(host)?;
        // At the end of a session its agent is often gone already.
        if let Err(why) = self.link.call_block(host, CONVERSATION, args, false).await
            && !closed
            && !is_missing(&why)
        {
            warn!("the session is open, but its pane does not keep its conversation: {why}");
        }
        Ok(())
    }

    /// Let the block that the agent runs in tell what the record asks, if it is
    /// of a kind that takes this. The agent shows it in a dialog of its own. The
    /// record is kept either way.
    async fn tell_host(&mut self, session: &Found, added: &Added) -> Result<(), Refusal> {
        let Some((host, _)) = &session.host else {
            return Ok(());
        };
        let Some(asked) = &added.asks else {
            return Ok(());
        };
        let args = json(ASK_ARGS, asked)?;
        let host = self.link.block(*host)?;
        // It is refused while somebody waits for the answer to another question.
        let is_refused = |why: &LinkError| matches!(why, LinkError::Refused(no) if no.code == ErrorCode::InvalidCommand);
        if let Err(why) = self.link.call_block(host, ASK, args, false).await
            && !is_missing(&why)
            && !is_refused(&why)
        {
            warn!("the record is kept, but its pane does not ask it: {why}");
        }
        Ok(())
    }
}

/// Why a session did not take a record: its creator says in the first word
/// which kind of reason it is.
fn refused(why: String) -> AgentSessionError {
    if let Some(why) = why.strip_prefix("record_invalid: ") {
        return AgentSessionError::RecordInvalid(why.to_owned());
    }
    if let Some(why) = why.strip_prefix("overflow: ") {
        return AgentSessionError::Overflow(why.to_owned());
    }
    AgentSessionError::Refused(why)
}
