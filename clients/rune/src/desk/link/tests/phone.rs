//! The phone app's connection: its own words, the way back to pairing, and
//! where its banner and buttons land.

use std::time::{Duration, Instant};

use phux_client_runtime::control::Status;
use phux_protocol::ids::ResourceId;
use rune::a11y::Action;

use super::super::standing::{UNPAIRED, plainly_on_phone, quiet_title, reach_hint};
use super::{Banner, Desk, QUIC_REFUSED, Standing, embedded, stale};
use crate::desk::{Pending, Shown};

/// A QUIC dial whose host refused the TCP probe: up, with phux stopped.
const STOPPED: &str = "mini is up, but phux isn't listening there (mini did not answer within 15s)";
const UNANSWERED: &str = "100.79.155.27:8788 did not answer within 15s; check that it is up and its network is connected";

/// The phone app, paired with a computer called `mini`.
fn phone() -> Desk {
    let configuration = serde_json::json!({"endpoint": "quic://localhost:8788", "name": "mini"});
    crate::mobile::state(serde_json::from_value(configuration).expect("a configuration"))
        .expect("a loopback host needs no pairing")
}

/// The phone app with a terminal on screen whose connection ended in `error`.
fn failed(error: &str) -> Desk {
    let mut desk = phone();
    desk.connection.shown = Some(Shown {
        resource: ResourceId::local(1),
        view: phux_client_runtime::ViewId::from_raw(1),
    });
    desk.connection.client = Some(embedded());
    desk.connection.status = Status::Failed;
    desk.connection.error = Some(error.to_owned());
    desk.link.down_since = Some(Instant::now().checked_sub(Duration::from_secs(5)).unwrap());
    desk
}

fn drawn(desk: Desk, size: (f32, f32)) -> rune::Runtime<Desk> {
    let mut rt = crate::test_support::app(desk, size, 2.0);
    rt.frame(0.0);
    rt
}

use crate::test_support::PHONE;

#[test]
fn the_phone_reads_failures_without_transport_text_or_commands() {
    let hint = "Check that Tailscale is on and mini is awake.";
    assert_eq!(reach_hint("mini"), hint);
    for unreachable in [
        UNANSWERED,
        "mini did not answer (timed out); check that it is up",
        "connect: no answer within the initial budget",
        "liveness probe timed out",
    ] {
        assert_eq!(plainly_on_phone(unreachable, "mini"), hint, "{unreachable}");
    }
    // Once connected, a silence is most likely phux restarting there.
    assert_eq!(
        plainly_on_phone("mini: the connection was lost: closed", "mini"),
        "mini stopped answering. phux may be restarting there; retrying."
    );
    for unresolved in [
        "mini: could not resolve mini.tail.ts.net: failed to lookup address information; is its \
         network connected?",
        "failed to lookup address information: nodename nor servname provided",
        "mini: mini.tail.ts.net resolved to no addresses",
    ] {
        assert_eq!(
            plainly_on_phone(unresolved, "mini"),
            "Can't find mini. Check that Tailscale is on.",
            "{unresolved}"
        );
    }
    for refusal in [
        QUIC_REFUSED,
        "mini: WebSocket handshake: HTTP error: 401 Unauthorized",
        "pairing token refused",
    ] {
        assert_eq!(plainly_on_phone(refusal, "mini"), UNPAIRED, "{refusal}");
    }
    // A pin's digits can spell a refusal; it is still the pin that changed.
    for changed in [
        "mini: server certificate fingerprint mismatch (pinned ab401c, got cd403e)",
        "mini: certificate authority changed. Refusing to connect: re-pair: `phux host add mini`",
    ] {
        let words = plainly_on_phone(changed, "mini");
        assert!(words.starts_with("mini isn't the computer"), "{words}");
    }
    assert!(plainly_on_phone("connect: Connection refused (os error 61)", "mini").contains("phux"));
    assert_eq!(
        plainly_on_phone("quic: frame 7 was odd", "mini"),
        "Check that mini is awake and phux is running there."
    );
    assert_eq!(plainly_on_phone("", "mini"), "");
    let version = "server error VersionIncompatible: server speaks 12";
    assert_eq!(plainly_on_phone(version, "mini"), "server speaks 12");
    for said in [
        QUIC_REFUSED,
        UNANSWERED,
        "mini: re-pair it with `phux host add mini`",
    ] {
        let words = plainly_on_phone(said, "mini");
        assert!(!words.contains('`') && !words.contains("8788"), "{words}");
    }
}

#[test]
fn the_phone_says_what_to_check_once_a_dial_runs_long() {
    crate::test_support::isolated_preferences(
        "desk::link::tests::phone::the_phone_says_what_to_check_once_a_dial_runs_long",
        || {
            let mut desk = phone();
            let hint = reach_hint("mini");
            // No client at all is already a failure: say so from the start.
            assert_eq!(desk.standing(), Standing::Unreachable(hint.clone()));
            desk.connection.client = Some(embedded());
            desk.connection.status = Status::Connecting;
            assert_eq!(desk.standing(), Standing::Connecting(String::new()));
            desk.link.down_since =
                Some(Instant::now().checked_sub(Duration::from_secs(2)).unwrap());
            assert_eq!(desk.standing(), Standing::Connecting(hint.clone()));
            desk.connection.status = Status::Failed;
            desk.connection.error = Some(UNANSWERED.to_owned());
            assert_eq!(desk.standing(), Standing::Unreachable(hint));
            // A desktop says it in words too; the transport's wait behind Details.
            let mut desktop = stale(embedded());
            assert_eq!(desktop.standing(), Standing::Connecting(String::new()));
            desktop.connection.status = Status::Failed;
            desktop.connection.error = Some(UNANSWERED.to_owned());
            let here = super::super::here();
            let silent = format!("phux on {here} isn't answering.");
            assert_eq!(desktop.standing(), Standing::Unreachable(silent));
        },
    );
}

#[test]
fn the_phones_banner_names_its_computer_and_keeps_the_servers_words() {
    crate::test_support::isolated_preferences(
        "desk::link::tests::phone::the_phones_banner_names_its_computer_and_keeps_the_servers_words",
        || {
            let mut desk = failed(UNANSWERED);
            desk.connection.status = Status::Connecting;
            desk.connection.error = None;
            let keeps = super::super::standing::KEEPS;
            assert_eq!(desk.banner(), Some(Banner::Reconnecting(keeps.to_owned())));
            desk.link.ended = Some("the server is shutting down".to_owned());
            let said = Banner::Reconnecting("the server is shutting down".to_owned());
            assert_eq!(desk.banner(), Some(said));
            // A desktop's leads with what is kept too.
            let desktop = stale(embedded());
            assert_eq!(
                desktop.banner(),
                Some(Banner::Reconnecting(keeps.to_owned()))
            );
        },
    );
}

#[test]
fn a_refused_phone_is_offered_pairing_from_the_banner() {
    crate::test_support::isolated_preferences(
        "desk::link::tests::phone::a_refused_phone_is_offered_pairing_from_the_banner",
        || {
            let desk = failed(QUIC_REFUSED);
            assert!(desk.stuck() && desk.unpaired());
            let stuck = Banner::Stuck(Standing::Unreachable(UNPAIRED.to_owned()));
            assert_eq!(desk.banner(), Some(stuck));
            let mut rt = drawn(desk, PHONE);
            assert!(rt.find("banner-retry").is_some());
            assert!(rt.find("banner-update").is_none());
            assert!(rt.accessibility_action("banner-pair", Action::Click, None));
            rt.frame(0.0);
            let native = rt.state.native.as_ref().expect("the phone app");
            assert!(native.connection_requested, "pairing is the host's sheet");
            // An unanswered dial keeps retrying on its own: nothing to pair.
            let rt = drawn(failed(UNANSWERED), PHONE);
            assert!(rt.find("banner-pair").is_none());
            assert!(rt.find("banner-retry").is_some());
        },
    );
}

#[test]
fn a_refused_desktop_is_offered_to_add_the_host_again() {
    let mut desk = stale(embedded());
    desk.connection.status = Status::Failed;
    desk.connection.error = Some(QUIC_REFUSED.to_owned());
    let rt = drawn(desk, (1100.0, 720.0));
    assert!(rt.find("banner-pair").is_some(), "a way back to Hosts");
    assert!(rt.accessibility_json().to_string().contains("Add it again"));
}

#[test]
fn the_phones_banner_clears_its_top_bar_and_takes_a_thumb() {
    crate::test_support::isolated_preferences(
        "desk::link::tests::phone::the_phones_banner_clears_its_top_bar_and_takes_a_thumb",
        || {
            let mut rt = drawn(failed(QUIC_REFUSED), PHONE);
            let (bar, _) = rt.presented("phone-top").expect("the top bar");
            let (banner, _) = rt.presented("reconnect-banner").expect("the banner");
            assert!(banner[1] >= bar[1] + bar[3], "{banner:?} under {bar:?}");
            for key in ["banner-pair", "banner-retry"] {
                let (button, _) = rt.presented(key).expect(key);
                assert!(button[3] >= 44.0, "{key}: {button:?}");
            }
            // A held confirmation keeps the top of the stage; the banner goes under.
            rt.update(|desk, _| desk.pending = Some(Pending::Close(ResourceId::local(1))));
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            let (confirm, _) = rt.presented("confirm-bar").expect("the confirmation");
            let (banner, _) = rt.presented("reconnect-banner").expect("the banner");
            assert!(
                banner[1] >= confirm[1] + confirm[3],
                "{banner:?} under {confirm:?}"
            );
            for key in ["confirm-cancel", "confirm-ok"] {
                let (button, _) = rt.presented(key).expect(key);
                assert!(button[3] >= 44.0, "{key}: {button:?}");
            }
        },
    );
}

#[test]
fn the_phones_placeholder_offers_what_can_help() {
    crate::test_support::isolated_preferences(
        "desk::link::tests::phone::the_phones_placeholder_offers_what_can_help",
        || {
            let keys = |desk: Desk| {
                let rt = drawn(desk, PHONE);
                [
                    "placeholder-pair",
                    "placeholder-retry",
                    "placeholder-machines",
                ]
                .map(|key| rt.presented(key).map(|(rect, _)| rect[3]))
            };
            let unshown = |error: &str| {
                let mut desk = failed(error);
                desk.connection.shown = None;
                desk
            };
            // Refused: pair again, which is also where its other computers are.
            let [pair, retry, machines] = keys(unshown(QUIC_REFUSED));
            assert!(pair.is_some_and(|h| h >= 44.0) && retry.is_some_and(|h| h >= 44.0));
            assert_eq!(machines, None);
            // Unanswered: try again, or go elsewhere.
            let [pair, retry, machines] = keys(unshown(UNANSWERED));
            assert!(pair.is_none() && retry.is_some() && machines.is_some_and(|h| h >= 44.0));
            // While opening the workspace, Connections is already in the
            // top bar. Recovery actions only enter the stage if dialing drags.
            let mut dialing = unshown(UNANSWERED);
            dialing.connection.status = Status::Connecting;
            dialing.connection.error = None;
            dialing.link.down_since = None;
            let mut rt = drawn(dialing, PHONE);
            for key in [
                "placeholder-pair",
                "placeholder-retry",
                "placeholder-machines",
            ] {
                assert!(rt.find(key).is_none());
            }
            assert!(rt.accessibility_action("phone-place", Action::Click, None));
            rt.frame(0.0);
            assert!(rt.state.native.as_ref().unwrap().connection_requested);
            // Once it has dragged on, the stage offers them below its words.
            let mut slow = unshown(UNANSWERED);
            slow.connection.status = Status::Connecting;
            slow.connection.error = None;
            let mut tx = rune::Tx::default();
            slow.tend_stage(&mut tx);
            slow.set_clock(9.0);
            slow.tend_stage(&mut tx);
            let [_, retry, machines] = keys(slow);
            assert!(retry.is_some() && machines.is_some_and(|h| h >= 44.0));
        },
    );
}

#[test]
fn a_stopped_server_is_named_apart_from_an_unreachable_computer() {
    let stopped = Some("phux on mini stopped".to_owned());
    let unreachable = Some("Can't reach mini".to_owned());
    assert_eq!(quiet_title(STOPPED, "mini"), stopped);
    assert_eq!(
        quiet_title("connect: Connection refused (os error 61)", "mini"),
        stopped
    );
    assert_eq!(quiet_title(UNANSWERED, "mini"), unreachable);
    assert_eq!(quiet_title("liveness probe timed out", "mini"), unreachable);
    assert_eq!(
        quiet_title("mini: mini.ts.net resolved to no addresses", "mini"),
        unreachable
    );
    assert_eq!(
        quiet_title("mini: the connection was lost: closed", "mini"),
        None
    );
    assert_eq!(quiet_title(QUIC_REFUSED, "mini"), None);
    let said = plainly_on_phone(STOPPED, "mini");
    assert!(
        !said.contains("Tailscale") && said.contains("phux"),
        "{said}"
    );
}

#[test]
fn a_stuck_phone_header_says_offline_not_reconnecting() {
    crate::test_support::isolated_preferences(
        "desk::link::tests::phone::a_stuck_phone_header_says_offline_not_reconnecting",
        || {
            let mut incompatible = failed("");
            incompatible.connection.status = Status::Failed;
            incompatible.failed_with("server error VersionIncompatible: server speaks 12");
            let mut closed = failed("");
            closed.connection.status = Status::Closed;
            closed.link.ended = Some("replaced".to_owned());
            let check = |desk: Desk, banner: &str| {
                assert!(desk.offline() && !desk.reconnecting());
                assert_eq!(desk.link_word(), "not connected");
                let rt = drawn(desk, PHONE);
                let tree = rt.accessibility_json().to_string();
                assert!(tree.contains(banner), "{banner}: {tree}");
                let header: Vec<_> = rt
                    .elements()
                    .into_iter()
                    .filter(|e| {
                        e.key
                            .as_deref()
                            .is_some_and(|key| key.starts_with("phone-place-"))
                    })
                    .filter_map(|e| e.text)
                    .collect();
                assert!(
                    header.iter().any(|t| t.to_lowercase().contains("offline")),
                    "{header:?}"
                );
                assert!(
                    !header
                        .iter()
                        .any(|t| t.to_lowercase().contains("reconnecting")),
                    "{header:?}"
                );
            };
            check(failed(QUIC_REFUSED), "No longer paired");
            check(incompatible, "Update this app");
            check(closed, "Disconnected");
        },
    );
}

#[test]
fn a_stopped_server_dims_the_terminal_and_says_so_over_it() {
    crate::test_support::isolated_preferences(
        "desk::link::tests::phone::a_stopped_server_dims_the_terminal_and_says_so_over_it",
        || {
            let desk = failed(STOPPED);
            assert!(desk.offline() && !desk.stuck());
            let rt = drawn(desk, PHONE);
            let tree = rt.accessibility_json().to_string();
            assert!(tree.contains("phux on mini stopped"), "{tree}");
            assert!(tree.contains("Reconnecting…"), "{tree}");
            let header = rt.elements().into_iter().any(|e| {
                (e.key.as_deref()).is_some_and(|key| key.starts_with("phone-place-"))
                    && e.text
                        .is_some_and(|t| t.to_lowercase().contains("reconnecting"))
            });
            assert!(header, "the header says it too: {tree}");
            assert!(!tree.contains("Tailscale"), "{tree}");
            // With nothing on screen the stage names the same cause.
            let mut unshown = failed(STOPPED);
            unshown.connection.shown = None;
            let tree = drawn(unshown, PHONE).accessibility_json().to_string();
            assert!(tree.contains("phux on mini stopped"), "{tree}");
        },
    );
}

/// A phone that is behind its computer says to update itself, in the words a
/// 2.0 server's refusal leads to.
#[test]
fn a_newer_server_tells_the_phone_which_side_to_update() {
    crate::test_support::isolated_preferences(
        "desk::link::tests::phone::a_newer_server_tells_the_phone_which_side_to_update",
        || {
            for (requires, title) in [
                ("2.x; update phux there", "Everything on mini keeps running"),
                ("0.9.x; update the phux server", "Update phux on"),
            ] {
                let mut desk = failed("");
                desk.connection.status = Status::Failed;
                desk.failed_with(&format!(
                    "server error VersionIncompatible: incompatible protocol: client offered \
                     1.4.0, server requires {requires}"
                ));
                let tree = drawn(desk, PHONE).accessibility_json().to_string();
                assert!(tree.contains(title), "{title}: {tree}");
                // The server's own sentence is for the server's side.
                for word in ["kill", "stop the server", "update phux there", "`"] {
                    assert!(!tree.contains(word), "{word}: {tree}");
                }
            }
        },
    );
}
