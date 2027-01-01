//! The phases an update reports while it works.

use super::super::progress::Phase;
use super::*;

/// Run `execute` and record every phase it reports.
fn record(fake: &FakeReleases, install: Install, opts: &UpdateOpts) -> Vec<Phase> {
    let seen = RefCell::new(Vec::new());
    let progress = |phase: Phase| seen.borrow_mut().push(phase);
    let handoff = |which| asked(which, &Handoff::Upgrading);
    let release_key = TestKey::new(RELEASE_SEED).public();
    let run = |installed| {
        execute(
            opts,
            &UpdateEnv {
                releases: fake,
                handoff: &handoff,
                progress: &progress,
                install,
                installed,
                release_keys: &[&release_key],
                server_bundle: None,
                desktop: None,
            },
        )
    };
    own_build().and_then(run).unwrap();
    seen.into_inner()
}

/// A phase's kind, without the paths a download carries.
fn kinds(phases: &[Phase]) -> Vec<&'static str> {
    phases
        .iter()
        .map(|phase| match phase {
            Phase::Checking(_) => "checking",
            Phase::Publishing(_) => "publishing",
            Phase::Downloading { .. } => "downloading",
            Phase::Verifying => "verifying",
            Phase::Installing => "installing",
            Phase::HandingOff => "handing-off",
        })
        .collect()
}

#[test]
fn a_full_update_reports_each_phase_in_order() {
    let scratch = tempfile::tempdir().unwrap();
    let bin = seed_bin(scratch.path());
    let mut fake = FakeReleases::new("v9.9.9");
    publish(&mut fake, scratch.path(), "v9.9.9");
    let phases = record(
        &fake,
        direct(&bin.join("phux")),
        &UpdateOpts {
            no_restart: false,
            ..opts()
        },
    );
    assert_eq!(
        kinds(&phases),
        [
            "checking",
            "downloading",
            "verifying",
            "installing",
            "handing-off"
        ]
    );
    assert_eq!(phases[0], Phase::Checking(Channel::Stable));
    assert!(
        matches!(&phases[1], Phase::Downloading { version, .. } if version == "v9.9.9"),
        "{phases:?}"
    );
}

#[test]
fn a_check_only_reads_the_manifest_and_no_restart_skips_the_handoff() {
    let scratch = tempfile::tempdir().unwrap();
    let bin = seed_bin(scratch.path());
    let mut fake = FakeReleases::new("v9.9.9");
    publish(&mut fake, scratch.path(), "v9.9.9");
    let checked = record(&fake, direct(&bin.join("phux")), &check());
    assert_eq!(kinds(&checked), ["checking"]);
    let installed = record(&fake, direct(&bin.join("phux")), &opts());
    assert_eq!(
        kinds(&installed),
        ["checking", "downloading", "verifying", "installing"]
    );
}
