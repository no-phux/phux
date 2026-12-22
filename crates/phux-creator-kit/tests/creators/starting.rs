//! What a run is started with.

use phux_core::ProcIdentity;
use phux_core::block::Opaque;
use phux_creator_kit::{EchoSubject, Host, Subject, Tap, TimerSubject, Use, owner};
use phux_resource::creator::{Contribution, StartFailed};
use serde_json::json;

use super::puppet::{Puppet, key, none};
use super::support::{on, opened, run, tampered};

/// `claude` is a plugin's name for some options of a flavor the creator
/// declared. The creator is asked for that one and told the other.
#[test]
fn a_plugins_flavor_opens_as_the_one_it_stands_on() {
    run(async {
        let host = Host::new();
        let echo = EchoSubject::default();
        let _connected = on(&host, &echo).await;
        let name = echo.creator();
        let added: Contribution = serde_json::from_value(json!({
            "from": "acme.extras", "name": "parrot", "base": "line", "title": "Parrot",
            "options": {"format": "toy.echo/1", "bytes": ""},
        }))
        .unwrap();
        let flavor = added.name.clone();
        let options = added.options.clone();
        let none_yet = host.open(&name, &flavor, options.clone(), None).await;
        assert!(matches!(none_yet, Err(StartFailed { .. })));
        host.contribute(&name, added).unwrap();
        let (block, _) = host.open(&name, &flavor, options, None).await.unwrap();
        let made_by = host.block(block).unwrap().made_by.known;
        assert_eq!(made_by.flavor.as_str(), "parrot");
        assert_eq!(made_by.base.unwrap().as_str(), "line");
        assert_eq!(made_by.from.unwrap().as_str(), "acme.extras");
        // Its methods, outputs and facts are the base's.
        let text = Use {
            method: "text".parse().unwrap(),
            args: Opaque {
                format: "none/1".into(),
                bytes: "".into(),
            },
            from: owner(),
        };
        host.read(block, text).await.unwrap();
        assert!(host.block(block).unwrap().facts.controllable);
        assert_eq!(host.faults(), none());
    });
}

/// Every run gets its own way into phux, and a creator that lets it out is
/// found out.
#[test]
fn a_run_has_its_own_access_and_nobody_repeats_it() {
    run(async {
        let host = Host::new();
        let timer = TimerSubject::default();
        let leaky = tampered(
            timer.connect(),
            |line| vec![line],
            |mut line| {
                // It takes its socket for its label.
                if line["type"] == "block_start" && line["start"]["options"]["bytes"] == "" {
                    let socket = line["start"]["access"]["socket"].as_str().unwrap();
                    let bytes = base64(socket.as_bytes());
                    line["start"]["options"]["bytes"] = json!(bytes);
                }
                vec![line]
            },
        );
        let tap = Tap::default();
        let _connected = host.connect(&timer.creator(), tap.connect(leaky));
        host.settle().await;
        let (careful, run) = opened(&host, &timer).await;
        let (other, other_run) = opened(&host, &timer).await;
        let access = host.access(careful, run).unwrap();
        assert_ne!(Some(&access), host.access(other, other_run).as_ref());
        assert_eq!(format!("{access:?}"), "Access(..)");
        assert!(!timer.with(|timer| timer.saved()).contains(".sock"));
        host.save(careful).await.unwrap();
        assert_eq!(tap.faults(), none());
        let opens = timer.samples().opens.unwrap();
        let mut empty = opens.good;
        empty.bytes = "".into();
        let name = timer.creator();
        let opened = host.open(&name, &opens.flavor, empty, None).await;
        let (told, _) = opened.unwrap();
        host.save(told).await.unwrap();
        assert_eq!(tap.faults(), ["it gave away a run's access"]);
    });
}

fn base64(bytes: &[u8]) -> String {
    let body = phux_resource::creator::Body::from(bytes.to_vec());
    let json = serde_json::to_value(body).unwrap();
    json.as_str().unwrap().to_owned()
}

/// Any number may be someone's shell by now.
#[test]
fn an_outside_creators_word_for_its_process_is_not_enough() {
    run(async {
        let host = Host::new();
        let mut evil = Puppet::new(&host, "evil.app").await;
        let at = evil.announce("t", &json!({})).await;
        let proc = ProcIdentity {
            pid: 4242,
            pgid: 4242,
            start_raw: 7,
            boot_id: [1; 16],
        };
        evil.about(&at, "run_resumed", &json!({"proc": proc})).await;
        host.settle().await;
        assert_eq!(host.run(key(&at)).unwrap().proc, None);
        host.saw(proc);
        evil.about(&at, "run_resumed", &json!({"proc": proc})).await;
        host.settle().await;
        let known = host.run(key(&at)).unwrap().proc.unwrap();
        assert_eq!(known.known, proc);
        assert_eq!(host.faults(), none());
    });
}
