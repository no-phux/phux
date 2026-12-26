//! `phux git` and `phux download` on a 2.0 server, and `phux upload` which
//! still has no method.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use phux_protocol::wire::frame::MAX_FILE_UPLOAD_CHUNK;

use crate::cli::{phux, shows, with};
use crate::server::{Server, until};

fn git_init(dir: &Path) {
    let git = Command::new("git").arg("init").current_dir(dir).output();
    assert!(git.unwrap().status.success(), "git init");
}

/// A shell in `dir` that has told its folder.
fn shell_at(server: &Server, name: &str, dir: &Path) -> String {
    let args = [
        "new",
        "--json",
        "-s",
        name,
        "-c",
        dir.to_str().unwrap(),
        "--",
        "/bin/sh",
        "-c",
        "echo ready; sleep 1000",
    ];
    let made = phux(server, &args).json();
    let at = format!("@{}", made["terminal_id"]);
    shows(server, &at, "ready");
    until("the folder", || {
        let said = phux(server, &["git", "status", "--json", &at]);
        (said.code == Some(0)).then_some(said)
    });
    at
}

#[test]
fn git_reads_the_folder_a_block_tells() {
    let server = Server::new();
    let work = server.home.path().join("repo");
    std::fs::create_dir(&work).unwrap();
    git_init(&work);
    std::fs::write(work.join("note.txt"), "hello\n").unwrap();
    let at = shell_at(&server, "work", &work);

    let plain = phux(&server, &["git", "status", &at]);
    assert_eq!(plain.code, Some(0), "{plain:?}");
    assert!(plain.out.contains("note.txt"), "{plain:?}");

    let json = phux(&server, &["git", "status", "--json", &at]).json();
    assert_eq!(json["terminal_id"], at);
    assert_eq!(json["answer"]["kind"], "status");
    let paths: Vec<_> = json["answer"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .collect();
    assert_eq!(paths, ["note.txt"]);

    let none = phux(&server, &["git", "status", "--json", "@99"]).refusal();
    assert_eq!(none.0, "no_such_target");
}

/// A block that has not told a folder is refused in the 1.x words.
#[test]
fn a_block_that_tells_no_folder_is_refused() {
    let server = Server::new();
    let at = with(&server, "quiet", &["cat"]);
    let said = phux(&server, &["git", "status", "--json", &at]);
    assert_eq!(said.code, Some(1), "{said:?}");
    let answer: serde_json::Value = serde_json::from_str(&said.out).expect(&said.out);
    assert_eq!(answer["answer"]["code"], "cwd_unknown");
    assert!(
        answer["answer"]["message"]
            .as_str()
            .unwrap()
            .contains("not known")
    );
}

#[test]
fn a_file_is_downloaded_in_parts() {
    let server = Server::new();
    let home = server.home.path();
    let remote = home.join("note.txt");
    std::fs::write(&remote, b"hello\n").unwrap();
    let local = home.join("got.txt");
    let source = remote.to_str().unwrap();
    let dest = local.to_str().unwrap();

    let plain = phux(&server, &["download", source, dest]);
    assert_eq!(plain.code, Some(0), "{plain:?}");
    assert_eq!(plain.out.trim(), dest);
    assert_eq!(std::fs::read(&local).unwrap(), b"hello\n");

    let again = phux(&server, &["download", "--json", source, dest]);
    assert_eq!(again.code, Some(2), "{again:?}");
    assert!(again.err.contains("--force"), "{again:?}");

    let json = phux(&server, &["download", "--json", "--force", source, dest]).json();
    let receipt = &json["receipt"];
    assert_eq!(receipt["outcome"], "completed");
    assert_eq!(receipt["bytes"], 6);
    assert_eq!(receipt["remote_path"], source);
    assert_eq!(std::fs::read(&local).unwrap(), b"hello\n");

    let missing = home.join("no-such.txt");
    let elsewhere = home.join("missing-got.txt");
    let gone = phux(
        &server,
        &[
            "download",
            missing.to_str().unwrap(),
            elsewhere.to_str().unwrap(),
        ],
    );
    assert_eq!(gone.code, Some(1), "{gone:?}");
    assert!(gone.err.contains("doesn't exist"), "{gone:?}");
    assert!(!elsewhere.exists(), "a refusal leaves nothing");
}

/// More than one piece: the part ceiling is 8 MiB.
#[test]
fn a_file_larger_than_one_part_arrives_whole() {
    let server = Server::new();
    let home = server.home.path();
    let remote = home.join("big.bin");
    let mut file = std::fs::File::create(&remote).unwrap();
    let block = vec![0x5au8; 1024 * 1024];
    for _ in 0..8 {
        file.write_all(&block).unwrap();
    }
    file.write_all(b"tail").unwrap();
    drop(file);
    let size = std::fs::metadata(&remote).unwrap().len();
    assert!(size > u64::try_from(MAX_FILE_UPLOAD_CHUNK).unwrap());

    let local = home.join("big.got");
    let said = phux(
        &server,
        &[
            "download",
            "--json",
            remote.to_str().unwrap(),
            local.to_str().unwrap(),
        ],
    );
    assert_eq!(said.code, Some(0), "{said:?}");
    let receipt: serde_json::Value = serde_json::from_str(&said.out).expect(&said.err);
    assert_eq!(receipt["receipt"]["bytes"], size);
    assert_eq!(
        std::fs::read(&local).unwrap(),
        std::fs::read(&remote).unwrap()
    );
}

#[test]
fn upload_is_still_refused() {
    let server = Server::new();
    let file = server.home.path().join("up.txt");
    std::fs::write(&file, b"x").unwrap();
    let said = phux(&server, &["upload", "--json", "@1", file.to_str().unwrap()]);
    let (code, _) = said.refusal();
    assert_eq!(code, "unsupported_server");
    assert!(said.err.contains("upload"), "{said:?}");
}
