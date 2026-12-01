use phux_protocol::share::{ShareAnswer, ShareRequest};

use super::super::{credential_key, hold_share_rm, record_share_rm};
use super::{feed, fixture, handle, write_req};

#[test]
fn parallel_publishes_of_one_path_get_distinct_revisions() {
    let (dir, state, entries) = fixture("race");
    let n = 8usize;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(n));
    let mut threads = Vec::new();
    for i in 0..n {
        let barrier = barrier.clone();
        let state = state.clone();
        let entries = entries.clone();
        threads.push(std::thread::spawn(move || {
            barrier.wait();
            let payload = [u8::try_from(i).unwrap_or(0); 32];
            let answer = feed(handle(
                true,
                &entries,
                &state,
                "notes",
                write_req("note", &payload),
                "race",
            ));
            match answer {
                ShareAnswer::Write { rev, .. } => rev,
                other => panic!("{other:?}"),
            }
        }));
    }
    let mut revs: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    revs.sort_unstable();
    assert_eq!(revs, (1..=n as u64).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn owner_connections_hold_the_twenty_first_removal() {
    assert_eq!(credential_key(None, 1), credential_key(None, 21));
    assert_eq!(credential_key(Some(""), 3), "owner");
    assert_eq!(credential_key(Some("sha256:abc"), 9), "sha256:abc");
    let key = format!("rail-{}", std::process::id());
    let rm = phux_protocol::wire::frame::Command::Share {
        name: "notes".to_owned(),
        request: ShareRequest::Rm {
            path: "note".to_owned(),
        },
    };
    for _ in 0..20 {
        assert!(!hold_share_rm(&rm, &key, 20, 10));
        record_share_rm(&key, 10);
    }
    assert!(hold_share_rm(&rm, &key, 20, 10));
}
