//! One bounded request to the pinned origin. An unknown outcome never triggers a replay.
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use phux_client::terminal::{self, TerminalCreate, TerminalOperation};
use phux_protocol::ids::AuthorityId;
use serde_json::Value;

use crate::commands::{build_cli_runtime, mission_start::owner_on, server_target::ServerTarget};

pub(super) fn submit(
    socket: Option<PathBuf>,
    authority: &str,
    session: &str,
    operation: &str,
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
    let mut request = TerminalCreate::new(session, operation);
    request.argv = argv.to_vec();
    request.cwd = Some(cwd.to_owned());
    request.command()?;
    run(
        socket,
        authority,
        operation,
        Request::Submit(request, deadline),
    )
}

pub(super) fn lookup(
    socket: Option<PathBuf>,
    authority: &str,
    session: &str,
    operation: &str,
) -> Result<Value, String> {
    let request = TerminalOperation {
        session: session.to_owned(),
        idempotency_key: operation.to_owned(),
    };
    request.command()?;
    run(socket, authority, operation, Request::Lookup(request))
}

enum Request {
    Submit(TerminalCreate, u64),
    Lookup(TerminalOperation),
}

fn run(
    socket: Option<PathBuf>,
    authority: &str,
    operation: &str,
    request: Request,
) -> Result<Value, String> {
    // Both typed commands already enforce nonzero 32-hex keys and full session keys.
    if operation.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return Err("fleet operation must use lowercase hex".into());
    }
    let expected = AuthorityId::parse(authority).ok_or("invalid durable authority key")?;
    let budget = match request {
        Request::Submit(..) => Duration::from_secs(30),
        Request::Lookup(_) => Duration::from_secs(5),
    };
    let runtime = build_cli_runtime().map_err(|err| err.to_string())?;
    runtime.block_on(async {
        tokio::time::timeout(budget, execute(socket, expected, request))
            .await
            .map_err(|_| format!("fleet operation {operation} timed out; outcome unknown"))?
    })
}

async fn execute(
    socket: Option<PathBuf>,
    expected: AuthorityId,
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
    let (receipt, session, operation) = match &request {
        Request::Submit(create, deadline) => {
            if super::now()? >= *deadline {
                return Err("assignment expired before submission".into());
            }
            (
                terminal::create(&mut conn, create).await,
                &create.session,
                &create.idempotency_key,
            )
        }
        Request::Lookup(query) => (
            terminal::operation(&mut conn, query).await,
            &query.session,
            &query.idempotency_key,
        ),
    };
    let receipt = receipt.map_err(|err| err.to_string())?;
    validate_receipt(&receipt, expected, session, operation)?;
    serde_json::to_value(receipt).map_err(|err| err.to_string())
}

fn validate_receipt(
    receipt: &phux_protocol::api::TerminalCreated,
    expected: AuthorityId,
    session: &str,
    operation: &str,
) -> Result<(), String> {
    if receipt.authority != expected.to_string()
        || receipt.session != session
        || receipt.idempotency_key != operation
    {
        return Err("fleet receipt identity mismatch; outcome unknown".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "aebagbafaydqqcikbmga2dqpca";
    const OP: &str = "0123456789abcdef0123456789abcdef";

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
            let result = lookup(socket.clone(), authority, session, operation);
            assert!(result.is_err_and(|err| err.contains(field)));
            let result = submit(
                socket.clone(),
                authority,
                session,
                operation,
                &["true".into()],
                "/",
                u64::MAX,
            );
            assert!(result.is_err_and(|err| err.contains(field)));
        }
    }

    #[test]
    fn requires_explicit_program_and_absolute_directory() {
        let socket = Some(PathBuf::new());
        assert!(
            submit(socket.clone(), KEY, KEY, OP, &[], "/", u64::MAX)
                .is_err_and(|e| e.contains("program"))
        );
        assert!(
            submit(socket, KEY, KEY, OP, &["true".into()], ".", u64::MAX)
                .is_err_and(|e| e.contains("absolute"))
        );
    }
}
