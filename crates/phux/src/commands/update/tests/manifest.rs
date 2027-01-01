//! A manifest read while the channel is being published.

use super::*;

const OLD: &str = "2026-01-01T00:00:00Z";

/// A blood manifest that names `sha`, made at `made`.
fn body(sha: &str, made: &str) -> String {
    manifest(Channel::Blood, "9.9.9", &sha.repeat(40), UNUSED_DIGEST).replace(OLD, made)
}

fn signed(body: &str) -> String {
    TestKey::new(RELEASE_SEED).sign(body.as_bytes())
}

fn now() -> String {
    jiff::Timestamp::now().to_string()
}

/// The channel serves `stale`, with a signature that is not its own.
fn torn(stale: String) -> FakeReleases {
    let mut fake = FakeReleases::new("v0.13.0");
    fake.manifests.insert(Channel::Blood.as_str(), stale);
    let url = shared::manifest_signature_url(Channel::Blood);
    fake.serve(&url, signed("another manifest").into_bytes());
    fake
}

fn check_blood(fake: &FakeReleases) -> Result<Outcome, UpdateError> {
    run(
        fake,
        direct(Path::new("/home/ada/.local/bin/phux")),
        Handoff::Skipped,
        &UpdateOpts {
            channel: Some(ChannelArg::Blood),
            ..check()
        },
    )
}

fn offered(outcome: &Outcome) -> Option<&str> {
    outcome.plan.target.commit()
}

#[test]
fn the_newest_build_is_taken_once_its_manifest_and_signature_fit() -> Result<(), UpdateError> {
    let fake = torn(body("a", OLD));
    let (half, whole) = (body("b", &now()), body("c", &now()));
    *fake.anew.borrow_mut() = VecDeque::from([
        Err(UpdateError::Fetch("gone for a moment".to_owned())),
        Ok((half, signed("another manifest"))),
        Ok((whole.clone(), signed(&whole))),
    ]);
    let outcome = check_blood(&fake)?;
    assert_eq!(offered(&outcome), Some("c".repeat(40).as_str()));
    Ok(())
}

#[test]
fn a_publish_that_does_not_end_changes_nothing_and_says_so() {
    let half = body("b", &now());
    let fake = torn(half.clone());
    *fake.anew.borrow_mut() = VecDeque::from([Ok((half, signed("another manifest")))]);
    let refused = check_blood(&fake).unwrap_err();
    let refused = refused.to_string();
    let why = "the blood channel is being published just now; nothing was changed";
    let installed = concat!("installed is phux ", env!("CARGO_PKG_VERSION"));
    assert!(refused.starts_with(why), "{refused}");
    assert!(refused.contains(installed), "{refused}");
}

/// The first one can be from before the publish, and would say that nothing is new.
#[test]
fn a_manifest_that_does_not_fit_is_not_believed_when_no_other_is_read() {
    let fake = torn(body("a", OLD));
    *fake.anew.borrow_mut() = VecDeque::from([Err(UpdateError::Fetch("no answer".to_owned()))]);
    let refused = check_blood(&fake).unwrap_err().to_string();
    assert!(refused.starts_with("no answer"), "{refused}");
}

#[test]
fn an_old_manifest_whose_signature_never_fits_is_read_without_a_wait() -> Result<(), UpdateError> {
    let fake = torn(body("a", OLD));
    let old = || Ok((body("a", OLD), signed("another manifest")));
    *fake.anew.borrow_mut() = VecDeque::from([old(), old()]);
    let outcome = check_blood(&fake)?;
    assert_eq!(offered(&outcome), Some("a".repeat(40).as_str()));
    assert_eq!(fake.anew.borrow().len(), 1);
    Ok(())
}

#[test]
fn a_manifest_that_is_away_for_a_moment_is_read_again() -> Result<(), UpdateError> {
    let whole = body("b", &now());
    let fake = FakeReleases::new("v0.13.0");
    *fake.anew.borrow_mut() = VecDeque::from([
        Err(UpdateError::Fetch("not listed".to_owned())),
        Ok((whole.clone(), signed(&whole))),
    ]);
    let outcome = check_blood(&fake)?;
    assert_eq!(offered(&outcome), Some("b".repeat(40).as_str()));
    Ok(())
}

#[test]
fn a_manifest_that_stays_away_is_said_in_the_words_of_the_first_try() {
    let fake = FakeReleases::new("v0.13.0");
    *fake.anew.borrow_mut() = VecDeque::from([Err(UpdateError::Fetch("not listed".to_owned()))]);
    let refused = check_blood(&fake).unwrap_err();
    assert!(
        refused.to_string().starts_with("no blood manifest"),
        "{refused}"
    );
    assert_eq!(refused.remedy(), "run `phux update` again in a minute");
}
