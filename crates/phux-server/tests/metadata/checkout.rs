//! `CHECKOUT` over the real socket: the checkout is the one the Terminal's
//! process is in, answers are typed, and paths outside it are refused.

use std::path::Path;

use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::checkout::{
    CheckoutAnswer, CheckoutArea, CheckoutRefusalCode, CheckoutRequest, CheckoutStatus,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode};
use tempfile::TempDir;
use tokio::net::UnixStream;

use phux_server_testkit::{SpawnedServer, assert_command_error, command, run_local, sh};

use crate::common::{advertises, attach_pane, connect_as, full_caps};

const SESSION: &str = "checkout";

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn repo(root: &Path) -> std::path::PathBuf {
    let dir = root.join("repo");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.email", "test@example.com"),
        ("user.name", "Test"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
    ] {
        git(&dir, &["config", key, value]);
    }
    std::fs::write(dir.join("src/lib.rs"), "one\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "base"]);
    std::fs::write(dir.join("src/lib.rs"), "one\ntwo\n").unwrap();
    std::fs::write(dir.join("new.txt"), "fresh\n").unwrap();
    dir.canonicalize().unwrap()
}

async fn checkout(
    stream: &mut UnixStream,
    request_id: u32,
    terminal_id: &ResourceId,
    request: CheckoutRequest,
) -> CheckoutAnswer {
    let result = command(
        stream,
        request_id,
        Command::Checkout {
            terminal_id: terminal_id.clone(),
            request,
            contract: phux_protocol::checkout::CHECKOUT_CONTRACT,
        },
    )
    .await;
    let CommandResult::OkWith(CommandValue::Checkout(answer)) = result else {
        panic!("CHECKOUT must answer OkWith(Checkout): {result:?}");
    };
    *answer
}

fn status(answer: CheckoutAnswer) -> CheckoutStatus {
    let CheckoutAnswer::Status(status) = answer else {
        panic!("expected status: {answer:?}");
    };
    status
}

fn has(status: &CheckoutStatus, area: CheckoutArea, path: &str) -> bool {
    status
        .entries
        .iter()
        .any(|entry| entry.area == area && entry.path == path)
}

fn read(path: &str) -> CheckoutRequest {
    CheckoutRequest::Read {
        path: path.to_owned(),
        max_bytes: 0,
    }
}

async fn assert_stage_round_trip(stream: &mut UnixStream, pane: &ResourceId) {
    let paths = || vec!["new.txt".to_owned()];
    let stage = CheckoutRequest::Stage { paths: paths() };
    let staged = status(checkout(stream, 3, pane, stage).await);
    assert!(has(&staged, CheckoutArea::Staged, "new.txt"));
    let unstage = CheckoutRequest::Unstage { paths: paths() };
    let unstaged = status(checkout(stream, 4, pane, unstage).await);
    assert!(has(&unstaged, CheckoutArea::Untracked, "new.txt"));
}

async fn assert_outside_paths_refused(stream: &mut UnixStream, pane: &ResourceId) {
    for (request_id, path) in [(7, "../outside"), (8, "/etc/passwd"), (9, ".git/config")] {
        let refused = checkout(stream, request_id, pane, read(path)).await;
        assert!(
            matches!(&refused, CheckoutAnswer::Refused(r) if r.code == CheckoutRefusalCode::InvalidPath),
            "{path}: {refused:?}"
        );
    }
}

async fn assert_a_write_is_told(stream: &mut UnixStream, pane: &ResourceId, repo: &Path) {
    let wait = |seen: &str| CheckoutRequest::Wait {
        seen: seen.to_owned(),
        path: None,
    };
    let CheckoutAnswer::Stamp { stamp } = checkout(stream, 12, pane, wait("")).await else {
        panic!("the first is answered at once");
    };
    let (told, ()) = tokio::join!(checkout(stream, 13, pane, wait(&stamp)), async {
        std::fs::write(repo.join("new.txt"), "another\n").unwrap();
    });
    assert!(
        matches!(&told, CheckoutAnswer::Stamp { stamp: next } if *next != stamp),
        "{told:?}"
    );
}

#[test]
fn checkout_methods_read_and_stage_the_terminals_checkout() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let repo = repo(tmp.path());
        let mut cmd = sh("sleep 30");
        cmd.cwd(repo.join("src"));
        let server = SpawnedServer::seeded_in(tmp, SESSION, cmd);

        let (mut stream, hello) = connect_as(&server.socket, "checkout-test", full_caps()).await;
        assert!(advertises(&hello, ServerFeatureExt::Checkout));
        let pane = attach_pane(&mut stream, SESSION).await;

        let before = status(checkout(&mut stream, 1, &pane, CheckoutRequest::Status).await);
        assert_eq!(before.root, repo.to_str().unwrap());
        assert_eq!(before.branch.as_deref(), Some("main"));
        let lib = before
            .entries
            .iter()
            .find(|entry| entry.area == CheckoutArea::Unstaged && entry.path == "src/lib.rs")
            .expect("unstaged src/lib.rs");
        assert_eq!((lib.added, lib.deleted), (Some(1), Some(0)));
        assert!(has(&before, CheckoutArea::Untracked, "new.txt"));

        let diff = checkout(
            &mut stream,
            2,
            &pane,
            CheckoutRequest::Diff {
                path: "src/lib.rs".to_owned(),
                area: CheckoutArea::Unstaged,
            },
        )
        .await;
        assert!(
            matches!(&diff, CheckoutAnswer::Diff(diff) if diff.text.contains("+two")),
            "{diff:?}"
        );

        assert_stage_round_trip(&mut stream, &pane).await;

        let file = checkout(&mut stream, 5, &pane, read("new.txt")).await;
        assert!(matches!(&file, CheckoutAnswer::File(file) if file.text == "fresh\n"));

        let log = checkout(
            &mut stream,
            6,
            &pane,
            CheckoutRequest::Log {
                skip: 0,
                limit: 10,
                path: None,
            },
        )
        .await;
        let CheckoutAnswer::Log(log) = log else {
            panic!("expected a log: {log:?}");
        };
        assert!(log.commits.len() == 1 && !log.has_more);
        assert!(advertises(&hello, ServerFeatureExt::CheckoutV2));
        let sha = log.commits[0].sha.clone();
        let shown = checkout(&mut stream, 11, &pane, CheckoutRequest::Show { sha }).await;
        assert!(
            matches!(&shown, CheckoutAnswer::Commit(c) if c.files.iter().any(|f| f.path == "src/lib.rs")),
            "{shown:?}"
        );

        assert_outside_paths_refused(&mut stream, &pane).await;
        assert_a_write_is_told(&mut stream, &pane, &repo).await;

        let missing = command(
            &mut stream,
            10,
            Command::Checkout {
                terminal_id: ResourceId::local(9_999),
                request: CheckoutRequest::Status,
                contract: phux_protocol::checkout::CHECKOUT_CONTRACT,
            },
        )
        .await;
        assert_command_error(&missing, ErrorCode::TerminalNotFound);

        server.stop().await;
    });
}
