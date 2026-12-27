//! What the door lets in, over real connections.

use bytes::BytesMut;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{Failed, HelloOk};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::{WebSocketStream, client_async};

use super::*;

const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const FRAME: &[u8] = &[0, 0, 0, 2, 7, 9];

/// The person, as the server names them.
fn person() -> wire::Attribution {
    wire::Attribution {
        party: wire::Open::Known(wire::Party::Principal(wire::Open::Known(
            wire::PrincipalId::Owner,
        ))),
        evidence: wire::Open::Known(wire::Evidence::Issued),
        label: None,
    }
}

/// A program in a pane.
fn pane() -> wire::Attribution {
    wire::Attribution {
        party: wire::Open::Known(wire::Party::Block(wire::BlockRef {
            host: wire::HostKey::from_bytes([2; 16]),
            block: wire::BlockKey::from_bytes([3; 16]),
        })),
        evidence: wire::Open::Known(wire::Evidence::SameSession),
        label: None,
    }
}

fn welcome(you: wire::Attribution) -> Vec<u8> {
    let hello = HelloOk {
        major: 2,
        minor: 0,
        patch: 0,
        server: wire::InstanceId::from_bytes([1; 16]),
        max_chunk_bytes: 65536,
        compression: None,
        typed_stream: None,
        typed_resumed: None,
        host: wire::HostKey::from_bytes([2; 16]),
        client: 1,
        you: Some(Box::new(you.into())),
        features: None,
        within: None,
        program: "phux 0.1.0".to_owned(),
    };
    let mut out = BytesMut::new();
    ToClient::from(hello).encode(&mut out).unwrap();
    out.to_vec()
}

struct Trial {
    host: String,
    server: tokio::net::UnixListener,
    door: JoinHandle<Ended>,
    _directory: tempfile::TempDir,
}

async fn trial() -> Trial {
    trial_of(&person()).await
}

async fn trial_of(asker: &wire::Attribution) -> Trial {
    let directory = tempfile::tempdir().unwrap();
    for name in [
        "index.html",
        "phux.css",
        "phux.js",
        "phux.wasm.gz",
        "PaperMono-Regular.woff2",
    ] {
        std::fs::write(directory.path().join(name), name).unwrap();
    }
    std::fs::write(directory.path().join("other"), "no").unwrap();
    let socket = directory.path().join("s");
    let server = tokio::net::UnixListener::bind(&socket).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let page = Page::Named(directory.path().to_owned());
    let door = Door::new(
        socket,
        Asker::new(Some(asker)),
        host.clone(),
        SECRET.to_owned(),
        page,
        None,
    );
    let door = tokio::spawn(door.serve(listener));
    Trial {
        host,
        server,
        door,
        _directory: directory,
    }
}

impl Trial {
    async fn try_get(&self) -> io::Result<String> {
        let mut tcp = TcpStream::connect(&self.host).await?;
        let ask = format!("GET / HTTP/1.1\r\nHost: {}\r\n\r\n", self.host);
        tcp.write_all(ask.as_bytes()).await?;
        let mut said = String::new();
        tcp.read_to_string(&mut said).await?;
        Ok(said)
    }

    async fn get(&self, path: &str, host: &str) -> String {
        let mut tcp = TcpStream::connect(&self.host).await.unwrap();
        let ask = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        tcp.write_all(ask.as_bytes()).await.unwrap();
        let mut said = String::new();
        tcp.read_to_string(&mut said).await.unwrap();
        said
    }

    async fn page(&self, origin: &str, said: &str) -> Result<WebSocketStream<TcpStream>, Error> {
        let mut ask = format!("ws://{}/ws", self.host).into_client_request()?;
        let headers = ask.headers_mut();
        if !origin.is_empty() {
            headers.insert(header::ORIGIN, origin.parse().unwrap());
        }
        headers.insert(header::SEC_WEBSOCKET_PROTOCOL, said.parse().unwrap());
        let tcp = TcpStream::connect(&self.host).await?;
        let (page, response) = client_async(ask, tcp).await?;
        let protocol = &response.headers()[header::SEC_WEBSOCKET_PROTOCOL];
        assert_eq!(protocol, PROTOCOL, "the secret is not said back");
        Ok(page)
    }

    async fn opened(&self) -> WebSocketStream<TcpStream> {
        let said = format!("phux.v1, phux.bearer.{SECRET}");
        let origin = format!("http://{}", self.host);
        self.page(&origin, &said).await.unwrap()
    }

    /// A page that says hello, and the server that heard it.
    async fn greeting(&self) -> (WebSocketStream<TcpStream>, UnixStream) {
        let mut page = self.opened().await;
        page.send(Message::Binary(FRAME.into())).await.unwrap();
        let (mut server, _) = self.server.accept().await.unwrap();
        let mut heard = [0; 6];
        server.read_exact(&mut heard).await.unwrap();
        assert_eq!(heard, FRAME);
        (page, server)
    }

    /// A page that was let in.
    async fn greeted(&self) -> (WebSocketStream<TcpStream>, UnixStream) {
        let (mut page, mut server) = self.greeting().await;
        let welcome = welcome(person());
        server.write_all(&welcome).await.unwrap();
        let heard = page.next().await.unwrap().unwrap();
        assert_eq!(heard.into_data(), welcome);
        (page, server)
    }
}

#[tokio::test]
async fn it_gives_out_the_page_and_nothing_else() {
    let trial = trial().await;
    let page = trial.get("/?session=a", &trial.host).await;
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.ends_with("\r\n\r\nindex.html"), "{page}");
    assert!(page.contains("frame-ancestors 'none'"), "{page}");
    let only_here = format!("connect-src 'self' ws://{}\r\n", trial.host);
    assert!(page.contains(&only_here), "{page}");
    let module = trial.get("/phux.wasm", &trial.host).await;
    assert!(module.contains("Content-Encoding: gzip\r\n"), "{module}");
    for path in ["/other", "/../other", "/index.html", "//", "/phux.wasm.gz"] {
        let said = trial.get(path, &trial.host).await;
        assert!(said.starts_with("HTTP/1.1 404 "), "{path}: {said}");
    }
    // A foreign name that leads to this computer.
    let port = trial.host.rsplit(':').next().unwrap();
    for host in [format!("evil.example:{port}"), "127.0.0.1".to_owned()] {
        let said = trial.get("/", &host).await;
        assert!(said.starts_with("HTTP/1.1 421 "), "{host}: {said}");
    }
}

#[tokio::test]
async fn phux_is_for_this_page_with_this_secret() {
    let trial = trial().await;
    let ours = format!("http://{}", trial.host);
    let right = format!("phux.v1, phux.bearer.{SECRET}");
    let wrong = format!("phux.v1, phux.bearer.{}", SECRET.replace('0', "1"));
    let short = format!("phux.v1, phux.bearer.{}", &SECRET[1..]);
    let alone = format!("phux.bearer.{SECRET}");
    for (origin, said) in [
        (ours.as_str(), wrong.as_str()),
        (&ours, &short),
        (&ours, "phux.v1, phux.bearer."),
        (&ours, "phux.v1"),
        (&ours, &alone),
        ("http://127.0.0.1:1", &right),
        ("http://evil.example", &right),
        ("null", &right),
        ("", &right),
    ] {
        let no = trial.page(origin, said).await;
        let Err(Error::Http(no)) = no else {
            panic!("{origin} {said}: {no:?}");
        };
        assert_eq!(no.status(), StatusCode::FORBIDDEN, "{origin} {said}");
    }
    let came = timeout(Duration::from_millis(100), trial.server.accept()).await;
    assert!(came.is_err(), "the server never heard of them");
}

#[tokio::test]
async fn frames_go_both_ways_and_nothing_else_does() {
    let trial = trial().await;
    let (mut page, mut server) = trial.greeted().await;
    page.send(Message::Binary(FRAME.into())).await.unwrap();
    let mut heard = [0; 6];
    server.read_exact(&mut heard).await.unwrap();
    assert_eq!(heard, FRAME);
    // Two at once are two messages.
    server.write_all(&[FRAME, FRAME].concat()).await.unwrap();
    for _ in 0..2 {
        assert_eq!(page.next().await.unwrap().unwrap().into_data(), FRAME);
    }
    page.send(Message::Binary(vec![0, 0, 0, 9, 1].into()))
        .await
        .unwrap();
    assert_eq!(
        server.read(&mut heard).await.unwrap(),
        0,
        "a broken one ends it"
    );
}

#[tokio::test]
async fn a_second_page_takes_the_place_of_the_first() {
    let trial = trial().await;
    let (mut first, mut before) = trial.greeted().await;
    let (mut second, mut now) = trial.greeted().await;
    let Some(Ok(Message::Close(Some(why)))) = first.next().await else {
        panic!("the first page is told");
    };
    assert_eq!(u16::from(why.code), REPLACED);
    assert_eq!(before.read(&mut [0; 9]).await.unwrap(), 0);
    second.send(Message::Binary(FRAME.into())).await.unwrap();
    let mut heard = [0; 6];
    now.read_exact(&mut heard).await.unwrap();
    assert_eq!(heard, FRAME);
}

/// The pane of this door has ended, and the server sees nobody but the person.
#[tokio::test]
async fn a_page_that_counts_as_somebody_else_gets_nothing_and_ends_the_door() {
    let trial = trial_of(&pane()).await;
    let (mut page, mut server) = trial.greeting().await;
    // It does not wait for the answer.
    page.send(Message::Binary(FRAME.into())).await.unwrap();
    let early = timeout(Duration::from_millis(100), server.read(&mut [0; 9])).await;
    assert!(early.is_err(), "nothing goes on before the answer");
    server.write_all(&welcome(person())).await.unwrap();
    // It could be gone before it reads that.
    let _ = server.read(&mut [0; 9]).await;
    let said = page.next().await;
    assert!(
        !matches!(said, Some(Ok(Message::Binary(_)))),
        "the page heard of it: {said:?}"
    );
    let ended = timeout(PATIENCE, trial.door).await.unwrap().unwrap();
    assert!(matches!(ended, Ended::Another));
    assert!(TcpStream::connect(&trial.host).await.is_err());
}

#[tokio::test]
async fn a_page_hears_why_the_server_refused_it() {
    let trial = trial().await;
    let (mut page, mut server) = trial.greeting().await;
    let failed = Failed {
        request_id: None,
        code: phux_protocol::wire::frame::ErrorCode::VersionIncompatible,
        message: "no".to_owned(),
        refusal: None,
        outcome: None,
        operation: None,
    };
    let mut no = BytesMut::new();
    ToClient::from(failed).encode(&mut no).unwrap();
    server.write_all(&no).await.unwrap();
    assert_eq!(page.next().await.unwrap().unwrap().into_data(), no);
    assert!(matches!(page.next().await, Some(Ok(Message::Close(_)))));
}

#[tokio::test]
async fn a_head_without_an_end_is_not_waited_for() {
    let trial = trial().await;
    let mut tcp = TcpStream::connect(&trial.host).await.unwrap();
    let head = format!("GET / HTTP/1.1\r\nHost: {}\r\nX: ", trial.host);
    tcp.write_all(head.as_bytes()).await.unwrap();
    let more = [b'x'; 1024];
    let refused = async {
        while tcp.write_all(&more).await.is_ok() {
            tokio::task::yield_now().await;
        }
    };
    timeout(PATIENCE / 2, refused).await.unwrap();
}

#[tokio::test]
async fn more_than_enough_connections_are_turned_away() {
    let trial = trial().await;
    let mut held = Vec::new();
    for _ in 0..MOST {
        held.push(TcpStream::connect(&trial.host).await.unwrap());
    }
    let mut late = TcpStream::connect(&trial.host).await.unwrap();
    let said = timeout(PATIENCE / 2, late.read(&mut [0; 9])).await.unwrap();
    assert!(matches!(said, Ok(0) | Err(_)), "{said:?}");
    // Room again when one leaves.
    held.pop();
    let page = async {
        while !matches!(trial.try_get().await, Ok(page) if page.contains("200 OK")) {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE / 2, page).await.unwrap();
}
