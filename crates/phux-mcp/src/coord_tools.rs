//! Agent coordination over MCP (ADR-0187): `phux_mail_send`,
//! `phux_mail_read`, `phux_mail_ack`, `phux_claim_take`,
//! `phux_claim_renew`, `phux_claim_release`, and `phux_claim_list`.
//!
//! Each calls this host's work store in-process through
//! [`phux_work::Client`], or its hub's when this host joined one
//! ([`phux_client::hub_mail`]), and returns the same `phux.coord/v1`
//! document as the CLI verb it mirrors. The adapter runs in the agent's pane, so it speaks as
//! that pane unless `as` says otherwise ([`phux_client::own_pane::Caller`]).

use phux_client::own_pane::{self, Caller, OwnPane, Refused};
use phux_client::recovery::{EffectCertainty, NextAction, Recovery, ScopeKind};
use std::path::Path;

use phux_work::{
    AckMail, ClaimFilter, ClaimListDocument, ClaimListRequest, ClaimReleaseDocument,
    ClaimReleaseRequest, ClaimRenewDocument, ClaimRenewRequest, ClaimTakeDocument,
    ClaimTakeRequest, Client, CoordSchema, DEFAULT_CLAIM_SECS, Endpoint, Launcher, MailAckDocument,
    MailAckRequest, MailReadDocument, MailReadRequest, MailSendDocument, MailSendRequest, OpaqueId,
    OperationId, ReadMail, ReleaseClaim, RenewClaim, SendMail, TakeClaim, WorkStoreScope,
    claim_path,
};
use serde_json::{Value, json};

use crate::cli_tools::typed_args;
use crate::tools::{ToolError, ToolFuture, ToolSpec};

mod schemas;

/// Schema of every coordination document.
const SCHEMA: &str = "phux.coord/v1";

/// The coordination tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::by_name("phux_mail_send", schemas::mail_send_schema, boxed_call),
    ToolSpec::by_name("phux_mail_read", schemas::mail_read_schema, boxed_call),
    ToolSpec::by_name("phux_mail_ack", schemas::mail_ack_schema, boxed_call),
    ToolSpec::by_name("phux_claim_take", schemas::claim_take_schema, boxed_call),
    ToolSpec::by_name("phux_claim_renew", schemas::claim_renew_schema, boxed_call),
    ToolSpec::by_name(
        "phux_claim_release",
        schemas::claim_release_schema,
        boxed_call,
    ),
    ToolSpec::by_name("phux_claim_list", schemas::claim_list_schema, boxed_call),
];

/// [`call`], boxed for the registry.
fn boxed_call<'a>(name: &'static str, args: &'a Value) -> ToolFuture<'a> {
    Box::pin(call(name, args))
}

/// Dispatch one coordination call.
///
/// # Errors
///
/// An unknown name, a malformed argument, or the store's refusal, carrying
/// the CLI's `phux.coord/v1` error document.
async fn call(name: &str, args: &Value) -> Result<Value, ToolError> {
    let mut who = Who::new(own_pane::resolve_ambient);
    let operation = Operation::parse(name, args, &mut who)?;
    let client = if matches!(
        operation,
        Operation::Send(_) | Operation::Read(_) | Operation::Ack(_)
    ) {
        mail_store(args["conversation_record"].as_str())?
    } else {
        store()?
    };
    let mut document = tokio::task::spawn_blocking(move || operation.run(&client))
        .await
        .map_err(|err| ToolError::new(format!("work store call did not finish: {err}")))??;
    if let Some(note) = who.note {
        document["identity_note"] = format!("{note}. Pass `as` to say who you are").into();
    }
    Ok(document)
}

/// Who a call speaks as, and the doubt its result carries.
struct Who {
    own_pane: fn() -> OwnPane,
    note: Option<String>,
}

impl Who {
    const fn new(own_pane: fn() -> OwnPane) -> Self {
        Self {
            own_pane,
            note: None,
        }
    }

    /// The sender of a message.
    fn sender(&mut self, explicit: Option<&str>) -> Result<String, ToolError> {
        self.settle(Ok(Caller::new(explicit, self.own_pane)))
    }

    /// The owner of an inbox a call reads or changes, or of a claim.
    fn owner(&mut self, explicit: Option<&str>) -> Result<String, ToolError> {
        self.settle(Caller::new(explicit, self.own_pane).checked())
    }

    fn settle(&mut self, caller: Result<Caller, Refused>) -> Result<String, ToolError> {
        let caller = caller
            .map_err(|refused| crate::tools::refusal_error(&refused.refusal, refused.exit))?;
        self.note = caller.note();
        Ok(caller.address)
    }
}

/// A shared MCP host must receive the conversation explicitly, not inherit
/// whichever TUI's environment happened to start its background process.
fn mail_record(
    record: Option<&str>,
) -> Result<Option<phux_client::conversation::Conversation>, ToolError> {
    record
        .map(|path| phux_client::conversation::load_path(Path::new(path)).map_err(ToolError::new))
        .transpose()
}

fn mail_store(record: Option<&str>) -> Result<Client, ToolError> {
    let Some(chat) = mail_record(record)? else {
        return store();
    };
    let phux_client::conversation::ConversationRoute::Hub { entry, .. } = chat.route;
    let link = phux_client::hub_mail::HubLink::from_entry(&entry).map_err(ToolError::new)?;
    Ok(Client::remote(std::sync::Arc::new(link)))
}

/// Who a mail call says it is: `as`, else the conversation's inbox. `None`
/// leaves it to the adapter's pane.
fn mail_me(r#as: Option<&str>, record: Option<&str>) -> Result<Option<String>, ToolError> {
    if let Some(explicit) = r#as {
        return Ok(Some(explicit.to_owned()));
    }
    Ok(mail_record(record)?.map(|chat| chat.local_address))
}

/// The hub's work store when this host joined one, else this host's,
/// starting its keeper with the `phux` binary when none answers, exactly as
/// the CLI does.
fn store() -> Result<Client, ToolError> {
    match phux_client::hub_mail::hub_link() {
        Ok(Some(link)) => return Ok(Client::remote(std::sync::Arc::new(link))),
        Ok(None) => {}
        Err(err) => return Err(ToolError::new(err)),
    }
    let endpoint = Endpoint::new(
        &phux_config::instance::state_dir(),
        &phux_config::instance::runtime_dir(),
    );
    let log = endpoint.store.parent().map(|dir| dir.join("keeper.log"));
    let launcher = Launcher {
        program: crate::cli_adapter::phux_program().into(),
        args: vec!["mission".into(), "keeper".into()],
        log,
    };
    Ok(Client::new(endpoint, Some(launcher)))
}

/// One validated call, ready to run against the store.
#[derive(Debug)]
enum Operation {
    Send(SendMail),
    Read(ReadMail),
    Ack(AckMail),
    Take(TakeClaim),
    Renew(RenewClaim),
    Release(ReleaseClaim),
    List(ClaimFilter),
}

impl Operation {
    fn parse(name: &str, args: &Value, who: &mut Who) -> Result<Self, ToolError> {
        match name {
            "phux_mail_send" => mail_send(args, who),
            "phux_mail_read" => mail_read(args, who),
            "phux_mail_ack" => mail_ack(args, who),
            "phux_claim_take" => claim_take(args, who),
            "phux_claim_renew" => claim_renew(args, who),
            "phux_claim_release" => claim_release(args, who),
            "phux_claim_list" => claim_list(args),
            other => Err(ToolError::new(format!(
                "unknown coordination tool: {other}"
            ))),
        }
    }

    fn run(self, client: &Client) -> Result<Value, ToolError> {
        let operation = match &self {
            Self::Send(request) => Some(request.operation_id),
            _ => None,
        };
        let document = match self {
            Self::Send(request) => {
                let operation_id = request.operation_id;
                client.send_mail(request).map(|sent| {
                    json!(MailSendDocument {
                        schema: CoordSchema::V1,
                        mail: sent.mail,
                        operation_id,
                        scope: WorkStoreScope {},
                        replayed: sent.idempotent_replay,
                    })
                })
            }
            Self::Read(request) => {
                let reader = request.reader.clone();
                client.read_mail(request).map(|mail| {
                    json!(MailReadDocument {
                        schema: CoordSchema::V1,
                        reader,
                        mail
                    })
                })
            }
            Self::Ack(request) => client.ack_mail(request).map(|mail| {
                json!(MailAckDocument {
                    schema: CoordSchema::V1,
                    mail
                })
            }),
            Self::Take(request) => {
                let holder = request.holder.clone();
                client.take_claim(request).map(|claim| {
                    json!(ClaimTakeDocument {
                        schema: CoordSchema::V1,
                        holder,
                        claim
                    })
                })
            }
            Self::Renew(request) => {
                let holder = request.holder.clone();
                client.renew_claim(request).map(|claims| {
                    json!(ClaimRenewDocument {
                        schema: CoordSchema::V1,
                        holder,
                        claims
                    })
                })
            }
            Self::Release(request) => {
                let holder = request.holder.clone();
                client.release_claim(request).map(|released| {
                    json!(ClaimReleaseDocument {
                        schema: CoordSchema::V1,
                        holder,
                        released
                    })
                })
            }
            Self::List(filter) => client.claims(filter).map(|claims| {
                json!(ClaimListDocument {
                    schema: CoordSchema::V1,
                    claims
                })
            }),
        };
        document.map_err(|err| {
            let error = failure(&err);
            let Some(operation) = operation else {
                return error;
            };
            let certainty = if err.write_outcome_unknown() {
                EffectCertainty::Unknown
            } else {
                EffectCertainty::NotApplied
            };
            let recovery = Recovery::new(
                ScopeKind::WorkStore,
                Some(operation.to_hex()),
                certainty,
                NextAction::Reconcile,
            );
            let mut document = error.document();
            document["error"]["recovery"] = json!(recovery);
            ToolError::with_document(error.to_string(), document)
        })
    }
}

/// The CLI's error document for `err`: the same code, remedy and exit.
fn failure(err: &phux_work::Error) -> ToolError {
    use phux_work::Error;
    let retry = "retry; if it persists, check `keeper.log` beside the work store";
    let (code, exit, remedy) = match err {
        Error::NoMail { .. } => (
            "mail_not_found",
            1,
            "check the id with `phux mail read --all`",
        ),
        Error::NoClaim { .. } => (
            "claim_not_found",
            1,
            "inspect `phux claim list`; acquire anew rather than renewing an expired receipt. \
             If another address took it, such as the pane this agent has left, pass it as `as`",
        ),
        Error::OperationConflict { .. } => (
            "mission_operation_conflict",
            1,
            "inspect the original operation; use a new id only for a deliberately different write",
        ),
        Error::UnsupportedSchema { .. } => (
            "mission_unsupported_schema",
            1,
            "this binary reads mission schema version 2 only",
        ),
        Error::Busy => ("mission_busy", 1, retry),
        Error::OtherBuild { .. } => (
            "mission_busy",
            1,
            "restart the programs that still run the older phux, then retry; repeating this is safe",
        ),
        Error::Keeper(_) => (
            "mission_store",
            1,
            "the write may have committed; reconcile before retrying. For mail, keep operation_id and identical arguments in the same work store; never blindly use a fresh durable id. Check keeper.log beside the work store",
        ),
        Error::InvalidAlias(_)
        | Error::InvalidOperationId(_)
        | Error::InvalidRepo(_)
        | Error::InvalidText { .. }
        | Error::EmptyEdit => (
            "usage_error",
            2,
            "run `phux mail --help` or `phux claim --help` for usage",
        ),
        _ => ("mission_store", 1, "check permissions on the work store"),
    };
    let message = err.to_string();
    let document = json!({
        "schema": SCHEMA,
        "schema_version": 1,
        "error": {"code": code, "message": message},
        "remedy": remedy,
        "exit_code": exit,
    });
    ToolError::with_document(message, document)
}

/// A fence as the store keys it. The schema admits only 1..=`i64::MAX`.
const fn fence(fence: i64) -> u64 {
    fence.unsigned_abs()
}

fn mail_send(args: &Value, who: &mut Who) -> Result<Operation, ToolError> {
    let request = typed_args::<MailSendRequest>(args)?;
    let operation_id = request
        .operation_id
        .as_deref()
        .map_or_else(OperationId::generate, OperationId::parse)
        .map_err(|err| failure(&err))?;
    Ok(Operation::Send(SendMail {
        from: who.sender(
            mail_me(
                request.r#as.as_deref(),
                request.conversation_record.as_deref(),
            )?
            .as_deref(),
        )?,
        thread: request.thread,
        to: request.to,
        body: request.message,
        operation_id,
    }))
}

fn mail_read(args: &Value, who: &mut Who) -> Result<Operation, ToolError> {
    let request = typed_args::<MailReadRequest>(args)?;
    Ok(Operation::Read(ReadMail {
        reader: who.owner(
            mail_me(
                request.r#as.as_deref(),
                request.conversation_record.as_deref(),
            )?
            .as_deref(),
        )?,
        thread: request.thread,
        all: request.all,
        mark_read: !request.peek,
        limit: 0,
    }))
}

fn mail_ack(args: &Value, who: &mut Who) -> Result<Operation, ToolError> {
    let request = typed_args::<MailAckRequest>(args)?;
    let id: OpaqueId = serde_json::from_value(Value::from(request.id.as_str())).map_err(|_| {
        ToolError::new(format!(
            "not a message id: {}; use the 32 hex digits phux_mail_read returns",
            request.id
        ))
    })?;
    Ok(Operation::Ack(AckMail {
        reader: who.owner(
            mail_me(
                request.r#as.as_deref(),
                request.conversation_record.as_deref(),
            )?
            .as_deref(),
        )?,
        id,
    }))
}

fn claim_take(args: &Value, who: &mut Who) -> Result<Operation, ToolError> {
    let request = typed_args::<ClaimTakeRequest>(args)?;
    if request.paths.is_empty() {
        return Err(ToolError::new("`paths` names at least one path"));
    }
    Ok(Operation::Take(TakeClaim {
        holder: who.owner(request.r#as.as_deref())?,
        paths: request
            .paths
            .iter()
            .map(|path| absolute(path))
            .collect::<Result<_, _>>()?,
        exclusive: !request.shared,
        ttl_secs: request.ttl_secs.unwrap_or(DEFAULT_CLAIM_SECS),
        note: request.note.unwrap_or_default(),
    }))
}

fn claim_renew(args: &Value, who: &mut Who) -> Result<Operation, ToolError> {
    let request = typed_args::<ClaimRenewRequest>(args)?;
    Ok(Operation::Renew(RenewClaim {
        holder: who.owner(request.r#as.as_deref())?,
        fence: fence(request.fence),
        ttl_secs: request.ttl_secs.unwrap_or(DEFAULT_CLAIM_SECS),
    }))
}

fn claim_release(args: &Value, who: &mut Who) -> Result<Operation, ToolError> {
    let request = typed_args::<ClaimReleaseRequest>(args)?;
    Ok(Operation::Release(ReleaseClaim {
        holder: who.owner(request.r#as.as_deref())?,
        fence: fence(request.fence),
    }))
}

fn claim_list(args: &Value) -> Result<Operation, ToolError> {
    let request = typed_args::<ClaimListRequest>(args)?;
    Ok(Operation::List(ClaimFilter {
        path: request.path.as_deref().map(absolute).transpose()?,
        holder: request.holder,
    }))
}

/// A claimed path, normalized. The adapter's working directory is not the
/// agent's, so a relative path would claim the wrong place.
fn absolute(path: &str) -> Result<String, ToolError> {
    claim_path(Path::new(path)).ok_or_else(|| {
        ToolError::new(format!(
            "`{path}` is relative; pass an absolute path, since this adapter's working directory is not yours"
        ))
    })
}

#[cfg(test)]
mod tests;
