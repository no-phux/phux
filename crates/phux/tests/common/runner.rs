//! What the test runner tells this process about the build, read at run time.

#![allow(dead_code, reason = "not every test binary uses every lookup")]
#![allow(unreachable_pub, reason = "shared by sibling integration-test crates")]
#![allow(
    clippy::expect_used,
    reason = "a test outside a Cargo runner cannot proceed"
)]

use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The `phux` under test: `$PHUX_TEST_BIN`, such as one from a packed
/// archive, else the one built with the tests.
pub fn phux_bin() -> &'static str {
    static PHUX: OnceLock<String> = OnceLock::new();
    PHUX.get_or_init(|| {
        let phux = std::env::var_os("PHUX_TEST_BIN").map_or_else(cargos, PathBuf::from);
        let phux = judged(&phux).unwrap_or(phux);
        phux.into_os_string()
            .into_string()
            .expect("a UTF-8 target folder")
    })
}

/// The Rust `phux` that cargo built. With `$PHUX_TEST_NO_RUST` the test runner
/// (`dev/test-env-runner.sh`) took it out of cargo's variables.
fn cargos() -> PathBuf {
    let phux = [
        "PHUX_TEST_RUST",
        "CARGO_BIN_EXE_phux",
        "NEXTEST_BIN_EXE_phux",
    ];
    let phux = phux.into_iter().find_map(std::env::var_os);
    let phux = phux.expect("run under `cargo test` or `cargo nextest`, which name the program");
    phux.into()
}

/// The Rust `phux` for a test that is about it: what runs before an update.
pub fn rust_phux() -> PathBuf {
    note("the Rust phux, on purpose");
    cargos()
}

/// Write down for the judge, in `$PHUX_TEST_ASKED`, what this test has of Rust.
pub fn note(what: &str) {
    use std::io::Write as _;
    let Some(asked) = std::env::var_os("PHUX_TEST_ASKED") else {
        return;
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(asked);
    let line = format!("{what}\t{}\n", this_test());
    let written = file.and_then(|mut file| file.write_all(line.as_bytes()));
    written.expect("write down what the test has");
}

/// `binary::module::test`, as nextest names it: each has a process of its own.
fn this_test() -> String {
    let said = |key: &str| std::env::var(key).unwrap_or_default();
    let binary = said("NEXTEST_BINARY_ID");
    let binary = binary.strip_prefix("phux::").unwrap_or(&binary);
    format!("{binary}::{}", said("NEXTEST_TEST_NAME"))
}

/// The program that a server started by the `phux` under test runs as, which an
/// upgrade replaces. Where another server is judged, it is that one.
pub fn serving(phux: &Path) -> PathBuf {
    let rust = rust_one(phux);
    // Not the one that the variable names: only below `target` is it a
    // development build, as it is for the rest of the test.
    let other = rust.with_file_name("serves").join(STAND_IN);
    if other.exists() { other } else { rust }
}

/// The Rust program, also where another command line is judged.
pub fn rust_one(phux: &Path) -> PathBuf {
    let phux = judged(phux).unwrap_or_else(|| phux.to_path_buf());
    let other = phux.with_file_name("rust").join("phux");
    if other.exists() { other } else { phux }
}

/// What a development build starts as its server when it lies beside it.
const STAND_IN: &str = "phux-test-server";

/// What a run judges in place of a part of `phux`.
struct Others {
    /// `$PHUX_TEST_SERVER` names a program to run wherever `phux server` would.
    server: Option<PathBuf>,
    /// `$PHUX_TEST_CLI` names another command line.
    cli: Option<PathBuf>,
    /// `$PHUX_TEST_STORE_WAIT_MS`: so much longer the store of the server takes
    /// for each change.
    store_wait: Option<String>,
    /// `$PHUX_TEST_EDGE` names the program by which it reaches other computers.
    edge: Option<PathBuf>,
    /// `$PHUX_TEST_NO_RUST`: the program is all of `phux`, as people will have it,
    /// and the Rust one is nowhere.
    alone: bool,
}

/// The `phux` to run in place of `phux` when another program is judged
/// (`just server-judge`, `just cli-judge`).
pub fn judged(phux: &Path) -> Option<PathBuf> {
    static JUDGED: OnceLock<Option<PathBuf>> = OnceLock::new();
    let judged = JUDGED.get_or_init(|| {
        let named = |key: &str| {
            let program = std::env::var_os(key)?;
            Some(std::fs::canonicalize(program).expect("the variable names a program"))
        };
        let others = Others {
            server: named("PHUX_TEST_SERVER"),
            cli: named("PHUX_TEST_CLI"),
            store_wait: std::env::var("PHUX_TEST_STORE_WAIT_MS").ok(),
            edge: named("PHUX_TEST_EDGE"),
            alone: std::env::var_os("PHUX_TEST_NO_RUST").is_some(),
        };
        if others.server.is_none() && others.cli.is_none() {
            return None;
        }
        note("phux");
        Some(side_by_side(phux, &others).expect("put phux beside what is judged"))
    });
    judged.clone()
}

/// The `phux-edge` under test: the one that is judged, else the one that cargo
/// built beside `phux` (`cargo build -p phux-pairing`).
pub fn edge_bin() -> PathBuf {
    let beside = |of: PathBuf| of.with_file_name("phux-edge");
    let named = |key: &str| std::env::var_os(key).map(PathBuf::from);
    named("PHUX_TEST_EDGE")
        .or_else(|| named("PHUX_TEST_SERVER").map(beside))
        .unwrap_or_else(|| beside(cargos()))
}

/// A folder with what is judged. Each test has its own, which says who asked.
fn side_by_side(phux: &Path, others: &Others) -> std::io::Result<PathBuf> {
    let parent = phux.with_file_name("judged");
    std::fs::create_dir_all(&parent)?;
    let mut set = std::hash::DefaultHasher::new();
    (&others.store_wait, others.alone, this_test()).hash(&mut set);
    for key in ["PHUX_TEST_ASKED", "PHUX_TEST_CLI_LACKS"] {
        std::env::var_os(key).hash(&mut set);
    }
    let others_of = [&others.server, &others.cli, &others.edge];
    let others_of = others_of.into_iter().filter_map(Option::as_deref);
    for file in std::iter::once(phux).chain(others_of) {
        let is = file.metadata()?;
        (file, is.len(), is.modified()?).hash(&mut set);
    }
    // A command line in Blood is a development build when it lies below `target`.
    let pair = parent.join(format!("{:x}", set.finish()));
    let dir = pair.join("target");
    if !dir.exists() {
        let new = tempfile::tempdir_in(&parent)?;
        let made = new.path().join("target");
        if others.alone {
            fill_alone(&made, others)?;
        } else {
            fill(&made, &dir, phux, others)?;
        }
        // Another process may have been first.
        if let Err(why) = std::fs::rename(new.path(), &pair)
            && !dir.exists()
        {
            return Err(why);
        }
    }
    Ok(dir.join("phux"))
}

/// Writes that folder at `new` with the one program that is judged.
fn fill_alone(new: &Path, others: &Others) -> std::io::Result<()> {
    std::fs::create_dir(new)?;
    let phux = others.cli.as_ref().or(others.server.as_ref());
    put(phux.expect("one is judged"), &new.join("phux"))?;
    if let Some(edge) = &others.edge {
        put(edge, &new.join("phux-edge"))?;
    }
    if let Some(wait) = &others.store_wait {
        std::fs::write(new.join("phux-test-store-wait-ms"), wait)?;
    }
    Ok(())
}

/// Writes that folder at `new`. It will be at `dir`.
fn fill(new: &Path, dir: &Path, phux: &Path, others: &Others) -> std::io::Result<()> {
    std::fs::create_dir(new)?;
    let (own, at) = if others.cli.is_some() {
        (new.join("rust"), dir.join("rust"))
    } else {
        (new.to_path_buf(), dir.to_path_buf())
    };
    std::fs::create_dir_all(&own)?;
    std::fs::hard_link(phux, own.join("phux"))?;
    let asked = std::env::var_os("PHUX_TEST_ASKED").map(PathBuf::from);
    if let Some(server) = &others.server {
        // It has a folder of its own, below `target` as it knows by that that it
        // is a development build, and keeps its files where this `phux` looks.
        let folder = own.join("serves");
        std::fs::create_dir(&folder)?;
        put(server, &folder.join(STAND_IN))?;
        if let Some(wait) = &others.store_wait {
            std::fs::write(folder.join("phux-test-store-wait-ms"), wait)?;
        }
        // It looks for its edge in its own folder.
        let edge = server.with_file_name("phux-edge");
        if edge.exists() {
            put(&edge.canonicalize()?, &folder.join("phux-edge"))?;
        }
        // And there for the `phux` of what it starts itself.
        let rust = at.join("phux");
        let blood = others.cli.as_ref().map(|_| dir.join("cli/phux"));
        let chosen = chooser(blood.as_deref().unwrap_or(&rust), &rust, asked.as_deref());
        script(&folder.join("phux"), &chosen)?;
        // Where a development build looks (`src/commands/server/stand_in.rs`).
        // The one that cargo built never has it, so no other run finds it there.
        let server = at.join("serves").join(STAND_IN);
        script(
            &own.join(STAND_IN),
            &format!("exec '{}' \"$@\"\n", server.display()),
        )?;
    }
    if let Some(cli) = &others.cli {
        let (rust, blood) = (dir.join("rust/phux"), dir.join("cli/phux"));
        std::fs::create_dir(new.join("cli"))?;
        put(cli, &new.join("cli/phux"))?;
        if let Some(edge) = &others.edge {
            put(edge, &new.join("cli/phux-edge"))?;
        }
        // It starts what it finds beside itself as the server.
        script(
            &new.join("cli/phuxd"),
            &format!("exec '{}' \"$@\"\n", rust.display()),
        )?;
        script(&new.join("phux"), &chooser(&blood, &rust, asked.as_deref()))?;
    }
    Ok(())
}

/// The same program at another place. Every test has it there: one from another
/// disk is copied once, and linked from then on.
fn put(program: &Path, at: &Path) -> std::io::Result<()> {
    if std::fs::hard_link(program, at).is_ok() {
        return Ok(());
    }
    let is = program.metadata()?;
    let mut one = std::hash::DefaultHasher::new();
    (program, is.len(), is.modified()?).hash(&mut one);
    let all = at.ancestors().find(|dir| dir.ends_with("judged"));
    let all = all.expect("it is in the folder of what is judged");
    let copy = all.join(format!("copy-{:x}", one.finish()));
    if !copy.exists() {
        let new = tempfile::NamedTempFile::new_in(all)?;
        std::fs::copy(program, new.path())?;
        // One that took the place of another's could not be linked for a moment.
        if let Err(why) = new.persist_noclobber(&copy)
            && !copy.exists()
        {
            return Err(why.error);
        }
    }
    std::fs::hard_link(copy, at)
}

/// `phux` of the two: the other command line, and the Rust one only for what
/// `$PHUX_TEST_CLI_LACKS` names, with a comma after each: a command, two words
/// of one, or `--remote`. Without a word, `phux` is `attach`. What the Rust one
/// answers is written down in `asked`.
fn chooser(blood: &Path, rust: &Path, asked: Option<&Path>) -> String {
    let notes = asked.map_or_else(String::new, |asked| {
        format!(
            "printf '%s\\t%s\\n' \"$one\" '{}' >>'{}'; ",
            this_test(),
            asked.display()
        )
    });
    let lacks = std::env::var("PHUX_TEST_CLI_LACKS").unwrap_or_default();
    format!(
        r#"word= both= dials= skip=
for a in "$@"; do
  if [ "$skip" ]; then skip=; continue; fi
  case "$a" in
    --) break ;;
    --remote=*) dials=--remote ;;
    --remote) dials=--remote skip=1 ;;
    --socket|--color|--rec) skip=1 ;;
    -h|--help|-V|--version|--skill*|--capabilities) word=${{word:--}} ;;
    -*) ;;
    *) if [ -z "$word" ]; then word=$a; elif [ -z "$both" ]; then both="$word $a"; fi ;;
  esac
done
for one in "${{word:-attach}}" "$both" "$dials"; do
  case ",{lacks}," in *",${{one:--}},"*) {notes}exec '{rust}' "$@" ;; esac
done
exec '{blood}' "$@"
"#,
        rust = rust.display(),
        blood = blood.display(),
    )
}

fn script(path: &Path, text: &str) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, format!("#!/bin/sh\n{text}"))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// `phux mcp`, the tool server, of the `phux` under test.
pub fn mcp() -> std::process::Command {
    let mut command = std::process::Command::new(phux_bin());
    command.arg("mcp");
    command
}

pub fn manifest_dir() -> &'static Path {
    static DIR: OnceLock<String> = OnceLock::new();
    Path::new(DIR.get_or_init(|| {
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("run under `cargo test` or `cargo nextest`, which export CARGO_MANIFEST_DIR")
    }))
}
