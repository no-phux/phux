//! A stranger who is refused over and over fills neither the words nor the log.

use std::net::Ipv4Addr;

use serde_json::json;

use super::super::seen::Seen;
use super::Tested;
use crate::audit::{AuditActor, Entry, Kind, Outcome, Transport};

fn refused(from: u32) -> Entry {
    let source = Ipv4Addr::from(from).to_string();
    Entry {
        kind: Kind::ConnectionRefused,
        actor: AuditActor::anonymous(Transport::Quic),
        action: "open".to_owned(),
        target: None,
        outcome: Outcome::Denied,
        detail: json!({ "source": source, "reason": "token" }),
    }
}

#[tokio::test(start_paused = true)]
async fn the_same_refusal_is_told_once_and_then_counted() -> Tested {
    let seen = Seen::default();
    for _ in 0..1000 {
        seen.add(refused(1));
    }
    let bound = Entry {
        kind: Kind::Command,
        ..refused(1)
    };
    seen.add(bound.clone());
    seen.add(bound);
    assert_eq!(seen.next().await.detail["times"], json!(null));
    assert_eq!(seen.next().await.kind, Kind::Command);
    assert_eq!(seen.next().await.kind, Kind::Command);
    // That waits for its minute.
    let began = tokio::time::Instant::now();
    assert_eq!(seen.next().await.detail["times"], json!(999));
    assert!(began.elapsed().as_secs() >= 59);
    seen.add(refused(1));
    assert_eq!(seen.next().await.detail["times"], json!(null));
    assert!(seen.rest().is_empty());
    Ok(())
}

#[tokio::test]
async fn many_strangers_are_told_as_one() -> Tested {
    let seen = Seen::default();
    for from in 0..10_000 {
        seen.add(refused(from));
    }
    let told = seen.rest();
    assert_eq!(told.len(), 65);
    let last = told.back().ok_or("nothing")?;
    assert_eq!(
        last.detail,
        json!({ "source": null, "reason": "many", "times": 9936 })
    );
    Ok(())
}
