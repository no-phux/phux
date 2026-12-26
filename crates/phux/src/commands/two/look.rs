//! Approvals and `phux seen` on a 2.0 server.
//!
//! An approval is a question of the yes-or-no form. `seen` says how far a
//! person has looked, which the server counts as now when the time is later.

use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_protocol::ids::ApprovalId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::AskAnswer;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::{AskForm, Private, Reply, Verdict};
use serde_json::json;
use uuid::Uuid;

use super::asks::{at_of, gone};
use super::change::Thing;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes};
use crate::commands::confirm::confirmed_for;
use crate::commands::{ApprovalsArgs, ApproveArgs, DenyArgs, SeenArgs};
use crate::output::quoted;

/// `phux approvals`: every open question of the yes-or-no form.
pub(super) async fn approvals(mut two: Two, _args: ApprovalsArgs) -> Done {
    let found = confirms(&mut two).await?;
    if two.json {
        let approvals: Vec<_> = found.iter().map(confirm_json).collect();
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "approvals": approvals,
        })));
    }
    if found.is_empty() {
        outln!("phux: no actions await approval");
        return Ok(ExitCode::SUCCESS);
    }
    for one in &found {
        outln!("{}\t{}", one.ask.id, one.ask.title);
    }
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn approve(two: Two, args: ApproveArgs) -> Done {
    decide(two, &args.id, true, args.yes, args.json.json).await
}

pub(super) async fn deny(two: Two, args: DenyArgs) -> Done {
    decide(two, &args.id, false, true, args.json.json).await
}

async fn decide(mut two: Two, id: &str, yes: bool, skip_ask: bool, json: bool) -> Done {
    let Some(id) = ApprovalId::parse(id) else {
        return Err(Refusal::new(
            codes::USAGE_ERROR,
            format!(
                "{} is not an approval id (32 lowercase hex digits)",
                quoted(id)
            ),
            "`phux approvals` lists the pending ids",
            EXIT_USAGE,
        ));
    };
    let found = confirms(&mut two).await?;
    let id_text = id.to_string();
    let Some(one) = found.iter().find(|one| one.ask.id.as_str() == id_text) else {
        return Err(Refusal::new(
            codes::NO_SUCH_TARGET,
            "approval is no longer pending",
            "`phux approvals` lists the pending ids",
            EXIT_FAILURE,
        ));
    };
    let verb = if yes { "approve" } else { "deny" };
    let title = one.ask.title.clone();
    if let Err(code) = confirmed_for(json, skip_ask, &format!("{verb} {}?", quoted(&title))) {
        return Ok(code);
    }
    let operation = wire::OperationId::from_bytes(*Uuid::new_v4().as_bytes());
    let request_id = two.link.number();
    two.link
        .send(AskAnswer {
            request_id,
            caller: None,
            block: one.block,
            ask: one.ask.id.clone(),
            revision: one.ask.revision,
            operation,
            reply: Box::new(Private(wire::Open::Known(Reply::Confirm(yes)))),
            asked_by: None,
        })
        .await?;
    let answered = two
        .link
        .answer(request_id, |message| match message {
            ToClient::Answered(answered) if answered.request_id == request_id => Some(answered),
            _ => None,
        })
        .await?;
    if answered.verdict == Verdict::TooLate {
        return Err(Refusal::new(
            codes::ANSWER_REFUSED,
            "somebody else was first",
            "",
            EXIT_FAILURE,
        ));
    }
    if answered.verdict != Verdict::Taken {
        let why = answered
            .why
            .unwrap_or_else(|| "the answer was not taken".to_owned());
        return Err(Refusal::new(codes::ANSWER_REFUSED, why, "", EXIT_FAILURE));
    }
    if json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "approval": id_text,
            "decision": verb,
        })));
    }
    let word = if yes { "approved" } else { "denied" };
    outln!("phux: {word} {id_text}");
    Ok(ExitCode::SUCCESS)
}

/// `phux seen`: the person has looked, as far as now.
pub(super) async fn seen(mut two: Two, args: SeenArgs) -> Done {
    let keys = marked(&mut two, &args.target).await?;
    let mut blocks = Vec::with_capacity(keys.len());
    let mut names = Vec::with_capacity(keys.len());
    for key in keys {
        let block = two.link.block(key)?;
        names.push(at_of(block_alias(&two, key)?));
        blocks.push(wire::LookedAt {
            block,
            up_to: wire::Stamp(u64::MAX),
        });
    }
    let request_id = two.link.number();
    two.link
        .send(wire::client::Seen {
            request_id,
            caller: None,
            looked: Box::new(wire::Looked { blocks }),
            asked_by: None,
        })
        .await?;
    two.link.finished(request_id).await?;
    if !two.json {
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&json!({
        "schema_version": 1,
        "terminals": names,
    })))
}

async fn marked(two: &mut Two, target: &str) -> Result<Vec<phux_core::block::BlockKey>, Refusal> {
    let thing = two.thing(target).await?;
    let view = two.view()?;
    let keys = match thing {
        Thing::Block(key) => vec![key],
        Thing::Session(_) => view.blocks().map(|block| block.key).collect(),
        Thing::Tab(tab) => {
            let Some(tab) = view.tab(tab) else {
                return Err(gone());
            };
            tab.layout
                .leaves()
                .into_iter()
                .flat_map(|stack| stack.blocks().to_vec())
                .collect()
        }
    };
    if keys.is_empty() {
        return Err(gone());
    }
    Ok(keys)
}

fn block_alias(two: &Two, key: phux_core::block::BlockKey) -> Result<u32, Refusal> {
    two.view()?
        .block(key)
        .map(|block| block.alias.0)
        .ok_or_else(gone)
}

struct ConfirmOwned {
    block: wire::BlockRef,
    ask: wire::Ask,
}

async fn confirms(two: &mut Two) -> Result<Vec<ConfirmOwned>, Refusal> {
    let host = two.link.host().await?;
    let lines: Vec<_> = host
        .sessions
        .iter()
        .filter(|line| line.host == host.host)
        .cloned()
        .collect();
    let mut found = Vec::new();
    for line in lines {
        let session = phux_client::blocks::same(&line.session.key).map_err(LinkError::from)?;
        for block in two.link.blocks_of(session).await? {
            let reference = wire::BlockRef {
                host: line.host,
                block: block.block.key,
            };
            for ask in block.asks {
                if matches!(ask.form.known(), Some(AskForm::Confirm)) {
                    found.push(ConfirmOwned {
                        block: reference,
                        ask,
                    });
                }
            }
        }
    }
    Ok(found)
}

fn confirm_json(one: &ConfirmOwned) -> serde_json::Value {
    json!({
        "id": one.ask.id.as_str(),
        "question": one.ask.title,
        "revision": one.ask.revision,
    })
}
