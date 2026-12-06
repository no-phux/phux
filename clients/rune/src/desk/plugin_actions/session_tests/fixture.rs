use crate::desk::Desk;
use crate::wire_fixture as wire;
use phux_client_core::layout::wire::{EntryBinding, HandleMap, to_protocol};
use phux_client_core::layout::{ArrangementDoc, Group, LayoutNode, LayoutState, SplitDir};
use phux_client_runtime::control::{ControlOptions, ControlPlane};
use phux_client_runtime::{Client, Runtime as ClientRuntime};
use phux_protocol::ids::*;
use phux_protocol::wire::frame::*;
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};
use rune::Runtime;
use std::sync::Arc;

pub(super) fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

pub(super) fn records(session: SessionKey) -> Vec<ResourceRecord> {
    (1u8..=2)
        .map(|n| {
            ResourceRecord::new(
                ResourceKey::new([n; 16]).unwrap(),
                session,
                Revision::new(1),
            )
            .with_live(Some(id(u32::from(n))))
            .with_kind(ResourceKind::Terminal)
            .with_activation(Some(ActivationInfo::new(
                ActivationId::new(u64::from(n)),
                ServerInstance::new([n; 16]),
                ExecState::Running,
            )))
        })
        .collect()
}

pub(super) fn seed(client: Arc<Client>) -> Arc<Client> {
    seed_mode(client, true)
}

fn seed_mode(client: Arc<Client>, attached: bool) -> Arc<Client> {
    let session = SessionKey::new([1; 16]).unwrap();
    let key = ArrangementKey::new([3; 16]).unwrap();
    let records = records(session);
    client.with_control(ControlPlane::connection_opened);
    wire::outbound(&client);
    client
        .feed(
            phux_wire_fixtures::HelloOk::new(
                vec![1; 16],
                wire::caps(&[
                    phux_protocol::caps::ServerFeatureExt::Organization,
                    phux_protocol::caps::ServerFeatureExt::PathQuery,
                ])
                .with_features(phux_protocol::caps::ServerFeatureSet::with(&[
                    phux_protocol::caps::ServerFeature::AcknowledgedInput,
                ])),
            )
            .build(),
        )
        .unwrap();
    let sent = wire::outbound(&client);
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(1), 0)
        .with_sessions(vec![
            SessionRecord::new(session, "work", Revision::new(1))
                .with_arrangement(Some(key))
                .with_live(Some(SessionId::new(1))),
        ])
        .with_resources(records.clone());
    wire::organization(&client, &sent, page);
    let attach = if attached {
        wire::attach_id(&sent)
            .or_else(|| wire::attach_id(&wire::outbound(&client)))
            .unwrap()
    } else {
        wire::request(&sent, |command| {
            matches!(
                command,
                phux_protocol::wire::frame::Command::GetState { .. }
            )
        })
        .unwrap()
    };
    let doc = ArrangementDoc::from_groups(vec![Group::new(
        "work".into(),
        LayoutState {
            tree: Some(LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                left: Box::new(LayoutNode::Leaf(id(1))),
                right: Box::new(LayoutNode::Leaf(id(2))),
            }),
            focus: Some(id(1)),
        },
    )]);
    let request = client.with_control(|c| c.fetch_arrangement(key)).unwrap();
    let map = HandleMap::from_pairs(records.iter().map(|r| (r.key, r.live.clone())));
    let document = to_protocol(&doc, &map, &EntryBinding::default()).unwrap();
    wire::answer(
        &client,
        request,
        CommandValue::Arrangement(Box::new(ArrangementValue::new(
            key,
            ArrangementOwner::Session(session),
            Revision::new(1),
            document,
        ))),
    );
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), id(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work").with_key(Some(session)),
        ])
        .with_resources(
            (1..=2)
                .map(|n| {
                    let mut info = ResourceInfo::new(id(n), WindowId::new(1), 80, 24)
                        .with_session(Some(SessionId::new(1)));
                    info.cwd = Some(format!("/captured/{n}"));
                    info
                })
                .collect(),
        );
    if attached {
        wire::attached(&client, attach, snapshot);
    } else {
        wire::answer(&client, attach, CommandValue::State(snapshot));
        client.with_control(|control| {
            control.attach_session(AttachTarget::ById(SessionId::new(1)));
        });
    }
    seed_terminals(&client, attached);
    if attached {
        client
            .feed(FrameKind::AttachReady { attach_id: attach })
            .unwrap();
    }
    client
}

fn seed_terminals(client: &Client, attached: bool) {
    for n in 1..=2 {
        if !attached {
            let request = client.with_control(|control| control.attach_terminal(&id(n)));
            if request != 0 {
                client
                    .feed(FrameKind::CommandResult {
                        request_id: request,
                        result: phux_protocol::wire::frame::CommandResult::Ok,
                    })
                    .unwrap();
            }
        }
        wire::bootstrap(
            client,
            &id(n),
            [
                u64::from(n) + client.connection_epoch() * 100,
                client.connection_epoch(),
            ],
            [80, 24],
            if n == 1 {
                b"extension fixture original\r\n"
            } else {
                b"later focus only\r\n"
            },
        );
    }
}

pub(super) fn window() -> (Arc<Client>, Runtime<Desk>) {
    let client = seed(Arc::new(ClientRuntime::embedded(ControlOptions {
        attach: Some(AttachTarget::ByName("work".into())),
        ..Default::default()
    })));
    with_client(client)
}

pub(super) fn browsing_window() -> (Arc<Client>, Runtime<Desk>) {
    let client = seed_mode(
        Arc::new(ClientRuntime::embedded(ControlOptions::default())),
        false,
    );
    assert_eq!(
        client.with_control(|control| control.attached_client_id()),
        None
    );
    with_client(client)
}

fn with_client(client: Arc<Client>) -> (Arc<Client>, Runtime<Desk>) {
    let mut desk = crate::test_support::window();
    desk.link.heard = true;
    desk.connection.client = Some(client.clone());
    desk.connection.action_transport = Some("uds");
    let mut rt = crate::test_support::app(desk, crate::test_support::SIZE, 1.0);
    rt.on_key = Some(Desk::key);
    rt.update(|d, tx| {
        d.poll(0.0, tx);
    });
    rt.frame(0.0);
    assert_eq!(rt.state.shown_resource(), Some(&id(1)));
    assert_eq!(rt.state.connection.tabs.list.len(), 1);
    (client, rt)
}

pub(super) struct Package {
    pub(super) dir: tempfile::TempDir,
}
impl Package {
    pub(super) fn new(effects: Vec<phux_plugin::wire::Effect>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        std::fs::write(
            path.join("config.toml"),
            "[[plugins]]\nmanifest='phux-plugin.toml'\n",
        )
        .unwrap();
        std::fs::write(path.join("phux-plugin.toml"), r"id='proof.rune'
name='Rune proof'
version='1.0.0'
min_phux_version='0.0.2'
[[actions]]
id='dialogue'
title='Portable Rune Dialogue'
command=['/usr/bin/python3','-u','action.py']
protocol='stdio-v1'
capabilities=['client.pick','client.input','panes.read','paths.read','panes.focus','panes.resize','panes.open','panes.close','panes.paste','client.notify']
shortcut='ctrl+alt+f'
[[panes]]
id='sidecar'
title='Context sidecar'
command=['/bin/cat']
placement='overlay'
").unwrap();
        let frames: Vec<_> = effects
            .into_iter()
            .enumerate()
            .map(|(i, effect)| phux_plugin::wire::ChildMessage::Request {
                id: i as u64 + 1,
                effect,
            })
            .collect();
        std::fs::write(
            path.join("requests.json"),
            serde_json::to_vec(&frames).unwrap(),
        )
        .unwrap();
        std::fs::write(
            path.join("action.py"),
            r"import json,sys
hello=json.loads(sys.stdin.readline())
open('hello.json','w').write(json.dumps(hello))
for frame in json.load(open('requests.json')):
 print(json.dumps(frame),flush=True)
 reply=sys.stdin.readline()
 if not reply: sys.exit(2)
 with open('replies.ndjson','a') as log: log.write(reply)
print(json.dumps({'type':'complete','message':'native dialogue completed'}),flush=True)
",
        )
        .unwrap();
        Self { dir }
    }

    pub(super) fn install(&self, rt: &mut Runtime<Desk>) {
        rt.state.plugins.actions.config = self.dir.path().join("config.toml");
        rt.state
            .install_action_catalog(Ok(super::super::contributions::Loaded::read(
                &rt.state.plugins.actions.config,
                1,
            )
            .unwrap()));
    }
    pub(super) fn replies(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(self.dir.path().join("replies.ndjson"))
            .unwrap_or_default()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect()
    }
}

pub(super) fn until(rt: &mut Runtime<Desk>, ready: impl Fn(&Desk) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready(&rt.state) {
        assert!(
            std::time::Instant::now() < deadline,
            "native dialogue stalled: {:?}",
            rt.state.notice
        );
        let now = rt.clock + 0.016;
        rt.update(|d, tx| {
            d.poll(now, tx);
        });
        rt.frame(0.016);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(super) fn invoke(rt: &mut Runtime<Desk>) {
    rt.key(rune::KeyEvent {
        key: rune::Key::Command('f'),
        mods: rune::Mods {
            ctrl: true,
            alt: true,
            ..Default::default()
        },
    });
}
