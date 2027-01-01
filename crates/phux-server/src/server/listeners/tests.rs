//! Who comes in from elsewhere, and how they go.

use std::time::Duration;

use bytes::BytesMut;
use futures_util::{SinkExt as _, StreamExt as _};
use phux_client_core::blocks::Request;
use phux_config::PolicyMode;
use phux_core::block::{CloseTarget, PlaceAt, Why};
use phux_dial::ws::{self, WsDial};
use phux_dial::{CertTrust, TlsClientIdentity};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{self as ask, FromClient, Hello};
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::{DetachReason, ErrorCode, FrameKind};
use phux_protocol::wire::framing::split_frame;
use tokio::io::AsyncReadExt as _;
use tokio_tungstenite::tungstenite::Message;

use site::{Far, SOON, Site, TOKEN, enroll, local};

use super::{Listen, SEATS, asked};
use crate::audit::{
    AuditRecord, Kind, LOG_FILE, Transport, capture_for_test, release_test_capture,
};
use crate::auth::TOKEN_LEN;
use crate::policy::Revocation;
use crate::runtime::Watcher;
use crate::server::client::Out;
use crate::server::host::Server;
use crate::server::rights::tests::guest::{NAMES_A_BLOCK, Tested, lease, lease_an_hour, view};
use crate::server::socket::serve;
use crate::server::watch::judge;
use crate::transport::peer_identity_from_uds;
use crate::workload::{WorkloadPaths, WorkloadRegistry, init_authority};

mod absent;
mod asks;
mod beside;
mod linked;
mod no_address;
mod one_attach;
mod runs_out;
mod site;
mod starters;

fn leave_all(request_id: u32) -> FromClient {
    ask::DetachClients {
        request_id,
        caller: None,
        session: None,
        asked_by: None,
    }
    .into()
}

/// No certificate, that of another authority, a wrong token, or a record that
/// was taken back: not a byte.
#[tokio::test(start_paused = true)]
async fn a_stranger_hears_nothing() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (known, _) = site.pair("known", &["*@global"])?;
        let (removed, id) = site.pair("removed", &["*@global"])?;
        WorkloadRegistry::revoke(&site.paths.registry, &id)?;
        let mut nobody = known.clone();
        nobody.identity = Some(TlsClientIdentity::None);
        let other = tempfile::tempdir()?;
        let theirs = WorkloadPaths::in_dir(other.path());
        init_authority(&theirs.ca_cert, &theirs.ca_key)?;
        let mut wrong = known.clone();
        wrong.identity = Some(enroll(&theirs, other.path(), &["*@global"])?.0);
        let mut guesses = known.clone();
        guesses.token = Some(vec![0x12; TOKEN_LEN]);
        for stranger in [nobody, wrong, guesses, removed] {
            let heard = async {
                let mut far = Far::dial(&stranger).await?;
                far.send(Hello::new("far")).await?;
                far.frame().await?.ok_or_else(|| "nothing".into())
            };
            let heard: Tested<BytesMut> = heard.await;
            assert!(heard.is_err(), "{heard:?}");
        }
        assert_eq!(site.devices(), 0);
        Far::dial(&known).await?.greet().await?;
        Ok(())
    })
    .await
}

/// What the record gives, and what it does not.
#[tokio::test(start_paused = true)]
async fn a_device_does_what_its_record_says() -> Tested {
    local(async {
        let site = Site::new().await?;
        let owner = site.owner();
        let (mut far, _) = site.device("looks", "inventory,observe").await?;
        for message in NAMES_A_BLOCK {
            let at = owner.here(site.hidden);
            assert_eq!(far.says(|n| message(at, n)).await?, "not_found");
        }
        let at = owner.here(site.block);
        assert_eq!(far.says(|n| view(at, n)).await?, "done");
        assert_eq!(far.says(|n| lease(at, n)).await?, "not_allowed");
        let closes = Request::close(CloseTarget::Block(site.block), 0);
        assert_eq!(far.applies(&closes).await?, "not_allowed");
        // A session is not the machine.
        assert_eq!(far.says(leave_all).await?, "not_allowed");
        Ok(())
    })
    .await
}

/// In the middle of typing, with a view open: what the owner typed before is
/// heard, and nothing after.
#[tokio::test(start_paused = true)]
async fn a_record_that_shrinks_ends_the_connection() -> Tested {
    local(async {
        let site = Site::new().await?;
        let registry = &site.paths.registry;
        for (name, is_revoked) in [("shrinks", false), ("goes", true)] {
            let (mut far, id) = site.device(name, "*").await?;
            let mut owner = site.owner();
            let at = owner.here(site.block);
            // It keeps the keyboard for an hour, also when it is gone.
            assert_eq!(far.says(|n| lease_an_hour(at, n)).await?, "done");
            let Ok(ToClient::ViewOpened(opened)) = far.ask(|n| view(at, n)).await? else {
                return Err("no view".into());
            };
            far.types(opened.stream, "before").await?;
            loop {
                if let ToClient::Output(out) = far.hear().await?
                    && *out.bytes.0 == *b"before"
                {
                    break;
                }
            }
            if is_revoked {
                WorkloadRegistry::revoke(registry, &id)?;
            } else {
                let all = format!("*@session:{}", site.place.ours);
                let less = format!("observe@session:{}", site.place.ours);
                WorkloadRegistry::change_scope(registry, &id, &less, true)?;
                WorkloadRegistry::change_scope(registry, &id, &all, false)?;
            }
            let (_, reason) = far.last().await?;
            assert_eq!(reason, Some(DetachReason::AuthorizationRevoked));
            // Too late, and the keyboard is free.
            drop(far.types(opened.stream, "after").await);
            let taken = owner.ask(|n| lease(at, n)).await?;
            assert!(taken.is_ok(), "{taken:?}");
            assert_eq!(site.devices(), 0);
            owner.leave();
        }
        Ok(())
    })
    .await
}

/// A device that left with the keyboard has it no longer than its record.
#[tokio::test(start_paused = true)]
async fn the_keyboard_goes_with_the_record_of_who_left() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (mut far, id) = site.device("left", "*").await?;
        let at = site.owner().here(site.block);
        assert_eq!(far.says(|n| lease_an_hour(at, n)).await?, "done");
        far.send(ask::Detach {}).await?;
        far.last().await?;
        let is_held = || {
            let left = |server: &mut Server| server.leases.of_who_left().count();
            site.place.host.with(|server, _| left(server) == 1)
        };
        assert!(is_held());
        // Less than it takes to type is as good as nothing.
        let less = format!("observe@session:{}", site.place.ours);
        WorkloadRegistry::change_scope(&site.paths.registry, &id, &less, true)?;
        let all = format!("*@session:{}", site.place.ours);
        WorkloadRegistry::change_scope(&site.paths.registry, &id, &all, false)?;
        let given_up = async {
            while is_held() {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(SOON, given_up).await?;
        Ok(())
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn a_device_has_so_many_connections_and_no_more() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (one, _) = site.pair("one", &["*@global"])?;
        let (other, _) = site.pair("other", &["*@global"])?;
        let mut all = Vec::new();
        for _ in 0..SEATS {
            let mut far = Far::dial(&one).await?;
            far.greet().await?;
            all.push(far);
        }
        let mut late = Far::dial(&one).await?;
        assert_eq!(late.last().await?, (Vec::new(), None));
        Far::dial(&other).await?.greet().await?;
        // One that leaves makes room.
        let mut first = all.remove(0);
        first.send(ask::Detach {}).await?;
        first.last().await?;
        drop(first);
        let again = async {
            loop {
                let mut far = Far::dial(&one).await?;
                if far.greet().await.is_ok() {
                    return Tested::Ok(());
                }
            }
        };
        tokio::time::timeout(SOON, again).await?
    })
    .await
}

/// A phone or a laptop with a 1.x app that was paired, in its own words.
#[tokio::test(start_paused = true)]
async fn an_app_of_1x_is_told_to_update() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (way, _) = site.pair("old", &["*@global"])?;
        let mut far = Far::dial(&way).await?;
        let hello = Hello {
            major: 1,
            ..Hello::new("old")
        };
        far.send(hello).await?;
        let frame = far.frame().await?.ok_or("nothing")?;
        let FrameKind::Error { code, message, .. } = FrameKind::decode(&frame)?.0 else {
            return Err("not an error".into());
        };
        assert_eq!(code, ErrorCode::VersionIncompatible);
        assert!(message.contains("update phux"), "{message}");
        // A long first message is not read at all.
        let mut far = Far::dial(&way).await?;
        far.send(Hello::new("a".repeat(17_000))).await?;
        assert_eq!(far.last().await?, (Vec::new(), None));
        Ok(())
    })
    .await
}

/// Records that stay broken give nothing, also to who left with the keyboard.
#[tokio::test(start_paused = true)]
async fn broken_records_give_the_keyboard_back() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (mut far, _) = site.device("left", "*").await?;
        let at = site.owner().here(site.block);
        assert_eq!(far.says(|n| lease_an_hour(at, n)).await?, "done");
        far.send(ask::Detach {}).await?;
        far.last().await?;
        let left = |server: &mut Server| server.leases.of_who_left().count();
        let held = || site.place.host.with(|server, _| left(server));
        std::fs::write(&site.paths.registry, "{")?;
        let guests = &site.entry.guests;
        judge(&site.place.host, &mut Watcher::new(), guests);
        assert_eq!(held(), 1, "it may be written just now");
        let mut at_once = Watcher::with_grace(Duration::ZERO);
        judge(&site.place.host, &mut at_once, guests);
        assert_eq!(held(), 0);
        Ok(())
    })
    .await
}

/// Whose record goes hears nothing of what waited for it, a picture or not.
#[test]
fn who_is_cut_off_hears_that_alone() -> Tested {
    let (out, mut written) = Out::new();
    let done = wire::server::Done {
        request_id: 1,
        operation: None,
    };
    out.say(done.clone());
    out.say_picture(done.clone());
    out.cut(Revocation::Revoked);
    out.say(done);
    let mut bytes = BytesMut::new();
    assert!(written.pull(&mut bytes));
    let last = split_frame(&mut bytes)?.ok_or("nothing")?;
    let last = wire::FromServer::decode(&last.freeze())?;
    assert!(
        matches!(last, wire::FromServer::Client(ToClient::Detached(_))),
        "{last:?}"
    );
    assert!(bytes.is_empty() && !written.pull(&mut bytes), "{bytes:?}");
    Ok(())
}

/// A token that goes while its device is at the door lets nobody in, and one
/// that goes later ends the connection.
#[tokio::test(start_paused = true)]
async fn a_token_that_goes_ends_it_too() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (way, _) = site.pair("late", &["*@global"])?;
        let mut late = Far::dial(&way).await?;
        site.has_let_through().await?;
        let (mut here, _) = site.device("here", "*").await?;
        site.revoke_token()?;
        late.send(Hello::new("far")).await?;
        let (heard, reason) = late.last().await?;
        assert!(heard.is_empty(), "{heard:?}");
        assert_eq!(reason, Some(DetachReason::AuthenticationFailed));
        let (_, reason) = here.last().await?;
        assert_eq!(reason, Some(DetachReason::AuthorizationRevoked));
        assert_eq!(site.devices(), 0);
        Ok(())
    })
    .await
}

/// One whose record goes while it is at the door is told so.
#[tokio::test(start_paused = true)]
async fn who_is_not_let_in_hears_why() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (way, id) = site.pair("late", &["*@global"])?;
        let mut far = Far::dial(&way).await?;
        site.has_let_through().await?;
        WorkloadRegistry::revoke(&site.paths.registry, &id)?;
        far.send(Hello::new("far")).await?;
        let (heard, reason) = far.last().await?;
        assert!(heard.is_empty(), "{heard:?}");
        assert_eq!(reason, Some(DetachReason::AuthenticationFailed));
        assert_eq!(site.devices(), 0);
        Ok(())
    })
    .await
}

/// A WebSocket leads to the same place, with the same record.
#[tokio::test(start_paused = true)]
async fn a_web_socket_is_let_in_like_quic() -> Tested {
    local(async {
        let site = Site::new().await?;
        let looks = format!("inventory,observe@session:{}", site.place.ours);
        let (way, _) = site.pair("browser", &[&looks])?;
        let way = WsDial {
            url: format!("wss://{}", site.web),
            token: Some(hex::encode(TOKEN)),
            trust: CertTrust::SkipVerify,
            tls_server_name: None,
            identity: way.identity,
        };
        // Without its certificate it is nobody.
        let stranger = WsDial {
            identity: None,
            ..way.clone()
        };
        assert!(ws::dial(&stranger).await.is_err());
        let mut far = ws::dial(&way).await?;
        let mut hello = BytesMut::new();
        FromClient::from(Hello::new("far")).encode(&mut hello)?;
        far.send(Message::Binary(hello.freeze())).await?;
        let heard = tokio::time::timeout(SOON, far.next()).await?;
        let heard = heard.ok_or("it hung up")??.into_data();
        let heard = wire::FromServer::decode(&heard)?;
        let wire::FromServer::Client(ToClient::HelloOk(_)) = heard else {
            return Err(format!("not let in: {heard:?}").into());
        };
        assert_eq!(site.devices(), 1);
        Ok(())
    })
    .await
}

/// It reads one frame in each message, and no more.
#[tokio::test(start_paused = true)]
async fn an_app_of_1x_on_a_web_socket_is_told_to_update() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (way, _) = site.pair("old", &["*@global"])?;
        let way = WsDial {
            url: format!("wss://{}", site.web),
            token: Some(hex::encode(TOKEN)),
            trust: CertTrust::SkipVerify,
            tls_server_name: None,
            identity: way.identity,
        };
        let mut far = ws::dial(&way).await?;
        let mut hello = BytesMut::new();
        let old = Hello {
            major: 1,
            ..Hello::new("old")
        };
        FromClient::from(old).encode(&mut hello)?;
        far.send(Message::Binary(hello.freeze())).await?;
        let heard = tokio::time::timeout(SOON, far.next()).await?;
        let heard = heard.ok_or("it hung up")??.into_data();
        let (FrameKind::Error { message, .. }, rest) = FrameKind::decode(&heard)? else {
            return Err("not an error".into());
        };
        assert!(message.contains("update phux"), "{message}");
        assert!(rest.is_empty(), "{rest:?}");
        Ok(())
    })
    .await
}

/// As after a restart, before the network of the computer is there.
#[tokio::test(start_paused = true)]
async fn an_address_that_comes_late_is_listened_at() -> Tested {
    local(async {
        let mut site = Site::new().await?;
        let taken = std::net::UdpSocket::bind("127.0.0.1:0")?;
        let addr = taken.local_addr()?;
        site.waits_for(addr).await?;
        drop(taken);
        assert_eq!(site.has_bound().await?, addr);
        site.addr = addr;
        let (way, _) = site.pair("late", &["*@global"])?;
        Far::dial(&way).await?.greet().await?;
        Ok(())
    })
    .await
}

/// Who comes while the next server process takes over waits for whoever goes
/// on, and loses nothing.
#[tokio::test(start_paused = true)]
async fn nobody_is_let_in_while_another_takes_over() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (way, _) = site.pair("early", &["*@global"])?;
        site.open.send_replace(false);
        let mut far = std::pin::pin!(Far::dial(&way));
        let early = tokio::time::timeout(Duration::from_millis(100), &mut far);
        assert!(early.await.is_err());
        site.open.send_replace(true);
        let mut far = far.await?;
        far.send(Hello::new("far")).await?;
        assert!(matches!(far.hear().await?, ToClient::HelloOk(_)));
        Ok(())
    })
    .await
}

/// It gives its place back after ten seconds.
#[tokio::test(start_paused = true)]
async fn one_that_says_nothing_is_let_go() -> Tested {
    local(async {
        let site = Site::new().await?;
        tokio::time::pause();
        let (mut silent, here) = tokio::net::UnixStream::pair()?;
        let identity = peer_identity_from_uds(&here)?.into();
        let began = tokio::time::Instant::now();
        Box::pin(serve(site.entry.clone(), identity, here)).await;
        assert!(began.elapsed() >= Duration::from_secs(10));
        let mut heard = Vec::new();
        silent.read_to_end(&mut heard).await?;
        assert!(heard.is_empty(), "{heard:?}");
        Ok(())
    })
    .await
}

/// Who is paired gains by a move too, though they are not here to see it.
#[tokio::test(start_paused = true)]
async fn nobody_gains_by_a_move_while_away() -> Tested {
    local(async {
        let site = Site::new().await?;
        let (ours, theirs) = (site.place.ours, site.place.theirs);
        let both = [format!("*@session:{ours}"), format!("*@session:{theirs}")];
        let (mover, _) = site.pair("mover", &[&both[0], &both[1]])?;
        let (_, away) = site.pair("away", &[&format!("observe@session:{theirs}")])?;
        let mut mover = Far::dial(&mover).await?;
        mover.greet().await?;
        let to = PlaceAt::Detached {
            session: theirs,
            why: Why::Hidden,
        };
        let goes = Request::place(site.block, to);
        assert_eq!(mover.applies(&goes).await?, "gives_rights");
        // Nor when nobody can say who is paired.
        let registry = &site.paths.registry;
        let kept = std::fs::read(registry)?;
        std::fs::write(registry, "{")?;
        assert_eq!(mover.applies(&goes).await?, "gives_rights");
        std::fs::write(registry, kept)?;
        WorkloadRegistry::revoke(registry, &away)?;
        assert_eq!(mover.applies(&goes).await?, "done");
        Ok(())
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn who_comes_from_outside_is_written_down() -> Tested {
    local(async {
        let site = Site::new().await?;
        let log = tempfile::tempdir()?;
        capture_for_test(log.path(), u64::MAX);
        let (way, id) = site.pair("seen", &["*@global"])?;
        let mut far = Far::dial(&way).await?;
        far.greet().await?;
        far.send(ask::Detach {}).await?;
        far.last().await?;
        let mut far = Far::dial(&way).await?;
        site.has_let_through().await?;
        WorkloadRegistry::revoke(&site.paths.registry, &id)?;
        far.send(Hello::new("far")).await?;
        far.last().await?;
        release_test_capture();
        let text = std::fs::read_to_string(log.path().join(LOG_FILE))?;
        let lines: Result<Vec<AuditRecord>, _> = text.lines().map(serde_json::from_str).collect();
        let lines = lines?;
        let ours = lines
            .iter()
            .filter(|one| one.actor.transport == Transport::Quic);
        let ours: Vec<_> = ours
            .map(|one| (one.kind, one.actor.credential.clone()))
            .collect();
        let expected = [
            (Kind::ConnectionOpen, Some(id.clone())),
            (Kind::ConnectionClose, Some(id)),
            (Kind::ConnectionRefused, None),
        ];
        assert_eq!(ours, expected);
        Ok(())
    })
    .await
}

/// Whoever says nothing of the people who come has not let anyone in.
#[test]
fn it_does_not_listen_without_a_word_on_who_may() {
    for mode in [None, Some(PolicyMode::Local)] {
        let mut listen = Listen::default();
        listen.policy.mode = mode;
        assert!(asked(listen.clone(), false).is_ok(), "nowhere is no matter");
        listen.env.quic_addr = Some(([127, 0, 0, 1], 0).into());
        assert!(asked(listen, false).is_err(), "{mode:?}");
    }
}
