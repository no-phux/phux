//! `phux git`, `phux download` and `phux upload` on a 2.0 server.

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
fn a_file_is_uploaded_and_printed() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let home = server.home.path();
    let source = home.join("up.txt");
    std::fs::write(&source, b"hello\n").unwrap();

    let plain = phux(&server, &["upload", &at, source.to_str().unwrap()]);
    assert_eq!(plain.code, Some(0), "{plain:?}");
    let landed = plain.out.trim();
    assert_eq!(std::fs::read(landed).unwrap(), b"hello\n");

    let json = phux(
        &server,
        &["upload", "--json", &at, source.to_str().unwrap()],
    )
    .json();
    let receipt = &json["receipt"];
    assert_eq!(receipt["outcome"], "completed");
    assert_eq!(
        std::fs::read(receipt["path"].as_str().unwrap()).unwrap(),
        b"hello\n"
    );

    std::fs::write(&source, []).unwrap();
    let empty = phux(&server, &["upload", &at, source.to_str().unwrap()]);
    assert_eq!(empty.code, Some(0), "{empty:?}");
    assert_eq!(std::fs::read(empty.out.trim()).unwrap(), Vec::<u8>::new());

    let gone = phux(
        &server,
        &["upload", "--json", "@99", source.to_str().unwrap()],
    );
    assert_eq!(gone.refusal().0, "no_such_target");
}

/// More than three pieces: an upload piece is 1 MiB.
#[test]
fn a_file_of_several_pieces_lands_whole() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let home = server.home.path();
    let source = home.join("big.bin");
    let mut data = vec![0x5au8; 3 * 1024 * 1024];
    data.extend_from_slice(b"tail");
    std::fs::write(&source, &data).unwrap();

    let said = phux(
        &server,
        &["upload", "--json", &at, source.to_str().unwrap()],
    );
    assert_eq!(said.code, Some(0), "{said:?}");
    let receipt: serde_json::Value = serde_json::from_str(&said.out).expect(&said.err);
    assert_eq!(receipt["receipt"]["outcome"], "completed");
    let path = receipt["receipt"]["path"].as_str().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), data);
}
