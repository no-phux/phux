//! Unit tests for `phux new`.

use super::empty::empty_session_json;
use super::naming::{
    RANDOM_NAME_ATTEMPTS, fresh_session_name, requested_session_name, unique_session_name,
};
use super::{new_session_json, seed_cwd};
use std::path::{Path, PathBuf};

use phux_config::{NameRng, random_name};

#[test]
fn empty_session_json_pins_the_contract_shape() {
    let doc = empty_session_json("parked");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["session"], "parked");
    assert!(doc["terminal_id"].is_null());
    assert_eq!(doc["empty"], true);
    assert_eq!(doc["keep_empty"], true);
    assert_eq!(doc.as_object().map(serde_json::Map::len), Some(5));
}

const CWD: &str = "/home/me/proj";

/// The first `count` names a generator seeded with `seed` will produce.
fn picks(seed: u64, count: usize) -> Vec<String> {
    let mut rng = NameRng::seeded(seed);
    (0..count).map(|_| random_name(&mut rng)).collect()
}

/// `fresh_session_name` for the random-name template, seeded with 4.
fn fresh_random(existing: &[String]) -> String {
    fresh_session_name(
        existing,
        "${random-name}",
        Path::new(CWD),
        &mut NameRng::seeded(4),
    )
}

#[test]
fn fresh_session_name_takes_a_free_random_pick() {
    let expected = picks(4, 1).remove(0);
    assert_eq!(fresh_random(&["other".to_owned()]), expected);
}

/// A taken pick is retried with the next draw rather than suffixed.
#[test]
fn fresh_session_name_retries_a_taken_random_pick() {
    let sequence = picks(4, 2);
    assert_ne!(sequence[0], sequence[1], "seed must yield distinct picks");
    assert_eq!(fresh_random(&sequence[..1]), sequence[1]);
}

#[test]
fn a_suffixed_name_stays_within_the_byte_limit() {
    let base = "é".repeat(128);
    let name = unique_session_name(std::slice::from_ref(&base), &base);
    assert!(
        name.len() <= phux_client::rename::MAX_SESSION_NAME_BYTES,
        "{}",
        name.len()
    );
    assert!(name.ends_with("-2"));
}

#[test]
fn fresh_session_name_falls_back_to_a_numeric_suffix() {
    let existing = picks(4, RANDOM_NAME_ATTEMPTS);
    let name = fresh_random(&existing);
    assert_eq!(name, format!("{}-2", existing[0]));
    assert!(!existing.contains(&name));
}

/// A generated name obeys the rule an explicit one does: `phux new` run
/// in a directory named `@proj` made a session `@proj`, which every
/// selector reads as a pane id.
#[test]
fn fresh_session_name_is_addressable_whatever_the_directory() {
    let mut rng = NameRng::seeded(4);
    for (dir, template, expected) in [
        ("/work/@proj", "${cwd-basename}", "_proj"),
        ("/work/#notes", "${cwd-basename}", "_notes"),
        ("/work/a:b", "${cwd-basename}", "a_b"),
        ("/work/proj", "main:${cwd-basename}", "main_proj"),
        ("/work", "#tag", "_tag"),
        ("/work", "%agent", "_agent"),
        ("/work", "^key", "_key"),
        ("/work", "devbox/@7", "devbox/_7"),
        ("/work", "@a/@b:c", "_a/_b_c"),
        ("/work", ".", "_"),
        ("/work", "=", "_"),
        ("/work", ".config", ".config"),
        ("/work", "x@y", "x@y"),
        ("/work", "a\tb\u{7f}", "a_b_"),
        ("/work", "  ", "default"),
    ] {
        let name = fresh_session_name(&[], template, Path::new(dir), &mut rng);
        assert_eq!(name, expected, "{dir} {template}");
        assert_eq!(phux_client::rename::check_session_name(&name), Ok(()));
    }
    let long = fresh_session_name(&[], &"\u{20ac}".repeat(100), Path::new("/work"), &mut rng);
    assert_eq!(phux_client::rename::check_session_name(&long), Ok(()));
}

#[test]
fn fresh_session_name_suffixes_a_deterministic_template() {
    let mut rng = NameRng::seeded(4);
    assert_eq!(
        fresh_session_name(&[], "default", Path::new(CWD), &mut rng),
        "default"
    );
    assert_eq!(
        fresh_session_name(
            &["proj".to_owned()],
            "${cwd-basename}",
            Path::new(CWD),
            &mut rng
        ),
        "proj-2"
    );
}

/// `phux new --json` pins `schema_version` 1 plus the two documented
/// fields — the shape `docs/scripting.md#creating-panes-and-sessions` promises.
#[test]
fn new_session_json_pins_the_contract_shape() {
    let doc = new_session_json("work", 2);
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["session"], "work");
    assert_eq!(doc["terminal_id"], 2);
    assert_eq!(doc.as_object().map(serde_json::Map::len), Some(3));
}

/// A session `phux new` creates is persistent, named or not; `--ephemeral`
/// opts out; `--empty` is always persistent, since an ephemeral session is
/// never empty.
#[test]
fn new_sessions_are_persistent_unless_ephemeral() {
    use phux_protocol::wire::frame::SessionLifetime::{Ephemeral, Persistent};
    assert_eq!(super::session_lifetime(false, false), Persistent);
    assert_eq!(super::session_lifetime(false, true), Ephemeral);
    assert_eq!(super::session_lifetime(true, false), Persistent);
}

#[test]
fn seed_cwd_defaults_a_local_session_to_the_client_cwd() {
    let expected = std::env::current_dir()
        .expect("test cwd")
        .to_string_lossy()
        .into_owned();
    assert_eq!(seed_cwd(None, false), Some(expected));
    assert_eq!(
        seed_cwd(Some(PathBuf::from("/elsewhere")), false),
        Some("/elsewhere".to_owned())
    );
}

/// A remote server gets no client-cwd default (a local path names
/// nothing there), but an explicit `--cwd` is still sent verbatim.
#[test]
fn seed_cwd_sends_only_an_explicit_cwd_to_a_remote() {
    assert_eq!(seed_cwd(None, true), None);
    assert_eq!(
        seed_cwd(Some(PathBuf::from("/srv/work")), true),
        Some("/srv/work".to_owned())
    );
}

/// The positional and `-s` spellings agree or conflict; they never
/// silently pick one.
#[test]
fn requested_session_name_merges_the_two_spellings() {
    let merged = |positional: Option<&str>, flag: Option<&str>| {
        requested_session_name(
            positional.map(str::to_owned),
            flag.map(str::to_owned),
            false,
        )
    };
    let named = |name: &str| Some(Some(name.to_owned()));
    assert_eq!(merged(Some("a"), None).ok(), named("a"));
    assert_eq!(merged(None, Some("b")).ok(), named("b"));
    assert_eq!(merged(Some("a"), Some("a")).ok(), named("a"));
    assert_eq!(
        merged(Some("a"), Some("b")),
        Err(std::process::ExitCode::from(crate::exit_codes::EXIT_USAGE))
    );
    assert_eq!(merged(None, None).ok(), Some(None));
}

#[test]
fn unique_session_name_uses_the_base_then_numeric_suffixes() {
    // Free base ⇒ the base verbatim (no "-2" churn, no bare "0").
    assert_eq!(unique_session_name(&[], "default"), "default");
    assert_eq!(
        unique_session_name(&["other".to_owned()], "default"),
        "default",
    );
    // Base taken ⇒ first free `base-N`, starting at 2.
    assert_eq!(
        unique_session_name(&["default".to_owned()], "default"),
        "default-2",
    );
    assert_eq!(
        unique_session_name(&["default".to_owned(), "default-2".to_owned()], "default",),
        "default-3",
    );
    // A non-default template base works the same way.
    assert_eq!(unique_session_name(&["phux".to_owned()], "phux"), "phux-2");
}

/// A seed that did not start is one line naming the cause and one naming
/// the next command; the operation identity stays in `error.recovery`.
#[test]
fn a_failed_seed_names_the_cause_and_the_next_command() -> Result<(), Box<dyn std::error::Error>> {
    use phux_protocol::api::{LaunchDiagnostic, LaunchStage};
    use phux_protocol::ids::{ResourceKey, Revision};
    use phux_protocol::wire::frame::Committed;

    let operation = phux_client::org::mint_operation();
    let key = ResourceKey::new([0x72; 16]).ok_or("a nonzero key")?;
    let receipt = Committed::new(operation, Revision::new(1)).with_resource(Some(key));
    let pane = phux_client::org::KeyNames::new([*key.as_bytes()]).display(*key.as_bytes());
    let missing = |stage| LaunchDiagnostic {
        stage,
        errno: Some(2),
    };

    let cwd = super::create::launch_failed_error(
        "nocwd",
        None,
        Some("/nonexistent"),
        Some(&missing(LaunchStage::Cwd)),
        &receipt,
    );
    assert_eq!(cwd.code, "spawn_failed");
    assert_eq!(
        cwd.message,
        "couldn't start a shell in session nocwd: /nonexistent doesn't exist"
    );
    assert_eq!(
        cwd.remedy,
        format!(
            "the session is kept; fix that, then `phux relaunch {pane}`, \
             or close it with `phux kill nocwd --yes`"
        )
    );
    let doc = phux_client::contract::error_document(&cwd, 1);
    assert_eq!(doc["error"]["recovery"]["operation_id"], operation.to_hex());
    assert!(!cwd.message.contains(&operation.to_hex()));

    let command = ["nosuchcmd".to_owned()];
    let cmd = super::create::launch_failed_error(
        "my work",
        Some(&command),
        None,
        Some(&missing(LaunchStage::Exec)),
        &receipt,
    );
    assert_eq!(
        cmd.message,
        "couldn't start `nosuchcmd` in session my work: command not found"
    );
    assert!(
        cmd.remedy
            .contains(&format!("`phux relaunch {pane} --approve-raw`"))
            && cmd.remedy.contains("`phux kill 'my work' --yes`"),
        "{}",
        cmd.remedy
    );
    for line in [&cwd.message, &cwd.remedy, &cmd.message, &cmd.remedy] {
        assert!(line.len() < 160, "{line}");
    }
    Ok(())
}
