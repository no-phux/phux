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
async fn answered(size: usize) -> BTreeSet<u64> {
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
            let wrote = input.write_all(format!("{call}\n").as_bytes()).await;
            assert!(wrote.is_ok(), "call {id} could not be written: {wrote:?}");
        }
        // Stdin stays open: its end would abort the calls still running.
        input
    };
    let receive = async {
        let mut got = BTreeSet::new();
        let mut replies = BufReader::new(output).lines();
        let all = async {
            while got.len() < CALLS {
                let Ok(Some(line)) = replies.next_line().await else {
                    panic!("the server stopped serving");
                };
                let reply: Value = match serde_json::from_str(&line) {
                    Ok(reply) => reply,
                    Err(err) => panic!("a reply was not whole: {err}"),
                };
                let Some(id) = reply["id"].as_u64() else {
                    continue;
                };
                let want = if id % 2 == 0 { "small".len() } else { size };
                let echoed = &reply["result"]["structuredContent"]["text"];
                assert_eq!(echoed.as_str().map(str::len), Some(want), "call {id}");
                got.insert(id);
            }
        };
        let _ = tokio::time::timeout(ANSWERS_WITHIN, all).await;
        got
    };
    tokio::select! {
        result = server => panic!("the loop ended before every answer: {result:?}"),
        (_input, got) = async { tokio::join!(send, receive) } => got,
    }
}

/// A reply that arrives while the next call is half read must not cost that call.
#[tokio::test(start_paused = true)]
async fn overlapping_calls_are_all_answered() {
    for size in [2_000, 400_000] {
        let got = answered(size).await;
        let lost: Vec<_> = (0..CALLS as u64).filter(|id| !got.contains(id)).collect();
        assert!(
            lost.is_empty(),
            "{size}-byte calls never answered: {lost:?}"
        );
    }
}
