//! The update card and Settings' own line, in every state an update across a
//! protocol major can leave them.
use super::*;
use crate::updates::{Release, VERSION, own_protocol};

/// The major after this app's: 2.0, for an app of 1.x.
const NEXT: &str = "2.0";

/// The app's feed offers a version of protocol `protocol`.
fn offer(d: &mut Desk, version: &str, protocol: &str) {
    d.updater.install = Ok("/not-an-installed-app".into());
    d.updater.release = Some(Release {
        version: version.to_owned(),
        sha256: String::new(),
        size: 1,
        protocol: protocol.to_owned(),
    });
}

/// This computer's phux is 1.9.0 with `target` out, or up to date.
fn phux(d: &mut Desk, target: Option<(&str, &str)>) {
    let own = own_protocol();
    d.updater
        .hold_for_test(target.map_or(own.as_str(), |(_, protocol)| protocol));
    if let Some(cli) = &mut d.updater.cli {
        let version = target.map_or("1.9.0", |(version, _)| version);
        "1.9.0".clone_into(&mut cli.current);
        version.clone_into(&mut cli.target);
        version.clone_into(&mut cli.target_label);
        cli.available = target.is_some();
        cli.protocol_current = Some(own.clone());
    }
}

/// `names` were listed by this app, so their servers speak to it.
fn machines(d: &mut Desk, names: &[&str]) {
    for name in names {
        (d.machines.glances).insert(Some((*name).to_owned()), Ok(Vec::new()));
    }
}

/// The state, how it comes about, its heading, and whether the app can be
/// taken anyway.
const STATES: [(&str, Open, &str, bool); 7] = [
    (
        "server-first",
        |d| {
            offer(d, "2.0.0", NEXT);
            phux(d, Some(("1.10.0", &own_protocol())));
        },
        "A phux update is ready",
        true,
    ),
    (
        "app-waits-here",
        |d| {
            offer(d, "2.0.0", NEXT);
            phux(d, None);
        },
        "Phux app 2.0.0 waits for a server",
        true,
    ),
    (
        "app-waits-machines",
        |d| {
            offer(d, "2.0.0", NEXT);
            phux(d, Some(("2.0.0", NEXT)));
            machines(d, &["attic", "mini"]);
        },
        "Phux app 2.0.0 waits for your servers",
        true,
    ),
    (
        "app-waits-managed-elsewhere",
        |d| {
            offer(d, "2.0.0", NEXT);
            phux(d, Some(("2.0.0", NEXT)));
            if let Some(cli) = &mut d.updater.cli {
                cli.mutable = false;
                cli.native_command = Some("brew upgrade phux".to_owned());
            }
        },
        "Phux app 2.0.0 waits for a server",
        true,
    ),
    (
        "app-with-server",
        |d| {
            offer(d, "2.0.0", NEXT);
            phux(d, Some(("2.0.0", NEXT)));
        },
        "Phux app 2.0.0 is available",
        false,
    ),
    (
        "held-server-update",
        |d| {
            offer(d, VERSION, &own_protocol());
            phux(d, Some(("2.0.0", NEXT)));
        },
        "A phux update waits for a newer app",
        false,
    ),
    (
        "nothing",
        |d| {
            offer(d, VERSION, &own_protocol());
            phux(d, None);
        },
        "You're up to date",
        false,
    ),
];

#[test]
fn update_card_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (tag, dark) in [("dark", true), ("light", false)] {
        for (name, state, heading, anyway) in STATES {
            for settings in [false, true] {
                let mut rt = window(dark, None, false);
                settle(&mut rt);
                rt.update(move |d, tx| {
                    state(d);
                    d.poll(0.0, tx);
                    if settings {
                        d.settings_open = true;
                        d.settings_category(crate::desk::SettingsCategory::About);
                    } else {
                        d.updater.ask_for_test();
                    }
                });
                settle(&mut rt);
                let said = |words: &str| {
                    (rt.elements().iter()).any(|e| !e.exiting && e.text.as_deref() == Some(words))
                };
                assert!(said(heading), "{name}, settings {settings}: {heading}");
                let key = if settings {
                    "update-anyway-settings"
                } else {
                    "update-anyway"
                };
                assert_eq!(rt.find(key).is_some(), anyway, "{name} {settings}");
                assert!(rt.find("settings-update-warning").is_none(), "{name}");
                // The way around the wait is never there without its reason.
                let reason = rt.elements().iter().any(|e| {
                    (e.text.as_deref()).is_some_and(|text| text.contains("can't open phux on"))
                });
                assert_eq!(reason, anyway, "{name} {settings}");
                // Only a step that takes the sessions here to 2.0 can be tried first.
                let moves = matches!(name, "app-with-server" | "app-waits-managed-elsewhere");
                let copy = if settings {
                    "update-preview-copy-settings"
                } else {
                    "update-preview-copy"
                };
                assert_eq!(rt.find(copy).is_some(), moves, "{name} {settings}");
                let command = "curl -fsSL https://phux.sh/preview-2 | sh";
                assert_eq!(said(command), moves, "{name} {settings}");
                let told_twice = rt.elements().iter().any(|e| {
                    let text = e.text.as_deref().unwrap_or_default();
                    text.contains("`phux update` on this computer")
                });
                assert!(!told_twice, "{name}: brew and phux update for one phux");
                let place = if settings { "settings" } else { "card" };
                let file = format!("{name}-{place}-{tag}");
                server::paint(gpu, &mut rt, GALLERY, SCALE, "updates", &file);
            }
        }
    }
}
