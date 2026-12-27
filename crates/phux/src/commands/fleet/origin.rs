//! One bounded request to the pinned origin. An unknown outcome never triggers a replay.
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use phux_client::{
    attach::connection::Connection,
    process,
    terminal::{self, TerminalCreate, TerminalOperation},
};
use phux_protocol::ids::AuthorityId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::{build_cli_runtime, server_target::ServerTarget};

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub(super) enum Kind {
    #[default]
    Terminal,
    Process,
}

impl TryFrom<String> for Kind {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "terminal" => Ok(Self::Terminal),
            "process" => Ok(Self::Process),
            _ => Err("expected terminal or process"),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Target<'a> {
    pub authority: &'a str,
    pub session: &'a str,
    pub operation: &'a str,
    pub kind: Kind,
}

pub(super) fn submit(
    socket: Option<PathBuf>,
    target: Target<'_>,
    argv: &[String],
    cwd: &str,
    deadline: u64,
) -> Result<Value, String> {
    if !Path::new(cwd).is_absolute() {
        return Err("fleet cwd must be absolute".into());
    }
    if argv.is_empty() {
        return Err("fleet submit requires a program".into());
    }
    let mut request = TerminalCreate::new(target.session, target.operation);
    request.argv = argv.to_vec();
    request.cwd = Some(cwd.to_owned());
    request.command()?;
    run(socket, target, Request::Submit(request, deadline))
}

pub(super) fn lookup(socket: Option<PathBuf>, target: Target<'_>) -> Result<Value, String> {
    let request = TerminalOperation {
        session: target.session.to_owned(),
        idempotency_key: target.operation.to_owned(),
    };
    request.command()?;
    run(socket, target, Request::Lookup(request))
}

enum Request {
    Submit(TerminalCreate, u64),
    Lookup(TerminalOperation),
}

fn run(socket: Option<PathBuf>, target: Target<'_>, request: Request) -> Result<Value, String> {
    // Both typed commands already enforce nonzero 32-hex keys and full session keys.
    let operation = target.operation;
    if operation.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return Err("fleet operation must use lowercase hex".into());
    }
    let expected = AuthorityId::parse(target.authority).ok_or("invalid durable authority key")?;
    let budget = match request {
        Request::Submit(..) => Duration::from_secs(30),
        Request::Lookup(_) => Duration::from_secs(5),
    };
    let runtime = build_cli_runtime().map_err(|err| err.to_string())?;
    runtime.block_on(async {
        tokio::time::timeout(budget, execute(socket, expected, target, request))
            .await
            .map_err(|_| format!("fleet operation {operation} timed out; outcome unknown"))?
    })
}

async fn execute(
    socket: Option<PathBuf>,
    expected: AuthorityId,
    target: Target<'_>,
    request: Request,
) -> Result<Value, String> {
    let socket = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    let mut conn = ServerTarget::local(&socket)
        .connect()
        .await
        .map_err(|err| err.to_string())?;
    if owner_on(&mut conn).await? != expected {
        return Err("fleet origin authority mismatch".into());
    }
    conn.set_reply_deadline(None);
    if let Request::Submit(_, deadline) = &request
        && super::now()? >= *deadline
    {
        return Err("assignment expired before submission".into());
    }
    let receipt = dispatch(&mut conn, target, &request).await?;
    validate_receipt(&receipt, expected, target.session, target.operation)?;
    Ok(receipt)
}

async fn dispatch(
    conn: &mut Connection,
    target: Target<'_>,
    request: &Request,
) -> Result<Value, String> {
    let Target {
        kind,
        session,
        operation,
        ..
    } = target;
    match (kind, request) {
        (Kind::Terminal, Request::Submit(create, _)) => {
            serialize(terminal::create(conn, create).await)
        }
        (Kind::Terminal, Request::Lookup(query)) => {
            serialize(terminal::operation(conn, query).await)
        }
        (Kind::Process, Request::Submit(create, _)) => {
            let cwd = create.cwd.as_deref().ok_or("missing fleet cwd")?;
            serialize(process::create(conn, session, operation, &create.argv, cwd).await)
        }
        (Kind::Process, Request::Lookup(_)) => {
            serialize(process::operation(conn, session, operation).await)
        }
    }
}

fn serialize(result: Result<impl Serialize, impl ToString>) -> Result<Value, String> {
    let receipt = result.map_err(|err| err.to_string())?;
    serde_json::to_value(receipt).map_err(|err| err.to_string())
}

fn validate_receipt(
    receipt: &Value,
    expected: AuthorityId,
    session: &str,
    operation: &str,
) -> Result<(), String> {
    if receipt["authority"] != expected.to_string()
        || receipt["session"] != session
        || receipt["idempotency_key"] != operation
    {
        return Err("fleet receipt identity mismatch; outcome unknown".into());
    }
    Ok(())
}

/// Who the server at the other end belongs to.
async fn owner_on(
    conn: &mut phux_client::attach::connection::Connection,
) -> Result<phux_protocol::ids::AuthorityId, String> {
    // This exact organization read is bounded even on a large authority.
    let key =
        phux_protocol::ids::ResourceKey::new([0xff; 16]).ok_or("invalid authority probe key")?;
    phux_client::resource::show::show_key_level_on(conn, key)
        .await
        .map(|(authority, _)| authority)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "aebagbafaydqqcikbmga2dqpca";
    const OP: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn receipt_must_match_all_three_identities() -> Result<(), String> {
        let expected = AuthorityId::parse(KEY).ok_or("invalid test authority")?;
        let receipt = serde_json::json!({
            "authority": KEY, "session": KEY, "idempotency_key": OP,
        });
        validate_receipt(&receipt, expected, KEY, OP)?;
        for field in ["authority", "session", "idempotency_key"] {
            let mut changed = receipt.clone();
            changed[field] = "other".into();
            assert!(validate_receipt(&changed, expected, KEY, OP).is_err());
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_identity_before_connecting() {
        let socket = Some(PathBuf::new());
        for (authority, session, operation, field) in [
            ("local", KEY, OP, "authority"),
            (KEY, "main", OP, "session"),
            (KEY, KEY, "0123456789ABCDEF0123456789ABCDEF", "lowercase"),
            (
                KEY,
                KEY,
                "00000000000000000000000000000000",
                "idempotency_key",
            ),
            (KEY, KEY, "abc", "idempotency_key"),
        ] {
            for kind in [Kind::Terminal, Kind::Process] {
                let target = Target {
                    authority,
                    session,
                    operation,
                    kind,
                };
                let result = lookup(socket.clone(), target);
                assert!(result.is_err_and(|err| err.contains(field)));
                let result = submit(socket.clone(), target, &["true".into()], "/", u64::MAX);
                assert!(result.is_err_and(|err| err.contains(field)));
            }
        }
    }

    #[test]
    fn requires_explicit_program_and_absolute_directory() {
        let socket = Some(PathBuf::new());
        let target = Target {
            authority: KEY,
            session: KEY,
            operation: OP,
            kind: Kind::Process,
        };
        assert!(
            submit(socket.clone(), target, &[], "/", u64::MAX)
                .is_err_and(|e| e.contains("program"))
        );
        assert!(
            submit(socket, target, &["true".into()], ".", u64::MAX)
                .is_err_and(|e| e.contains("absolute"))
        );
    }
}
