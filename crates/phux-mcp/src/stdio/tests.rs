//! Calls and replies that overlap on the wire.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::serve_io;
use crate::Dispatcher;

/// A lost call never gets an answer; this turns the wait into a failure.
const ANSWERS_WITHIN: Duration = Duration::from_secs(30);
const CALLS: usize = 60;

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

/// Answers with the text it was given, some calls sooner than others.
fn echo() -> Dispatcher {
    Arc::new(|_name, args| {
        Box::pin(async move {
            let turns = args["turns"].as_u64().unwrap_or(0);
            for _ in 0..turns {
                tokio::task::yield_now().await;
            }
            Ok(json!({ "text": args["text"] }))
        })
    })
}

/// Send `CALLS` calls carrying `size` bytes each through pipes much smaller
/// than that, reading replies meanwhile, and return the ids that came back whole.
async fn answered(size: usize) -> Outcome<BTreeSet<u64>> {
    let (mut input, server_input) = tokio::io::duplex(1024);
    let (server_output, output) = tokio::io::duplex(1024);
    let server = serve_io(BufReader::new(server_input), server_output, echo());
    let text = "x".repeat(size);
    let send = async {
        for id in 0..CALLS {
            let text = if id % 2 == 0 { "small" } else { text.as_str() };
            let call = json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": "echo", "arguments": { "text": text, "turns": id % 7 } },
            });
            input.write_all(format!("{call}\n").as_bytes()).await?;
        }
        // Stdin stays open: its end would abort the calls still running.
        Outcome::Ok(input)
    };
    let receive = async {
        let mut got = BTreeSet::new();
        let mut replies = BufReader::new(output).lines();
        let all = async {
            while got.len() < CALLS {
                let line = replies.next_line().await?.ok_or("stopped serving")?;
                let reply: Value = serde_json::from_str(&line)?;
                let Some(id) = reply["id"].as_u64() else {
                    continue;
                };
                let want = if id % 2 == 0 { "small".len() } else { size };
                let echoed = &reply["result"]["structuredContent"]["text"];
                assert_eq!(echoed.as_str().map(str::len), Some(want), "call {id}");
                got.insert(id);
            }
            Outcome::Ok(())
        };
        // Out of time leaves the lost ones out of `got`.
        if let Ok(read) = tokio::time::timeout(ANSWERS_WITHIN, all).await {
            read?;
        }
        Outcome::Ok(got)
    };
    tokio::select! {
        result = server => Err(format!("the loop ended before every answer: {result:?}").into()),
        both = async { tokio::try_join!(send, receive) } => Ok(both?.1),
    }
}

/// A reply that arrives while the next call is half read must not cost that call.
#[tokio::test(start_paused = true)]
async fn overlapping_calls_are_all_answered() -> Outcome<()> {
    for size in [2_000, 400_000] {
        let got = answered(size).await?;
        let lost: Vec<_> = (0..CALLS as u64).filter(|id| !got.contains(id)).collect();
        assert!(
            lost.is_empty(),
            "{size}-byte calls never answered: {lost:?}"
        );
    }
    Ok(())
}
