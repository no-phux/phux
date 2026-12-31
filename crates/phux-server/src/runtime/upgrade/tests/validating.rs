use super::super::PROBE_TIMEOUT;
use super::super::validate::*;
use super::support::*;
use std::time::Duration;

use phux_config::instance::BuildKind;

/// `config check` runs before the irreversible exec: a replacement that
/// cannot load this host's config aborts with the loader's diagnostic.
#[test]
fn validate_binary_requires_version_and_config_check() {
    let dir = tempfile::tempdir().unwrap();
    let good = write_stub_phux(
        dir.path(),
        "#!/bin/sh\ncase \"$1\" in\n--version|config) exit 0 ;;\n*) exit 1 ;;\nesac\n",
    );
    validate_binary(&good).expect("a coherent replacement image must pass");

    let bad = write_stub_phux(
        dir.path(),
        "#!/bin/sh\n\
         case \"$1\" in\n\
         --version) echo phux 0; exit 0 ;;\n\
         config) echo 'extends layer missing' >&2; exit 1 ;;\n\
         *) exit 0 ;;\n\
         esac\n",
    );
    let err = validate_binary(&bad).expect_err("a broken config must abort the upgrade");
    let message = err.to_string();
    assert!(
        message.contains("config check"),
        "validation error must name the probe: {message}"
    );
    assert!(
        message.contains("extends layer missing"),
        "validation error must carry the loader diagnostic: {message}"
    );
}

#[test]
fn a_production_server_never_hot_swaps_into_a_dev_build() {
    use BuildKind::{Dev, Local, Release};
    for current in [Release, Local] {
        let refusal = upgrade_kind_refusal(current, Some(Dev))
            .expect("a dev build must never replace a production server");
        assert!(refusal.contains("a dev build"), "{refusal}");
    }
    // A stamped release only ever becomes another stamped release: a
    // copied-out local `--release` build or a pre-probe binary is refused.
    assert!(upgrade_kind_refusal(Release, Some(Local)).is_some());
    assert!(upgrade_kind_refusal(Release, None).is_some());
    assert!(upgrade_kind_refusal(Release, Some(Release)).is_none());
    // An unstamped server can move onto a release; dev servers are free.
    assert!(upgrade_kind_refusal(Local, Some(Release)).is_none());
    assert!(upgrade_kind_refusal(Local, None).is_none());
    assert!(upgrade_kind_refusal(Dev, Some(Release)).is_none());
    assert!(upgrade_kind_refusal(Dev, Some(Dev)).is_none());
}

/// The candidate's verdict on the staged blob decides the upgrade, and the
/// file comes back rewound for the real resume either way. A candidate that
/// predates the check answers `--version`, which must not block an upgrade.
#[test]
fn the_candidate_vets_the_blob_before_the_irreversible_exec() {
    use std::io::{Read as _, Seek as _, Write as _};

    let blob = |bytes: &[u8]| {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        file.rewind().unwrap();
        file
    };
    let dir = tempfile::tempdir().unwrap();

    let refuses = write_stub_phux(
        dir.path(),
        "#!/bin/sh\ncat >/dev/null\necho 'unsupported upgrade blob version 2' >&2\nexit 1\n",
    );
    let usual = std::path::Path::new("/run/phux2.sock");
    let error = preflight_blob(&refuses, usual, &mut blob(b"{}"), PROBE_TIMEOUT).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported upgrade blob version 2"),
        "{error}"
    );

    let older = write_stub_phux(dir.path(), "#!/bin/sh\necho 'phux 0.115.0'\n");
    let takes_lock = preflight_blob(&older, usual, &mut blob(b"{}"), PROBE_TIMEOUT)
        .expect("an older candidate is not refused");
    assert!(!takes_lock, "it would wait for what its own process has");

    let reads = write_stub_phux(
        dir.path(),
        "#!/bin/sh\ncat >/dev/null\necho upgrade-blob-readable\n",
    );
    let mut staged = blob(b"staged");
    preflight_blob(&reads, usual, &mut staged, PROBE_TIMEOUT).expect("readable");
    let mut left = String::new();
    staged.read_to_string(&mut left).unwrap();
    assert_eq!(left, "staged", "the resume must read from the start");

    // It would take a server of any other name for one of 1.x.
    let own = std::path::Path::new("/run/s");
    let no = preflight_blob(&reads, own, &mut staged, PROBE_TIMEOUT).unwrap_err();
    assert!(no.to_string().contains("serves no socket but"));
    let any_name = write_stub_phux(
        dir.path(),
        "#!/bin/sh\ncat >/dev/null\necho upgrade-blob-readable\necho upgrade-any-socket-name\necho upgrade-store-lock-taken-over\n",
    );
    let takes_lock =
        preflight_blob(&any_name, own, &mut staged, PROBE_TIMEOUT).expect("it serves any name");
    assert!(takes_lock);
}

/// A candidate that can't read the config says why on stdout, and so does the
/// refusal: "exited with 1" leaves a person nothing to fix.
#[test]
fn a_refused_config_names_the_setting() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let refuses = write_stub_phux(
        dir.path(),
        "#!/bin/sh\n[ \"$1\" = config ] || exit 0\necho 'theme.nmae: unknown key'\n\
         echo 'a warning' >&2\nexit 1\n",
    );
    let answer = validate_binary(&refuses).map_err(|error| error.to_string());
    assert!(
        matches!(&answer, Err(why) if why.contains("theme.nmae: unknown key") && why.contains("a warning")),
        "{answer:?}"
    );
    Ok(())
}

/// A hung candidate costs the deadline, not the server: it is killed and
/// reaped by its own PID, and the upgrade is refused while the panes are ours.
#[test]
fn a_hung_candidate_is_killed_and_reaped_at_the_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("pid");
    let hangs = write_stub_phux(
        dir.path(),
        &format!(
            "#!/bin/sh\necho $$ > {}\nexec sleep 60\n",
            pid_file.display()
        ),
    );
    let started = std::time::Instant::now();
    let error = probe_within(
        std::process::Command::new(&hangs).arg("--version"),
        None,
        Duration::from_secs(2),
    )
    .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(30));
    let message = error.to_string();
    assert!(message.contains("--version"), "{message}");
    assert!(message.contains("did not answer within 2s"), "{message}");

    let pid: i32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // A zombie still answers `kill(pid, 0)`; only a reaped child is gone.
    // SAFETY: `kill` has no memory-safety preconditions; signal 0 delivers
    // nothing and only tests that the PID exists.
    let rc = unsafe { libc::kill(pid, 0) };
    assert_eq!(rc, -1, "pid {pid} was not reaped");
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
}

/// A child stuck in the kernel ignores `SIGKILL`, so giving up on the reap
/// must not wait for it, and a child that does die is seen.
#[test]
fn the_reap_after_a_kill_gives_up_at_its_grace() {
    assert!(!reaped_within(Duration::from_millis(20), || false));

    let mut polls = 0;
    assert!(reaped_within(Duration::from_secs(5), || {
        polls += 1;
        polls == 3
    }));
}

/// A child that leaves a descendant holding its output does not hold the
/// probe open, and what it wrote still decides the verdict.
#[test]
fn a_descendant_left_behind_does_not_hold_a_probe_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_stub_phux(dir.path(), "#!/bin/sh\nsleep 5 &\necho answered\n");
    let started = std::time::Instant::now();
    let output = probe_within(
        &mut std::process::Command::new(&path),
        None,
        Duration::from_secs(4),
    )
    .unwrap();
    assert_eq!(output.stdout, b"answered\n");
    assert!(started.elapsed() < Duration::from_secs(4));
}

/// The first `exec` of a fresh copy can be killed by the kernel after the
/// child already took part of the blob. The retry reads it from the start,
/// so a healthy candidate is not refused on half a blob.
#[cfg(target_os = "macos")]
#[test]
fn a_retried_probe_reads_the_blob_from_the_start() {
    use std::io::{Seek as _, Write as _};

    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("first-attempt");
    let path = write_stub_phux(
        dir.path(),
        &format!(
            "#!/bin/sh\nseen=$(cat)\nif [ ! -e {0} ]; then\n  : > {0}\n  kill -9 $$\nfi\nprintf %s \"$seen\"\n",
            marker.display()
        ),
    );
    let mut staged = tempfile::tempfile().unwrap();
    staged.write_all(b"staged").unwrap();
    staged.rewind().unwrap();
    let output = probe_within(
        &mut std::process::Command::new(&path),
        Some(&mut staged),
        Duration::from_secs(10),
    )
    .unwrap();
    assert!(marker.exists(), "the first attempt must have been killed");
    assert_eq!(output.stdout, b"staged");
}
