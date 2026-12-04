//! The `wayland-ime` tests' fake executables (src/bin/wayland-fake.rs)
//! act on the name they run under and record every call. This test also
//! makes `cargo test` build that binary for the crate's unit tests.

use std::process::Command;

#[test]
fn fakes_answer_by_name_and_record_each_call() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let run = |name: &str, args: &[&str]| {
        let link = root.join(name);
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_wayland-fake"), &link).unwrap();
        let mut command = Command::new(&link);
        command
            .args(args)
            .env_clear()
            .env("STATE", root)
            .env("MODE", "success");
        command.output().unwrap()
    };
    assert_eq!(run("fcitx5-remote", &["-n"]).stdout, b"pinyin\n");
    let seats = run("swaymsg", &["-r", "-t", "get_seats"]).stdout;
    assert_eq!(seats, b"[{\"name\":\"seat0\",\"capabilities\":2}]\n");
    let calls = std::fs::read_to_string(root.join("calls")).unwrap();
    assert_eq!(
        calls,
        "[\"fcitx5-remote\",\"-n\"]\n[\"swaymsg\",\"-r\",\"-t\",\"get_seats\"]\n"
    );
    let unwired = run("fcitx5", &[]);
    assert!(
        !unwired.status.success(),
        "fcitx5 runs only under WAYLAND_DEBUG=1"
    );
}
