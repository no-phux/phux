use super::enroll::ensure_private_dir;
use super::*;
use phux_config::UplinkLink;

fn code() -> JoinCode {
    JoinCode {
        hub: "[::1]:8788".to_owned(),
        server_name: Some("hub.example".to_owned()),
        ca: format!("sha256:{}", "ab".repeat(32)),
        name: "sandbox one".to_owned(),
        ticket: "cd".repeat(32),
        link: UplinkLink::Full,
    }
}

#[test]
fn a_join_code_round_trips_and_hides_its_ticket() {
    let code = code();
    let link = code.to_link();
    assert!(link.starts_with(JOIN_PREFIX), "{link}");
    assert!(link.contains("name=sandbox%20one"), "{link}");
    assert_eq!(JoinCode::parse(&format!("'{link}'\n")), Ok(code.clone()));
    assert!(!format!("{code:?}").contains(&code.ticket));
}

#[test]
fn a_join_code_refuses_missing_or_bad_fields() {
    let link = code().to_link();
    for (from, to) in [
        ("hub=", "hob="),
        ("&ca=sha256:", "&ca=md5:"),
        ("enroll=cdcd", "enroll=zzcd"),
        ("name=sandbox%20one", "name=a%2Fb"),
        ("hub=[::1]:8788", "hub=[::1]:0"),
    ] {
        let broken = link.replacen(from, to, 1);
        assert!(JoinCode::parse(&broken).is_err(), "{broken}");
    }
    assert!(JoinCode::parse("https://example/connect?x=1").is_err());
    assert!(JoinCode::parse(&format!("{link}&name=again")).is_err());
}

#[test]
fn host_port_splits_bracketed_and_refuses_junk() {
    assert_eq!(split_host_port("hub:1"), Ok(("hub".to_owned(), 1)));
    assert_eq!(split_host_port("[::1]:9"), Ok(("::1".to_owned(), 9)));
    for bad in ["hub", ":1", "hub:0", "hub:x", "[::1:9", "a/b:1"] {
        assert!(split_host_port(bad).is_err(), "{bad}");
    }
}

#[test]
fn plans_refuse_relative_identities_and_skip_disabled_entries() {
    let entry = |enabled: bool, cert: &str| UplinkConfigEntry {
        name: "sandbox".to_owned(),
        hub: "hub:8788".to_owned(),
        server_name: None,
        ca_fingerprint: format!("sha256:{}", "ab".repeat(32)),
        client_cert: PathBuf::from(cert),
        client_key: PathBuf::from("/s/u.key"),
        enabled,
        link: UplinkLink::Full,
    };
    let plans = plan_uplinks(&[entry(true, "/s/u.pem"), entry(false, "relative")]).unwrap();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].server_name, "hub");
    assert!(plan_uplinks(&[entry(true, "relative.pem")]).is_err());

    let mut mail = entry(true, "relative.pem");
    mail.link = UplinkLink::MailOnly;
    let mut share = entry(true, "relative.pem");
    share.link = UplinkLink::ShareOnly;
    assert!(
        plan_uplinks(&[mail, share]).unwrap().is_empty(),
        "mail-only and share-only entries are not dialed, even with a relative identity"
    );
}

#[test]
fn an_existing_uplinks_directory_is_made_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("uplinks");
    ensure_private_dir(&dir).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    ensure_private_dir(&dir).unwrap();
    assert_eq!(mode(&dir), 0o700, "an existing directory is repaired");
    let file = root.path().join("file");
    std::fs::write(&file, b"").unwrap();
    assert!(ensure_private_dir(&file).is_err(), "a file is refused");
}

fn uplink_entry(name: &str, hub: &str, enabled: bool) -> UplinkConfigEntry {
    UplinkConfigEntry {
        name: name.to_owned(),
        // Nothing listens: each supervisor fails to read its identity
        // and backs off, which is all these tests need.
        hub: hub.to_owned(),
        server_name: None,
        ca_fingerprint: format!("sha256:{}", "ab".repeat(32)),
        client_cert: PathBuf::from("/nonexistent/u.pem"),
        client_key: PathBuf::from("/nonexistent/u.key"),
        enabled,
        link: UplinkLink::Full,
    }
}

fn plans(entries: &[UplinkConfigEntry]) -> Vec<UplinkSpec> {
    plan_uplinks(entries).unwrap()
}

#[tokio::test]
async fn apply_starts_stops_and_restarts_only_what_changed() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut uplinks = Uplinks::default();
            let a = uplink_entry("a", "127.0.0.1:9", true);
            let b = uplink_entry("b", "127.0.0.1:9", true);
            assert_eq!(
                uplinks.apply(plans(std::slice::from_ref(&a))),
                (0, 0),
                "nothing runs before the runtime arms supervision"
            );

            let root = CancellationToken::new();
            uplinks.arm(None, PathBuf::from("/nonexistent.sock"), root.clone());
            assert_eq!(uplinks.apply(plans(&[a.clone(), b.clone()])), (2, 0));
            let a_token = uplinks.running["a@127.0.0.1:9"].1.clone();
            assert_eq!(uplinks.apply(plans(&[a.clone(), b.clone()])), (0, 0));
            assert!(!a_token.is_cancelled(), "an unchanged uplink keeps running");

            // A changed pin restarts `b` alone; a new hub is a new key.
            let mut b2 = b;
            b2.ca_fingerprint = format!("sha256:{}", "cd".repeat(32));
            let b_token = uplinks.running["b@127.0.0.1:9"].1.clone();
            assert_eq!(uplinks.apply(plans(&[a, b2.clone()])), (1, 1));
            assert!(b_token.is_cancelled() && !a_token.is_cancelled());
            let moved = uplink_entry("a", "127.0.0.1:10", true);
            assert_eq!(uplinks.apply(plans(&[moved, b2])), (1, 1));
            assert!(a_token.is_cancelled());

            // Disabled or removed entries stop.
            assert_eq!(
                uplinks.apply(plans(&[uplink_entry("b", "127.0.0.1:9", false)])),
                (0, 2)
            );
            assert!(uplinks.running.is_empty());
            root.cancel();
        })
        .await;
}

type Tested<T> = Result<T, Box<dyn std::error::Error>>;

/// Where a hub listens, for phones and for computers that join it.
fn hub(dir: &Path) -> Tested<quinn::Endpoint> {
    use crate::transport::tls::{ensure_self_signed, quic_server_config_with_client_ca};

    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    ensure_self_signed(&cert, &key)?;
    let tls = quic_server_config_with_client_ca(&cert, &key, None, false)?;
    let tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls)?;
    let config = quinn::ServerConfig::with_crypto(Arc::new(tls));
    Ok(quinn::Endpoint::server(config, "127.0.0.1:0".parse()?)?)
}

/// Somebody who dials `hub`, and the same connection as the hub has it.
async fn joins(
    hub: &quinn::Endpoint,
) -> Tested<(quinn::Endpoint, quinn::Connection, quinn::Connection)> {
    let dial = QuicDial {
        addr: hub.local_addr()?,
        alternates: Vec::new(),
        server_name: "localhost".to_owned(),
        token: None,
        trust: CertTrust::SkipVerify,
        identity: None,
        inner: None,
    };
    let (ours, theirs) = tokio::join!(
        phux_dial::quic::connect_with_alpn(&dial, crate::transport::tls::QUIC_ALPN),
        async {
            Ok::<_, Box<dyn std::error::Error>>(hub.accept().await.ok_or("nobody came")?.await?)
        }
    );
    let ((endpoint, ours), theirs) = (ours?, theirs?);
    Ok((endpoint, ours, theirs))
}

/// A phone at the same address keeps nobody waiting who ends the links.
#[tokio::test]
async fn a_joined_computer_hears_that_its_link_ends_while_a_phone_says_nothing() -> Tested<()> {
    use crate::hub::adopt::{Adopted, SatelliteAdopter};

    let dir = tempfile::tempdir()?;
    let hub = hub(dir.path())?;
    let (_phone, _there, _here) = joins(&hub).await?;
    let (_endpoint, computer, connection) = joins(&hub).await?;
    let host = phux_protocol::ids::SatelliteHost::new("laptop".to_owned());
    let adopter = SatelliteAdopter::default();
    adopter.accept_only(std::slice::from_ref(&host));
    let arrival = Adopted {
        endpoint: hub.clone(),
        connection,
        credential: "its".to_owned(),
    };
    adopter.offer(&host, arrival).map_err(|_| "not accepted")?;

    let links = adopter.connections();
    assert_eq!(links.len(), 1);
    adopter.accept_only(&[]);
    tokio::time::timeout(Duration::from_secs(5), heard(&links[0])).await?;
    assert!(computer.close_reason().is_some());
    Ok(())
}

/// Someone at the hub hears why it ends, also when the link closes right
/// behind that.
#[tokio::test]
async fn the_hub_has_the_last_that_was_said_before_the_link_closes() -> Tested<()> {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    // More than goes out before the hub answers.
    let last = vec![7; 256 * 1024];
    let dir = tempfile::tempdir()?;
    let hub = hub(dir.path())?;
    let (_endpoint, ours, theirs) = joins(&hub).await?;

    let socket = dir.path().join("own.sock");
    let listener = tokio::net::UnixListener::bind(&socket)?;
    let (streams, cancel) = (TaskTracker::new(), CancellationToken::new());
    let says = async {
        let (mut send, mut recv) = theirs.open_bi().await?;
        send.write_all(b"hello").await?;
        send.finish()?;
        let (mut client, _) = listener.accept().await?;
        client.read_to_end(&mut Vec::new()).await?;
        client.write_all(&last).await?;
        drop(client);
        streams.close();
        streams.wait().await;
        cancel.cancel();
        theirs.closed().await;
        Ok::<_, Box<dyn std::error::Error>>(recv.read_to_end(last.len()).await?)
    };
    let (ended, heard) = tokio::join!(serve(&ours, &socket, &streams, &cancel), says);
    assert_eq!(ended, None);
    let heard = heard?;
    assert!(heard == last, "{} of {} bytes", heard.len(), last.len());
    Ok(())
}
