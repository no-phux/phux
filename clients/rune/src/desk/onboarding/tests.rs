//! Onboarding's state: steps, resuming, and what the CLI said.

use rune::prefs::Prefs;

use super::*;
use crate::launch::Resolved;

fn desk(prefs: Prefs) -> Desk {
    let mut desk = Desk::with_preferences(&Resolved::offline("onboarding"), None, prefs);
    desk.launch.aimed = false;
    desk
}

fn skills(detected: &[&str]) -> Probe<Vec<AgentSkill>> {
    Probe::Ready(
        detected
            .iter()
            .map(|agent| AgentSkill {
                agent: (*agent).to_owned(),
                detected: true,
                ..AgentSkill::default()
            })
            .collect(),
    )
}

/// Finishing onboarding taught the keys, so the "New here?" tip stays away;
/// skipping it still gets the tip (`quitting_mid_way_resumes_at_the_step`).
#[test]
fn finishing_onboarding_skips_the_tour_tip() {
    let mut desk = desk(Prefs::memory());
    desk.onboarding.keep_alive = false;
    desk.start_using();
    desk.first_run();
    assert!(!desk.onboarding.open);
    assert!(desk.notice.is_none(), "no tip after onboarding");
}

#[test]
fn quitting_mid_way_resumes_at_the_step() {
    let dir = std::env::temp_dir().join(format!("phux-rune-onb-{}", std::process::id()));
    let file = dir.join("prefs.json");
    let mut first = desk(Prefs::at(&file));
    first.first_run();
    assert!(first.onboarding.open);
    assert_eq!(first.onboarding.step, Step::Welcome);
    first.onboarding_continue();
    first.onboarding_continue();
    assert_eq!(first.onboarding.step, Step::Agents);
    drop(first);

    let mut again = desk(Prefs::at(&file));
    again.first_run();
    assert!(again.onboarding.open);
    assert_eq!(
        again.onboarding.step,
        Step::Agents,
        "picks up where it was left"
    );
    again.skip_onboarding();
    drop(again);

    let mut after = desk(Prefs::at(&file));
    after.first_run();
    assert!(!after.onboarding.open, "never opens on its own once done");
    assert!(after.notice.is_some(), "the tour's tip instead");
    after.open_onboarding();
    assert_eq!(
        after.onboarding.step,
        Step::Welcome,
        "reopening starts over"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_shared_step_is_where_another_client_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = desk(Prefs::memory());
    first.onboarding_dir = Some(dir.path().to_path_buf());
    first.first_run();
    first.onboarding_continue();
    first.onboarding_continue();
    assert_eq!(first.onboarding.step, Step::Agents);
    assert_eq!(
        first.prefs.get::<String>(super::STEP_KEY).as_deref(),
        Some(Step::Agents.id()),
        "prefs stay a mirror"
    );
    assert_eq!(
        phux_config::onboarding::read(dir.path()),
        Some(phux_config::onboarding::OnboardingStep::Agents)
    );
    drop(first);

    let mut again = desk(Prefs::memory());
    again.onboarding_dir = Some(dir.path().to_path_buf());
    again.first_run();
    assert_eq!(
        again.onboarding.step,
        Step::Agents,
        "shared step, empty prefs"
    );
    again.skip_onboarding();
    assert_eq!(
        phux_config::onboarding::read(dir.path()),
        Some(phux_config::onboarding::OnboardingStep::Done)
    );

    let mut after = desk(Prefs::memory());
    after.onboarding_dir = Some(dir.path().to_path_buf());
    after.first_run();
    assert!(!after.onboarding.open, "shared done suppresses first-run");
}

#[test]
fn a_shared_done_step_suppresses_first_run_over_a_saved_step() {
    let dir = tempfile::tempdir().unwrap();
    phux_config::onboarding::write(dir.path(), phux_config::onboarding::OnboardingStep::Done)
        .unwrap();
    let mut prefs = Prefs::memory();
    let _ = prefs.set(super::STEP_KEY, Step::Agents.id());
    let mut desk = desk(prefs);
    desk.onboarding_dir = Some(dir.path().to_path_buf());
    desk.first_run();
    assert!(
        !desk.onboarding.open,
        "shared done wins over the prefs step"
    );
}

#[test]
fn a_development_run_never_opens_it_on_its_own() {
    let mut desk = desk(Prefs::memory());
    desk.launch.aimed = true;
    desk.first_run();
    assert!(!desk.onboarding.open);
}

#[test]
fn bringing_your_setup_shows_only_with_an_agent() {
    let mut desk = desk(Prefs::memory());
    desk.open_onboarding();
    desk.go_to(Step::Agents);
    desk.onboarding.skills = skills(&["pi"]);
    desk.onboarding_continue();
    assert_eq!(desk.onboarding.step, Step::Machines, "no agent to do it");
    desk.onboarding_back();
    assert_eq!(desk.onboarding.step, Step::Agents);
    desk.onboarding.skills = skills(&["codex"]);
    desk.onboarding_continue();
    assert_eq!(desk.onboarding.step, Step::Migrate);
    assert_eq!(desk.onboarding.migrators(), ["codex"]);
}

#[test]
fn keys_continue_step_back_and_skip() {
    let key = |key| crate::keys::plain(key);
    let mut desk = desk(Prefs::memory());
    desk.open_onboarding();
    assert!(desk.onboarding_key(&key(Key::Enter)));
    assert_eq!(desk.onboarding.step, Step::Look);
    desk.open_grant_sheet();
    assert!(desk.onboarding_key(&key(Key::Escape)));
    assert!(
        !desk.onboarding.grant_sheet,
        "Escape closes the sheet first"
    );
    assert_eq!(desk.onboarding.step, Step::Look);
    assert!(desk.onboarding_key(&key(Key::Escape)));
    assert_eq!(desk.onboarding.step, Step::Welcome);
    assert!(desk.onboarding_key(&key(Key::Escape)));
    assert!(!desk.onboarding.open, "Escape on the first step skips");
}

#[test]
fn a_grant_coming_through_moves_on_to_the_next() {
    let perms = |granted: &[Service]| Permissions {
        services: Service::ALL
            .map(|s| {
                let grant = if granted.contains(&s) {
                    Grant::Granted
                } else {
                    Grant::Denied
                };
                (s, grant)
            })
            .to_vec(),
        ..Permissions::default()
    };
    let mut rt = crate::test_support::runtime(
        desk(Prefs::memory()),
        crate::ui::view,
        (1100.0, 720.0),
        rune::Env::new(true, 2.0),
    );
    rt.update(|d, tx| {
        d.open_onboarding();
        d.go_to(Step::Agents);
        d.open_grant_sheet();
        d.onboarding.pending = Some(Service::FullDiskAccess);
        let answer = |d: &mut Desk, granted: &[Service]| {
            d.onboarding
                .done
                .sender
                .send(Done::Permissions(Ok(perms(granted))))
                .unwrap();
        };
        answer(d, &[Service::ScreenRecording]);
        d.pump_onboarding(tx);
        assert_eq!(
            d.onboarding.pending,
            Some(Service::FullDiskAccess),
            "still waiting on it"
        );
        answer(d, &[Service::FullDiskAccess, Service::ScreenRecording]);
        d.pump_onboarding(tx);
        assert_eq!(d.onboarding.pending, None, "it came through");
    });
    for t in [0.0, 0.5, 1.0] {
        rt.frame(t);
    }
    rt.update(|_, tx| assert_eq!(tx.focused(), Some("grant-accessibility")));
    rt.update(|d, tx| {
        d.onboarding.pending = Some(Service::Accessibility);
        d.close_grant_sheet();
        d.pump_onboarding(tx);
        assert_eq!(d.onboarding.pending, None, "closing the sheet forgets it");
    });
}

#[test]
fn a_missing_command_reads_as_update_phux() {
    let probe: Probe<()> = Probe::from(Err("error: unrecognized subcommand 'skill'".into()));
    assert_eq!(probe, Probe::Unsupported);
    let probe: Probe<()> = Probe::from(Err("timed out".into()));
    assert_eq!(probe, Probe::Failed("timed out".into()));
}

#[test]
fn starting_an_agent_ends_onboarding_after_its_skill() {
    let mut desk = desk(Prefs::memory());
    desk.open_onboarding();
    desk.go_to(Step::Done);
    desk.onboarding.skills = skills(&["claude"]);
    desk.start_agent("claude");
    assert!(!desk.onboarding.open, "onboarding is over");
    assert_eq!(desk.onboarding.starting.as_deref(), Some("claude"));
    assert!(desk.onboarding.installing, "the skill goes in first");

    let mut installed = skills(&["claude"]);
    if let Probe::Ready(s) = &mut installed {
        s[0].skill = Some("installed".into());
    }
    desk.onboarding.skills = installed;
    desk.onboarding.starting = None;
    desk.start_agent("claude");
    assert_eq!(desk.onboarding.starting, None, "in place: it starts now");
}

/// A fresh install has nothing new to tell: no lit bell on the first run,
/// and the next release lights it.
#[test]
fn a_first_run_starts_with_the_bell_out() -> Result<(), String> {
    let mut desk = desk(Prefs::memory());
    if !desk.news.unread {
        return Err("the fixture starts unread".to_owned());
    }
    desk.first_run();
    if !desk.onboarding.open || desk.news.unread {
        return Err("a fresh install has an unread bell".to_owned());
    }
    desk.prefs
        .set("news_seen", "an older note")
        .map_err(|e| e.to_string())?;
    if !crate::desk::news::News::load(&desk.prefs).unread {
        return Err("a newer release does not light it".to_owned());
    }
    Ok(())
}
