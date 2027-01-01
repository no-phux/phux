//! `packaging/phux-mcp`: what people have in their settings goes on working.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

/// A folder with `phux-mcp` in it.
fn installed() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let from = crate::runner::manifest_dir().join("../../packaging/phux-mcp");
    std::fs::copy(from, dir.path().join("phux-mcp")).unwrap();
    dir
}

fn run(program: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(program);
    command.args(args).env("PATH", "/usr/bin:/bin");
    command.output().unwrap()
}

#[test]
fn it_is_the_phux_beside_it_also_through_links() {
    let dir = installed();
    std::os::unix::fs::symlink(crate::runner::phux_bin(), dir.path().join("phux")).unwrap();
    let links = tempfile::tempdir().unwrap();
    let (far, near) = (links.path().join("far"), links.path().join("near"));
    std::os::unix::fs::symlink(dir.path().join("phux-mcp"), &far).unwrap();
    std::os::unix::fs::symlink("far", &near).unwrap();
    for program in [&dir.path().join("phux-mcp"), &near] {
        let version = run(program, &["--version"]);
        assert_eq!(
            String::from_utf8_lossy(&version.stdout),
            concat!("phux-mcp ", env!("CARGO_PKG_VERSION"), "\n")
        );
        let refused = run(program, &["two words", "--skill"]);
        assert_eq!(refused.status.code(), Some(2));
    }
}

/// An update moves two files one after the other, and the phux before this one
/// starts the `phux-mcp` beside it.
#[test]
fn beside_an_older_phux_it_ends_and_says_why() {
    let dir = installed();
    let phux = dir.path().join("phux");
    let older = "#!/bin/sh\nshift\nexec \"${0%/*}/phux-mcp\" \"$@\"\n";
    std::fs::write(&phux, older).unwrap();
    std::fs::set_permissions(&phux, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (program, args) in [("phux-mcp", &[][..]), ("phux", &["mcp"][..])] {
        let out = run(&dir.path().join(program), args);
        assert_eq!(out.status.code(), Some(127));
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains("older"), "{said}");
    }
}
