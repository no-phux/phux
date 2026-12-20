//! Agent coordination over MCP (ADR-0187): `phux_mail_send`,
//! `phux_mail_read`, `phux_mail_ack`, `phux_claim_take`,
//! `phux_claim_renew`, `phux_claim_release`, and `phux_claim_list`.
//!
//! Each calls this host's work store in-process through
//! [`phux_work::Client`], or its hub's when this host joined one
//! ([`phux_client::hub_mail`]), and returns the same `phux.coord/v1`
//! document as the CLI verb it mirrors. The adapter runs in the agent's pane, so it speaks as
//! that pane unless `as` says otherwise ([`phux_work::caller_address`]).

use phux_client::recovery::{EffectCertainty, NextAction, Recovery, ScopeKind};
use std::path::Path;

use phux_work::{
    AckMail, ClaimFilter, ClaimListDocument, ClaimReleaseDocument, ClaimRenewDocument,
    ClaimTakeDocument, Client, CoordSchema, DEFAULT_CLAIM_SECS, Endpoint, Launcher,
    MailAckDocument, MailReadDocument, MailSendDocument, OpaqueId, OperationId, ReadMail,
    ReleaseClaim, RenewClaim, SendMail, TakeClaim, WorkStoreScope, caller_address, claim_path,
};
use serde_json::{Value, json};

use crate::tools::{ToolError, ToolFuture, ToolSpec, strict_object};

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
    let operation = Operation::parse(name, args)?;
    let client = if matches!(
        operation,
        Operation::Send(_) | Operation::Read(_) | Operation::Ack(_)
    ) {
        mail_store(args)?
    } else {
        store()?
    };
    tokio::task::spawn_blocking(move || operation.run(&client))
        .await
        .map_err(|err| ToolError::new(format!("work store call did not finish: {err}")))?
}

/// A shared MCP host must receive the conversation explicitly, not inherit
/// whichever TUI's environment happened to start its background process.
fn mail_record(args: &Value) -> Result<Option<phux_client::conversation::Conversation>, ToolError> {
    string(args, "conversation_record")?
        .map(|path| phux_client::conversation::load_path(Path::new(path)).map_err(ToolError::new))
        .transpose()
}

fn mail_store(args: &Value) -> Result<Client, ToolError> {
    let Some(chat) = mail_record(args)? else {
        return store();
    };
    let phux_client::conversation::ConversationRoute::Hub { entry, .. } = chat.route;
    let link = phux_client::hub_mail::HubLink::from_entry(&entry).map_err(ToolError::new)?;
    Ok(Client::remote(std::sync::Arc::new(link)))
}

fn mail_me(args: &Value) -> Result<String, ToolError> {
    if let Some(explicit) = string(args, "as")? {
        return Ok(explicit.to_owned());
    }
    match mail_record(args)? {
        Some(chat) => Ok(chat.local_address),
        None => me(args),
    }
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
    fn parse(name: &str, args: &Value) -> Result<Self, ToolError> {
        match name {
            "phux_mail_send" => mail_send(args),
            "phux_mail_read" => mail_read(args),
            "phux_mail_ack" => mail_ack(args),
            "phux_claim_take" => claim_take(args),
            "phux_claim_renew" => claim_renew(args),
            "phux_claim_release" => claim_release(args),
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
            "inspect `phux claim list`; acquire anew rather than renewing an expired receipt",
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

fn string<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(ToolError::new(format!("`{key}` must be a string"))),
    }
}

fn strings(args: &Value, key: &str) -> Result<Vec<String>, ToolError> {
    let invalid = || ToolError::new(format!("`{key}` must be an array of strings"));
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned).ok_or_else(invalid))
            .collect(),
        Some(_) => Err(invalid()),
    }
}

fn flag(args: &Value, key: &str) -> Result<bool, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(ToolError::new(format!("`{key}` must be a boolean"))),
    }
}

/// Who this call speaks as: `as`, else the adapter's pane.
fn me(args: &Value) -> Result<String, ToolError> {
    Ok(caller_address(string(args, "as")?))
}

fn ttl(args: &Value) -> Result<u64, ToolError> {
    args.get("ttl_secs").map_or(Ok(DEFAULT_CLAIM_SECS), |ttl| {
        ttl.as_u64()
            .ok_or_else(|| ToolError::new("`ttl_secs` must be a positive integer"))
    })
}

fn fence(args: &Value) -> Result<u64, ToolError> {
    args.get("fence")
        .and_then(Value::as_u64)
        .filter(|fence| *fence > 0 && i64::try_from(*fence).is_ok())
        .ok_or_else(|| {
            ToolError::new("`fence` must be a positive signed 64-bit integer from acquisition")
        })
}

fn mail_send(args: &Value) -> Result<Operation, ToolError> {
    strict_object(
        args,
        &[
            "to",
            "thread",
            "message",
            "as",
            "operation_id",
            "conversation_record",
        ],
        &["to", "thread", "message"],
    )?;
    let to = strings(args, "to")?;
    if to.is_empty() {
        return Err(ToolError::new("`to` names at least one recipient"));
    }
    let operation_id = string(args, "operation_id")?
        .map_or_else(OperationId::generate, OperationId::parse)
        .map_err(|err| failure(&err))?;
    Ok(Operation::Send(SendMail {
        thread: string(args, "thread")?.unwrap_or_default().to_owned(),
        from: mail_me(args)?,
        to,
        body: string(args, "message")?.unwrap_or_default().to_owned(),
        operation_id,
    }))
}

fn mail_read(args: &Value) -> Result<Operation, ToolError> {
    strict_object(
        args,
        &["thread", "all", "peek", "as", "conversation_record"],
        &[],
    )?;
    Ok(Operation::Read(ReadMail {
        reader: mail_me(args)?,
        thread: string(args, "thread")?.map(str::to_owned),
        all: flag(args, "all")?,
        mark_read: !flag(args, "peek")?,
        limit: 0,
    }))
}

fn mail_ack(args: &Value) -> Result<Operation, ToolError> {
    strict_object(args, &["id", "as", "conversation_record"], &["id"])?;
    let id = string(args, "id")?.unwrap_or_default();
    let id: OpaqueId = serde_json::from_value(Value::from(id)).map_err(|_| {
        ToolError::new(format!(
            "not a message id: {id}; use the 32 hex digits phux_mail_read returns"
        ))
    })?;
    Ok(Operation::Ack(AckMail {
        reader: mail_me(args)?,
        id,
    }))
}

fn claim_take(args: &Value) -> Result<Operation, ToolError> {
    strict_object(
        args,
        &["paths", "shared", "ttl_secs", "note", "as"],
        &["paths"],
    )?;
    let paths = strings(args, "paths")?;
    if paths.is_empty() {
        return Err(ToolError::new("`paths` names at least one path"));
    }
    Ok(Operation::Take(TakeClaim {
        holder: me(args)?,
        paths: paths
            .iter()
            .map(|path| absolute(path))
            .collect::<Result<_, _>>()?,
        exclusive: !flag(args, "shared")?,
        ttl_secs: ttl(args)?,
        note: string(args, "note")?.unwrap_or_default().to_owned(),
    }))
}

fn claim_renew(args: &Value) -> Result<Operation, ToolError> {
    strict_object(args, &["fence", "ttl_secs", "as"], &["fence"])?;
    Ok(Operation::Renew(RenewClaim {
        holder: me(args)?,
        fence: fence(args)?,
        ttl_secs: ttl(args)?,
    }))
}

fn claim_release(args: &Value) -> Result<Operation, ToolError> {
    strict_object(args, &["fence", "as"], &["fence"])?;
    Ok(Operation::Release(ReleaseClaim {
        holder: me(args)?,
        fence: fence(args)?,
    }))
}

fn claim_list(args: &Value) -> Result<Operation, ToolError> {
    strict_object(args, &["path", "holder"], &[])?;
    Ok(Operation::List(ClaimFilter {
        path: string(args, "path")?.map(absolute).transpose()?,
        holder: string(args, "holder")?.map(str::to_owned),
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
