//! Local decisions. The event at the highest revision is the item; there is
//! no mutable copy to reconcile after a crash. Live grants stay in the server.

use rusqlite::{Connection, OptionalExtension as _, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Address, Error, OpaqueId, OperationId, SendMail, Store};

mod read;
#[cfg(test)]
mod tests;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS decision_event (
 seq INTEGER PRIMARY KEY AUTOINCREMENT,
 id TEXT NOT NULL, revision INTEGER NOT NULL, source TEXT NOT NULL,
 actor TEXT NOT NULL, action TEXT NOT NULL, request_id TEXT,
 request TEXT NOT NULL, item TEXT NOT NULL,
 UNIQUE(id,revision), UNIQUE(actor,request_id)
);
CREATE INDEX IF NOT EXISTS decision_source ON decision_event(source, revision);
CREATE TEMP TABLE IF NOT EXISTS decision_instance AS SELECT hex(randomblob(16)) AS nonce;
CREATE TEMP VIEW IF NOT EXISTS decision_ask AS
 SELECT id,thread,body,created_at FROM main.mail WHERE thread GLOB 'ask-?*';
CREATE TEMP TRIGGER IF NOT EXISTS decision_mail_arrived AFTER INSERT ON main.mail_delivery
WHEN EXISTS (SELECT 1 FROM decision_ask WHERE id=new.mail_id) BEGIN
 INSERT INTO decision_event(id,revision,source,actor,action,request,item)
 VALUES ('mail:'||lower(hex(new.mail_id))||':'||new.recipient_key,1,'mail',new.recipient_key,'mail_arrived','{}','null');
END;
";

/// A source's display context. Never used as authority to send input.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    /// Origin machine.
    pub host: String,
    /// Session selector.
    pub session: Option<String>,
    /// Exact terminal selector.
    pub pane: Option<String>,
    /// Checkout path.
    pub worktree: Option<String>,
    /// Producer integration.
    pub harness: Option<String>,
}

/// Renderable, inert decision content.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Payload {
    /// Select one exact label.
    Choice {
        /// Available labels.
        choices: Vec<String>,
    },
    /// Written reply.
    FreeText {
        /// Question.
        prompt: String,
    },
    /// A server-owned hold, only projected by the live adapter.
    Approval {
        /// Native hold identifier.
        approval_id: String,
    },
    /// Review a patch.
    Diff {
        /// Patch reference.
        artifact: String,
    },
    /// Compare two revisions.
    Preview {
        /// Original content.
        before: String,
        /// Proposed content.
        after: String,
    },
    /// Review structured data.
    Table {
        /// Header labels.
        columns: Vec<String>,
        /// Cells in header order.
        rows: Vec<Vec<String>>,
    },
}

/// Lifecycle of a suspended decision.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Awaiting a human.
    NeedsYou,
    /// Feedback committed to the producer's inbox.
    InProgress,
    /// Answered.
    Resolved,
    /// Parked by the user.
    Deferred,
}

/// Typed action vocabulary shared with live adapters.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Accept a proposal.
    Approve,
    /// Reject a proposal.
    Deny,
    /// Select a label.
    Choose,
    /// Accept a native patch.
    Apply,
    /// Supply a written answer.
    Answer,
    /// Close without an answer.
    Resolve,
    /// Send rework feedback.
    Steer,
    /// Park.
    Defer,
    /// Restore a reversible transition.
    Undo,
}

/// Describes a command; never itself a grant.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Capability {
    /// Command.
    pub action: Action,
    /// Required capabilities.
    pub needs: Vec<String>,
    /// Possible refusals.
    pub fails: Vec<String>,
}

/// Producer submission.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Put {
    /// Stable identity of the ask.
    pub source: String,
    /// Increasing producer generation.
    pub source_revision: u64,
    /// Short summary.
    pub title: String,
    /// Content.
    pub payload: Payload,
    /// Related references.
    #[serde(default)]
    pub artifacts: Vec<String>,
    /// Higher ranks first.
    pub urgency: u8,
    /// Display context.
    pub provenance: Provenance,
    /// Required on replacement.
    pub expected_revision: Option<u64>,
}

/// One decision snapshot.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Decision {
    /// Stable keeper id.
    pub id: String,
    /// Stable producer identifier.
    pub source: String,
    /// Producer generation.
    pub source_revision: u64,
    /// Monotone compare-and-swap fence.
    pub revision: u64,
    /// Current lifecycle.
    pub state: State,
    /// Short summary.
    pub title: String,
    /// Content.
    pub payload: Payload,
    /// Related references.
    pub artifacts: Vec<String>,
    /// Higher ranks first.
    pub urgency: u8,
    /// Display context.
    pub provenance: Provenance,
    /// Available operations.
    pub actions: Vec<Capability>,
    /// First publication.
    pub created_at_ms: u64,
    /// Last transition.
    pub updated_at_ms: u64,
    /// Reply or feedback.
    pub value: Option<String>,
}

/// Merge native projections using the same order as keeper pagination.
pub fn rank(items: &mut [Decision]) {
    items.sort_unstable_by(|a, b| {
        b.urgency
            .cmp(&a.urgency)
            .then_with(|| a.created_at_ms.cmp(&b.created_at_ms))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// A compare-and-swap command.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Act {
    /// Target.
    pub id: String,
    /// Observed revision.
    pub expected_revision: u64,
    /// Actor-local replay key.
    pub request_id: String,
    /// Requested operation.
    pub action: Action,
    /// Choice, answer or feedback.
    pub value: Option<String>,
}

fn invalid(reason: &str) -> Error {
    Error::invalid_text("decision", reason)
}

fn now() -> u64 {
    jiff::Timestamp::now().as_millisecond().unsigned_abs()
}

impl Store {
    pub(crate) fn decision(
        &mut self,
        actor: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, Error> {
        let address = Address::parse(actor)?;
        if address.host().is_some() {
            return Err(invalid("local actors only"));
        }
        let actor = address.key();
        if serde_json::to_vec(&params)?.len() > 24 * 1024 {
            return Err(invalid("request exceeds 24 KiB"));
        }
        let tx = self.conn.transaction()?;
        let mut item = match method {
            "decision.put" => put(&tx, actor, serde_json::from_value(params)?)?,
            "decision.act" => act(&tx, actor, &serde_json::from_value(params)?)?,
            "decision.get" => read::get(&tx, actor, &params)?,
            "decision.list" => return read::list(&tx, actor, params),
            "decision.events" => return read::events(&tx, actor, params),
            _ => return Err(invalid("unknown method")),
        };
        if item.actions.iter().any(|cap| cap.action == Action::Approve)
            && producer(&tx, &item.id)? == actor
        {
            hide_approval(&mut item);
        }
        tx.commit()?;
        Ok(json!({"schema_version":1,"item":item}))
    }
}

fn hide_approval(item: &mut Decision) {
    item.actions.retain(|cap| cap.action != Action::Approve);
}

fn producer(conn: &Connection, id: &str) -> Result<String, Error> {
    Ok(conn.query_row(
        "SELECT actor FROM decision_event WHERE id=? AND revision=1",
        [id],
        |r| r.get(0),
    )?)
}

fn append(
    tx: &Transaction<'_>,
    actor: &str,
    action: &str,
    key: Option<&str>,
    request: &str,
    item: &Decision,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO decision_event(id,revision,source,actor,action,request_id,request,item)
        VALUES(?,?,?,?,?,?,?,?)",
        params![
            item.id,
            sql_revision(item.revision)?,
            item.source,
            actor,
            action,
            key,
            request,
            serde_json::to_string(item)?
        ],
    )?;
    Ok(())
}

fn put(tx: &Transaction<'_>, actor: &str, input: Put) -> Result<Decision, Error> {
    validate(&input)?;
    let request = serde_json::to_string(&input)?;
    let previous = tx
        .query_row(
            "SELECT max(request=?),id FROM decision_event
             WHERE source=? AND actor=? AND action='put' GROUP BY id",
            params![request, input.source, actor],
            |row| Ok((row.get::<_, bool>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let time = now();
    let (id, revision, created_at_ms) = if let Some((replay, id)) = previous {
        let current = snapshot(tx, &id, None)?;
        if replay {
            return Ok(current);
        }
        (
            id,
            requeue_revision(&current, &input)?,
            current.created_at_ms,
        )
    } else {
        if input.expected_revision.is_some() {
            return Err(invalid("unknown source"));
        }
        (OpaqueId::generate()?.to_hex(), 1, time)
    };
    let item = Decision {
        id,
        revision,
        created_at_ms,
        updated_at_ms: time,
        state: State::NeedsYou,
        source: input.source,
        source_revision: input.source_revision,
        title: input.title,
        actions: capabilities(&input.payload),
        payload: input.payload,
        artifacts: input.artifacts,
        urgency: input.urgency,
        provenance: input.provenance,
        value: None,
    };
    append(tx, actor, "put", None, &request, &item)?;
    Ok(item)
}

fn requeue_revision(current: &Decision, input: &Put) -> Result<u64, Error> {
    if current.state != State::InProgress
        || input.expected_revision != Some(current.revision)
        || input.source_revision <= current.source_revision
    {
        return Err(invalid("stale revision"));
    }
    crate::store::bump(current.revision)
}

fn validate(input: &Put) -> Result<(), Error> {
    if input.source.trim().is_empty()
        || input.title.trim().is_empty()
        || input.provenance.host.trim().is_empty()
    {
        return Err(invalid("source, title and host required"));
    }
    if input.source.len() > 512 || input.source.chars().any(char::is_control) {
        return Err(invalid("invalid source"));
    }
    if input.source == "mail"
        || input.source.starts_with("live:")
        || input.source.starts_with("mail:")
        || matches!(input.payload, Payload::Approval { .. })
    {
        return Err(invalid("reserved native source"));
    }
    validate_payload(&input.payload)
}

fn validate_payload(payload: &Payload) -> Result<(), Error> {
    if let Payload::Table { columns, rows } = payload
        && (columns.is_empty() || rows.iter().any(|r| r.len() != columns.len()))
    {
        return Err(invalid("expected rectangular table"));
    }
    if let Payload::Choice { choices } = payload {
        let unique: std::collections::HashSet<_> = choices.iter().collect();
        if choices.is_empty()
            || unique.len() != choices.len()
            || choices.iter().any(|c| c.trim().is_empty())
        {
            return Err(invalid("expected distinct nonempty choices"));
        }
    }
    Ok(())
}

fn capability(action: Action) -> Capability {
    Capability {
        action,
        needs: vec![
            if action == Action::Steer {
                "mail.send"
            } else {
                "decision.act"
            }
            .into(),
        ],
        fails: vec!["stale_revision".into(), "invalid_action".into()],
    }
}

fn capabilities(payload: &Payload) -> Vec<Capability> {
    let mut actions = match payload {
        Payload::Choice { .. } => vec![Action::Choose],
        Payload::FreeText { .. } => vec![Action::Answer],
        Payload::Approval { .. } => return Vec::new(),
        _ => vec![Action::Approve, Action::Deny],
    };
    actions.extend([Action::Resolve, Action::Steer, Action::Defer]);
    actions.into_iter().map(capability).collect()
}

fn sql_revision(revision: u64) -> Result<i64, Error> {
    i64::try_from(revision).map_err(|_| invalid("revision overflow"))
}

fn snapshot(conn: &Connection, id: &str, revision: Option<u64>) -> Result<Decision, Error> {
    let text: String = conn
        .query_row(
            "SELECT item FROM decision_event WHERE id=?1 AND (?2 IS NULL OR revision=?2)
         ORDER BY revision DESC LIMIT 1",
            params![id, revision.map(sql_revision).transpose()?],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| invalid("unknown item"))?;
    Ok(serde_json::from_str(&text)?)
}

fn replay_act(
    tx: &Transaction<'_>,
    actor: &str,
    cmd: &Act,
    request: &str,
) -> Result<Option<Decision>, Error> {
    if cmd.id.starts_with("mail:") {
        return Err(invalid("mail is read-only"));
    }
    if cmd.request_id.trim().is_empty() {
        return Err(invalid("request_id required"));
    }
    if let Some((prior, result)) = tx
        .query_row(
            "SELECT request,item FROM decision_event WHERE actor=? AND request_id=?",
            params![actor, cmd.request_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    {
        if request != prior {
            return Err(invalid("request_id conflict"));
        }
        return Ok(Some(serde_json::from_str(&result)?));
    }
    Ok(None)
}

fn actionable(tx: &Transaction<'_>, actor: &str, cmd: &Act) -> Result<(Decision, String), Error> {
    let item = snapshot(tx, &cmd.id, None)?;
    if item.revision != cmd.expected_revision {
        return Err(invalid("stale revision"));
    }
    if !item.actions.iter().any(|c| c.action == cmd.action) {
        return Err(invalid("action unavailable"));
    }
    let producer = producer(tx, &cmd.id)?;
    if actor == producer && cmd.action == Action::Approve {
        return Err(invalid("self approval"));
    }
    Ok((item, producer))
}

fn act(tx: &Transaction<'_>, actor: &str, cmd: &Act) -> Result<Decision, Error> {
    let request = serde_json::to_string(cmd)?;
    if let Some(item) = replay_act(tx, actor, cmd, &request)? {
        return Ok(item);
    }
    let (mut item, producer) = actionable(tx, actor, cmd)?;
    transition(tx, cmd, &mut item)?;
    notify_producer(tx, actor, &producer, cmd, item.revision)?;
    item.updated_at_ms = now();
    let action = serde_json::to_value(cmd.action)?;
    append(
        tx,
        actor,
        action.as_str().ok_or_else(|| invalid("action"))?,
        Some(&cmd.request_id),
        &request,
        &item,
    )?;
    Ok(item)
}

fn notify_producer(
    tx: &Transaction<'_>,
    actor: &str,
    producer: &str,
    cmd: &Act,
    revision: u64,
) -> Result<(), Error> {
    if matches!(cmd.action, Action::Defer | Action::Undo | Action::Resolve) {
        return Ok(());
    }
    if actor == producer && cmd.action != Action::Steer {
        return Ok(());
    }
    // This receipt describes an inert proposal. It never grants server rights.
    let body = json!({"schema_version":1,"id":cmd.id,"revision":revision,"action":cmd.action,"value":cmd.value});
    Store::insert_mail(
        tx,
        &SendMail {
            thread: format!("decision-{}", cmd.id),
            from: actor.into(),
            to: vec![producer.into()],
            body: body.to_string(),
            operation_id: OperationId::generate()?,
        },
    )?;
    Ok(())
}

fn validate_value(cmd: &Act, payload: &Payload) -> Result<(), Error> {
    let value = cmd.value.as_deref().unwrap_or_default();
    if matches!(cmd.action, Action::Choose | Action::Steer | Action::Answer) != cmd.value.is_some()
        || cmd.value.is_some() && value.trim().is_empty()
    {
        return Err(invalid("unexpected or missing value"));
    }
    if cmd.action == Action::Choose
        && !matches!(payload,Payload::Choice{choices} if choices.iter().any(|c|c==value))
    {
        return Err(invalid("unknown choice"));
    }
    Ok(())
}

fn transition(tx: &Transaction<'_>, cmd: &Act, item: &mut Decision) -> Result<(), Error> {
    validate_value(cmd, &item.payload)?;
    let revision = crate::store::bump(item.revision)?;
    item.value.clone_from(&cmd.value);
    item.actions.clear();
    match cmd.action {
        Action::Undo => *item = snapshot(tx, &item.id, Some(item.revision - 1))?,
        Action::Defer | Action::Resolve => {
            item.state = if cmd.action == Action::Defer {
                State::Deferred
            } else {
                State::Resolved
            };
            item.actions.push(capability(Action::Undo));
        }
        Action::Steer => item.state = State::InProgress,
        _ => item.state = State::Resolved,
    }
    item.revision = revision;
    Ok(())
}
