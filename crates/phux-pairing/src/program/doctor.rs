//! `doctor [--wss ADDRESS]`: the checks of `phux doctor` that need what is here.
//! With the address that the server's wss listener has, also whether somebody
//! gets there.

use std::process::ExitCode;

use serde_json::{Value, json};

use super::words::Words;
use super::{Secrets, answers};
use crate::commands::doctor::{
    Check, WssOffer, check_browser_cert, check_remote_cert, check_remote_cert_chain,
    check_remote_reachable, check_token_store, check_workload_authority,
};

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let wss = words.value("--wss")?;
    words.end()?;
    let mut checks = vec![
        check_remote_cert(),
        check_token_store(),
        check_workload_authority(),
    ];
    checks.extend(check_remote_cert_chain());
    checks.extend(check_browser_cert());
    checks.extend(wss.map(|addr| check_remote_reachable(WssOffer::Bound { addr: Some(addr) })));
    let checks: Vec<Value> = checks.iter().map(said).collect();
    Ok(answers(&json!({ "checks": checks })))
}

fn said(check: &Check) -> Value {
    json!({
        "name": check.name,
        "status": check.status.as_str(),
        "detail": check.detail,
        "hint": check.hint,
    })
}
