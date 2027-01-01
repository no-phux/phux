//! Devices that come over a real QUIC connection, with a record in a real
//! registry.

use std::net::SocketAddr;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as Plain;
use std::path::Path;

use bytes::{BufMut as _, BytesMut};
use phux_config::{PolicyCfg, PolicyMode, SatelliteConfigEntry};
use phux_core::block::{BlockKey, HostKey};
use phux_dial::quic::{QuicDial, dial};
use phux_dial::{CertTrust, TlsClientIdentity};
use phux_protocol::wire::frame::{MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::task::{JoinHandle, LocalSet};

use super::super::hands::take;
use super::super::{Around, Ended, Seen, serve};
use super::{SOON, Tested};
use crate::hub::SatelliteSource;
use crate::policy::seats::SEATS;
use crate::runtime::ServerEnv;
use crate::runtime::listeners::listening::{Listen, Listening};
use crate::test_support::{private_tempdir, write_test_credential};
use crate::transport::FrameReader as _;
use crate::transport::quic::QuicReader;
use crate::workload::tickets::{Invite, May, invite};
use crate::workload::{EnrolledFor, WorkloadPaths, init_authority};

mod out;

const TOKEN: [u8; crate::auth::TOKEN_LEN] = [0x11; crate::auth::TOKEN_LEN];

/// The server's end, and the edge in a task.
struct Server {
    to: OwnedWriteHalf,
    from: BufReader<OwnedReadHalf>,
    hands: UnixStream,
    edge: JoinHandle<Ended>,
    addr: SocketAddr,
    paths: WorkloadPaths,
    dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.edge.abort();
    }
}

impl Server {
    async fn new() -> Tested<Self> {
        let dir = private_tempdir();
        let at = |name: &str| dir.path().join(name);
        let paths = WorkloadPaths::in_dir(dir.path());
        init_authority(&paths.ca_cert, &paths.ca_key)?;
        let (cert, key) = (at("cert.pem"), at("key.pem"));
        crate::transport::tls::ensure_self_signed(&cert, &key)?;
        write_test_credential(&at("tokens"), &TOKEN);
        let env = ServerEnv {
            quic_addr: Some(([127, 0, 0, 1], 0).into()),
            // As on an address that others can reach.
            ws_secure: true,
            ws_tokens: Some(at("tokens")),
            tls_cert: Some(cert),
            tls_key: Some(key),
            workload_ca: Some(paths.ca_cert.clone()),
            workload_ca_key: Some(paths.ca_key.clone()),
            workload_keys: Some(paths.registry.clone()),
            no_auto_listen: true,
            ..ServerEnv::default()
        };
        let policy = PolicyCfg {
            mode: Some(PolicyMode::Paired),
            tailnet_owner: false,
        };
        let listen = Listen {
            policy,
            env,
            ..Listen::default()
        };
        let listening = Listening::of(listen, false)?;
        let (words, edge_words) = UnixStream::pair()?;
        let (hands, edge_hands) = UnixStream::pair()?;
        let around = Around {
            socket: at("phux2.sock"),
            dir: dir.path().to_owned(),
            linked: SatelliteSource::new(|| Ok(linked())),
            uplinks: None,
            ssh: at("ssh").into(),
            work_store: None,
        };
        let edge = tokio::task::spawn_local(async move {
            let comes_first =
                Box::new(|| -> crate::runtime::listeners::IsBehind { Box::new(|| false) });
            let sockets = (edge_words, edge_hands);
            serve(
                sockets,
                "1",
                listening,
                &Seen::default(),
                comes_first,
                around,
            )
            .await
        });
        let (from, to) = words.into_split();
        let mut server = Self {
            to,
            from: BufReader::new(from),
            hands,
            edge,
            addr: ([127, 0, 0, 1], 0).into(),
            paths,
            dir,
        };
        assert_eq!(server.hears("edge").await?, json!({ "edge": "1" }));
        server.says(&json!({ "server": "1" })).await?;
        loop {
            let listeners = server.hears("listeners").await?;
            let quic = &listeners["listeners"][0];
            if quic["bound"] == json!(true) {
                server.addr = quic["addr"].as_str().ok_or("no address")?.parse()?;
                return Ok(server);
            }
        }
    }

    async fn says(&mut self, word: &Value) -> Tested {
        Ok(self.to.write_all(format!("{word}\n").as_bytes()).await?)
    }

    async fn next(&mut self) -> Tested<Value> {
        let mut line = String::new();
        tokio::time::timeout(SOON, self.from.read_line(&mut line)).await??;
        Ok(serde_json::from_str(&line)?)
    }

    /// The next line that has `word`.
    async fn hears(&mut self, word: &str) -> Tested<Value> {
        loop {
            let line = self.next().await?;
            if line.get(word).is_some() {
                return Ok(line);
            }
        }
    }

    /// Whoever comes next, and their connection.
    async fn comes(&mut self) -> Tested<(Value, UnixStream)> {
        let line = self.hears("comes").await?;
        assert_eq!(line["comes"], line["fd"]);
        let number = line["fd"].as_u64().ok_or("no number")?;
        let fd: OwnedFd = take(&self.hands, number)?;
        Ok((line, UnixStream::from_std(Plain::from(fd))?))
    }

    fn pair(&self, name: &str, scopes: &[&str]) -> Tested<(QuicDial, String)> {
        let dir = self.dir.path().join(name);
        std::fs::create_dir(&dir)?;
        let (identity, id) = enroll(&self.paths, &dir, scopes)?;
        let way = QuicDial {
            addr: self.addr,
            alternates: Vec::new(),
            server_name: "localhost".to_owned(),
            token: Some(TOKEN.to_vec()),
            trust: CertTrust::SkipVerify,
            inner: None,
            identity: Some(identity),
        };
        Ok((way, id))
    }

    /// Nobody has a record any more.
    fn forgets(&self) -> Tested {
        let mut records: Value = serde_json::from_slice(&std::fs::read(&self.paths.registry)?)?;
        records["credentials"] = json!([]);
        records["generation"] = json!(records["generation"].as_u64().unwrap_or(0) + 1);
        std::fs::write(&self.paths.registry, serde_json::to_vec(&records)?)?;
        Ok(())
    }

    async fn ended(&mut self) -> Tested<Ended> {
        Ok(tokio::time::timeout(SOON, &mut self.edge).await??)
    }
}

/// The one computer that is linked. What is there is up to the test.
fn linked() -> Vec<SatelliteConfigEntry> {
    vec![SatelliteConfigEntry {
        name: "box".to_owned(),
        endpoint: "ssh://box".to_owned(),
        enabled: true,
        token_file: None,
        cert_fingerprint: None,
        client_cert: None,
        client_key: None,
        color: None,
        link: None,
    }]
}

fn enroll(
    paths: &WorkloadPaths,
    dir: &Path,
    scopes: &[&str],
) -> Tested<(TlsClientIdentity, String)> {
    let (certificate, private_key) = (dir.join("pem"), dir.join("key"));
    let key = rcgen::KeyPair::generate()?;
    std::fs::write(&private_key, key.serialize_pem())?;
    let record = paths.enroll_test_scopes(&key, &certificate, scopes, Some(EnrolledFor::Human));
    let identity = TlsClientIdentity::PemFiles {
        certificate,
        private_key,
    };
    Ok((identity, record.id))
}

/// A device's end.
struct Far {
    _connection: (quinn::Endpoint, quinn::Connection),
    to: quinn::SendStream,
    from: QuicReader,
}

impl Far {
    async fn dial(way: &QuicDial) -> Tested<Self> {
        let dialed = tokio::time::timeout(SOON, dial(way)).await??;
        let (endpoint, connection, to, from) = dialed;
        Ok(Self {
            _connection: (endpoint, connection),
            to,
            from: QuicReader::from_stream(from),
        })
    }

    async fn hears(&mut self) -> Tested<Option<BytesMut>> {
        let next = self.from.read_frame_capped(MAX_FRAME_LEN);
        Ok(tokio::time::timeout(SOON, next).await?.ok().flatten())
    }
}

/// A frame of a kind that nobody knows.
fn frame(len: u32) -> BytesMut {
    let mut frame = BytesMut::new();
    frame.put_u32(len);
    frame.resize(4 + len as usize, 0xee);
    frame
}

async fn local<T>(test: impl Future<Output = T>) -> T {
    LocalSet::new().run_until(test).await
}

#[tokio::test]
async fn bytes_go_both_ways_whatever_they_are() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (way, id) = server.pair("phone", &["observe,input@global"])?;
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        let (line, mut here) = server.comes().await?;
        let who = &line["who"];
        assert_eq!(who["id"], json!(id));
        assert_eq!(who["kind"], json!("human"));
        assert_eq!(who["transport"], json!("quic"));
        assert_eq!(who["from"], json!("127.0.0.1"));
        assert_eq!(
            (&who["looks"], &who["shows"]),
            (&json!(false), &Value::Null)
        );
        let paired = server.hears("paired").await?;
        assert_eq!(paired["paired"][0]["id"], json!(id));
        assert_eq!(paired["paired"][0]["may"], who["may"]);

        let mut first = vec![0; 13];
        here.read_exact(&mut first).await?;
        assert_eq!(first, frame(9));
        // More than any buffer between them holds, in both directions at once.
        let much = frame(3 << 20);
        let (sent, mut came) = (much.clone(), vec![0; much.len()]);
        let (mut from, mut to) = here.into_split();
        let (up, down, there, back) = tokio::join!(
            far.to.write_all(&much),
            to.write_all(&sent),
            from.read_exact(&mut came),
            async { far.from.read_frame_capped(MAX_FRAME_LEN).await },
        );
        up?;
        down?;
        there?;
        assert_eq!(came, much);
        assert_eq!(back?, Some(much));

        // The last that the server says still gets there.
        to.write_all(&frame(5)).await?;
        drop((from, to));
        assert_eq!(far.hears().await?, Some(frame(5)));
        assert_eq!(far.hears().await?, None);
        Ok(())
    })
    .await
}

/// Nobody is here, and the server asked for nothing to be watched.
#[tokio::test]
async fn who_is_paired_is_said_whenever_it_is_asked() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let who = json!({ "paired": null, "ask": 6 });
        server.says(&who).await?;
        let none = json!({ "paired": [], "starts": [], "why": null, "ask": 6 });
        assert_eq!(server.hears("ask").await?, none);

        let (_, id) = server.pair("phone", &["observe,input@global"])?;
        let whom = Invite {
            host: HostKey::from_bytes([7; 16]),
            block: BlockKey::from_bytes([1; 16]),
            called: "plan (@7)".to_owned(),
            may: May::Start,
            name: None,
        };
        invite(&server.paths.registry, &whom, 3600, 600)?;
        server.says(&who).await?;
        let said = server.hears("ask").await?;
        let may = json!(["observe,input@global"]);
        let phone = json!({ "id": id, "kind": "human", "for": null, "may": may });
        assert_eq!(said["paired"], json!([phone]));
        assert_eq!(said["starts"][0]["block"], json!(whom.block));
        assert_eq!(said["starts"].as_array().map(Vec::len), Some(1));

        std::fs::write(&server.paths.registry, "{")?;
        server.says(&who).await?;
        let said = server.hears("ask").await?;
        assert_eq!(
            (&said["paired"], &said["starts"]),
            (&json!(null), &json!(null))
        );
        assert!(said["why"].is_string(), "{said}");
        Ok(())
    })
    .await
}

#[tokio::test]
async fn the_first_message_has_to_be_small() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (way, _) = server.pair("phone", &["observe@global"])?;
        let mut far = Far::dial(&way).await?;
        drop(far.to.write_all(&frame(MAX_PRE_HELLO_FRAME_LEN + 1)).await);
        let (_, mut here) = server.comes().await?;
        let read = tokio::time::timeout(SOON, here.read(&mut [0; 8])).await??;
        assert_eq!(read, 0);
        Ok(())
    })
    .await
}

#[tokio::test]
async fn whose_record_is_taken_back_has_to_go() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (way, _) = server.pair("phone", &["observe@global"])?;
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        let (line, mut here) = server.comes().await?;
        here.read_exact(&mut [0; 13]).await?;
        server.forgets()?;
        let gone = server.hears("gone").await?;
        assert_eq!(gone, json!({ "gone": line["comes"], "why": "revoked" }));
        // Nothing more of it comes in, and it hears what the server still says.
        drop(far.to.write_all(&frame(9)).await);
        assert_eq!(here.read(&mut [0; 8]).await?, 0);
        here.write_all(&frame(5)).await?;
        drop(here);
        assert_eq!(far.hears().await?, Some(frame(5)));
        assert_eq!(far.hears().await?, None);
        assert_eq!(server.hears("paired").await?["paired"], json!([]));
        Ok(())
    })
    .await
}

#[tokio::test]
async fn one_device_has_so_many_connections_and_others_have_theirs() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (way, _) = server.pair("phone", &["observe@global"])?;
        let (other, id) = server.pair("other", &["observe@global"])?;
        let mut all = Vec::new();
        for _ in 0..SEATS {
            let mut far = Far::dial(&way).await?;
            far.to.write_all(&frame(9)).await?;
            all.push((server.comes().await?, far));
        }
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        assert_eq!(all.len(), SEATS);
        let last = far.hears().await?.ok_or("it hears nothing")?;
        let last = String::from_utf8_lossy(&last).into_owned();
        assert!(
            last.contains("too many connections of one device"),
            "{last}"
        );
        let mut far = Far::dial(&other).await?;
        far.to.write_all(&frame(9)).await?;
        let (line, _here) = server.comes().await?;
        assert_eq!(line["who"]["id"], json!(id));
        Ok(())
    })
    .await
}

#[tokio::test]
async fn at_the_door_they_wait() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (way, _) = server.pair("phone", &["observe@global"])?;
        server.says(&json!({ "hold": true })).await?;
        // Its answer comes after that.
        server.says(&json!({ "listeners": null, "ask": 4 })).await?;
        let listeners = server.hears("ask").await?;
        assert_eq!(listeners["ask"], json!(4));
        assert_eq!(listeners["listeners"][0]["bound"], json!(true));
        let waits = tokio::task::spawn_local(async move {
            let mut far = Far::dial(&way).await.map_err(|why| why.to_string())?;
            let sent = far.to.write_all(&frame(9)).await;
            sent.map(|()| far).map_err(|why| why.to_string())
        });
        let early = tokio::time::timeout(SOON / 60, server.hears("comes")).await;
        assert!(early.is_err(), "{early:?}");
        server.says(&json!({ "hold": false })).await?;
        let (_, mut here) = server.comes().await?;
        here.read_exact(&mut [0; 13]).await?;
        drop(waits.await??);
        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_door_for_one_attach_lets_in_who_has_its_token_and_a_record() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (known, id) = server.pair("phone", &["observe@global"])?;
        let door = json!({ "port_range": null, "linger_secs": 600 });
        server.says(&json!({ "door": door, "ask": 5 })).await?;
        let said = server.hears("door").await?;
        assert_eq!((&said["ask"], &said["why"]), (&json!(5), &Value::Null));
        let mut there = known.clone();
        let port = said["door"]["port"].as_u64().ok_or("no port")?;
        there.addr.set_port(u16::try_from(port)?);
        there.token = Some(hex::decode(said["door"]["token"].as_str().ok_or("none")?)?);
        let mut far = Far::dial(&there).await?;
        far.to.write_all(&frame(9)).await?;
        let (line, here) = server.comes().await?;
        assert_eq!(line["who"]["id"], json!(id));
        drop(here);

        // The token of all other ways is none here.
        there.token = known.token;
        let other = async {
            let mut far = Far::dial(&there).await?;
            far.to.write_all(&frame(9)).await?;
            far.hears().await
        };
        assert!(!matches!(other.await, Ok(Some(_))));
        let early = tokio::time::timeout(SOON / 60, server.hears("comes")).await;
        assert!(early.is_err(), "{early:?}");

        let wrong = json!({ "port_range": [0, 1], "linger_secs": 0 });
        server.says(&json!({ "door": wrong, "ask": 6 })).await?;
        let said = server.hears("door").await?;
        assert_eq!((&said["ask"], &said["door"]), (&json!(6), &Value::Null));
        assert!(said["why"].is_string(), "{said}");
        Ok(())
    })
    .await
}

#[tokio::test]
async fn told_to_end_it_sends_what_is_left() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        let (way, _) = server.pair("phone", &["observe@global"])?;
        let mut far = Far::dial(&way).await?;
        far.to.write_all(&frame(9)).await?;
        let (_, mut here) = server.comes().await?;
        server.says(&json!({ "ends": "restarting" })).await?;
        here.write_all(&frame(5)).await?;
        drop(here);
        assert_eq!(far.hears().await?, Some(frame(5)));
        drop(far);
        let ended = server.ended().await?;
        assert!(
            matches!(&ended, Ended::Told(why) if why == "restarting"),
            "{ended}"
        );
        Ok(())
    })
    .await
}

#[tokio::test]
async fn without_its_server_it_ends() -> Tested {
    local(async {
        let mut server = Server::new().await?;
        server.says(&json!({ "what": 1 })).await?;
        let ended = server.ended().await?;
        assert!(matches!(ended, Ended::Deaf(_)), "{ended}");

        let mut server = Server::new().await?;
        server.says(&json!({ "server": "2" })).await?;
        let ended = server.ended().await?;
        assert!(matches!(ended, Ended::AnotherBuild(_)), "{ended}");

        let mut server = Server::new().await?;
        server.to.shutdown().await?;
        let ended = server.ended().await?;
        assert!(matches!(ended, Ended::Deaf(_)), "{ended}");
        Ok(())
    })
    .await
}
