//! What the door lets in, over real connections.

use bytes::BytesMut;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{Failed, HelloOk};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::{WebSocketStream, client_async};

use super::*;

type Tested<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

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

fn welcome(you: wire::Attribution) -> Tested<Vec<u8>> {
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
        may: None,
        held: None,
        program: "phux 0.1.0".to_owned(),
    };
    let mut out = BytesMut::new();
    ToClient::from(hello).encode(&mut out)?;
    Ok(out.to_vec())
}

fn value(text: &str) -> Result<HeaderValue, Error> {
    Ok(HeaderValue::from_str(text).map_err(tokio_tungstenite::tungstenite::http::Error::from)?)
}

/// What the page is told next.
async fn hears(page: &mut WebSocketStream<TcpStream>) -> Tested<Message> {
    Ok(page.next().await.ok_or("the page's connection is over")??)
}

struct Trial {
    host: String,
    server: tokio::net::UnixListener,
    door: JoinHandle<Ended>,
    _directory: tempfile::TempDir,
}

async fn trial() -> Tested<Trial> {
    trial_of(&person()).await
}

async fn trial_of(asker: &wire::Attribution) -> Tested<Trial> {
    let directory = tempfile::tempdir()?;
    for name in [
        "index.html",
        "phux.css",
        "phux.js",
        "phux.wasm.gz",
        "Icons.ttf.gz",
        "PaperMono-Regular.woff2",
    ] {
        std::fs::write(directory.path().join(name), name)?;
    }
    std::fs::write(directory.path().join("other"), "no")?;
    let socket = directory.path().join("s");
    let server = tokio::net::UnixListener::bind(&socket)?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let host = listener.local_addr()?.to_string();
    let page = Page::named(directory.path().to_owned())?;
    let door = Door::new(
        socket,
        Asker::new(Some(asker)),
        host.clone(),
        SECRET.to_owned(),
        page,
        None,
    );
    let door = tokio::spawn(door.serve(listener));
    Ok(Trial {
        host,
        server,
        door,
        _directory: directory,
    })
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

    async fn get(&self, path: &str, host: &str) -> Tested<String> {
        let mut tcp = TcpStream::connect(&self.host).await?;
        let ask = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        tcp.write_all(ask.as_bytes()).await?;
        let mut said = String::new();
        tcp.read_to_string(&mut said).await?;
        Ok(said)
    }

    async fn page(&self, origin: &str, said: &str) -> Result<WebSocketStream<TcpStream>, Error> {
        let mut ask = format!("ws://{}/ws", self.host).into_client_request()?;
        let headers = ask.headers_mut();
        if !origin.is_empty() {
            headers.insert(header::ORIGIN, value(origin)?);
        }
        headers.insert(header::SEC_WEBSOCKET_PROTOCOL, value(said)?);
        let tcp = TcpStream::connect(&self.host).await?;
        let (page, response) = client_async(ask, tcp).await?;
        let protocol = &response.headers()[header::SEC_WEBSOCKET_PROTOCOL];
        assert_eq!(protocol, PROTOCOL, "the secret is not said back");
        Ok(page)
    }

    async fn opened(&self) -> Tested<WebSocketStream<TcpStream>> {
        let said = format!("phux.v1, phux.bearer.{SECRET}");
        let origin = format!("http://{}", self.host);
        Ok(self.page(&origin, &said).await?)
    }

    /// A page that says hello, and the server that heard it.
    async fn greeting(&self) -> Tested<(WebSocketStream<TcpStream>, UnixStream)> {
        let mut page = self.opened().await?;
        page.send(Message::Binary(FRAME.into())).await?;
        let (mut server, _) = self.server.accept().await?;
        let mut heard = [0; 6];
        server.read_exact(&mut heard).await?;
        assert_eq!(heard, FRAME);
        Ok((page, server))
    }

    /// A page that was let in.
    async fn greeted(&self) -> Tested<(WebSocketStream<TcpStream>, UnixStream)> {
        let (mut page, mut server) = self.greeting().await?;
        let welcome = welcome(person())?;
        server.write_all(&welcome).await?;
        let heard = hears(&mut page).await?;
        assert_eq!(heard.into_data(), welcome);
        Ok((page, server))
    }
}

#[tokio::test]
async fn it_gives_out_the_page_and_nothing_else() -> Tested {
    let trial = trial().await?;
    let page = trial.get("/?session=a", &trial.host).await?;
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.ends_with("\r\n\r\nindex.html"), "{page}");
    assert!(page.contains("frame-ancestors 'none'"), "{page}");
    let only_here = format!("connect-src 'self' ws://{}\r\n", trial.host);
    assert!(page.contains(&only_here), "{page}");
    for packed in ["/phux.wasm", "/Icons.ttf"] {
        let said = trial.get(packed, &trial.host).await?;
        assert!(said.contains("Content-Encoding: gzip\r\n"), "{said}");
    }
    for path in ["/other", "/../other", "/index.html", "//", "/phux.wasm.gz"] {
        let said = trial.get(path, &trial.host).await?;
        assert!(said.starts_with("HTTP/1.1 404 "), "{path}: {said}");
    }
    // A foreign name that leads to this computer.
    let port = trial.host.rsplit(':').next().unwrap_or_default();
    for host in [format!("evil.example:{port}"), "127.0.0.1".to_owned()] {
        let said = trial.get("/", &host).await?;
        assert!(said.starts_with("HTTP/1.1 421 "), "{host}: {said}");
    }
    Ok(())
}

#[tokio::test]
async fn phux_is_for_this_page_with_this_secret() -> Tested {
    let trial = trial().await?;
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
    Ok(())
}

#[tokio::test]
async fn frames_go_both_ways_and_nothing_else_does() -> Tested {
    let trial = trial().await?;
    let (mut page, mut server) = trial.greeted().await?;
    page.send(Message::Binary(FRAME.into())).await?;
    let mut heard = [0; 6];
    server.read_exact(&mut heard).await?;
    assert_eq!(heard, FRAME);
    // Two at once are two messages.
    server.write_all(&[FRAME, FRAME].concat()).await?;
    for _ in 0..2 {
        assert_eq!(hears(&mut page).await?.into_data(), FRAME);
    }
    page.send(Message::Binary(vec![0, 0, 0, 9, 1].into()))
        .await?;
    assert_eq!(server.read(&mut heard).await?, 0, "a broken one ends it");
    Ok(())
}

#[tokio::test]
async fn a_second_page_takes_the_place_of_the_first() -> Tested {
    let trial = trial().await?;
    let (mut first, mut before) = trial.greeted().await?;
    let (mut second, mut now) = trial.greeted().await?;
    let Some(Ok(Message::Close(Some(why)))) = first.next().await else {
        panic!("the first page is told");
    };
    assert_eq!(u16::from(why.code), REPLACED);
    assert_eq!(before.read(&mut [0; 9]).await?, 0);
    second.send(Message::Binary(FRAME.into())).await?;
    let mut heard = [0; 6];
    now.read_exact(&mut heard).await?;
    assert_eq!(heard, FRAME);
    Ok(())
}

/// The pane of this door has ended, and the server sees nobody but the person.
#[tokio::test]
async fn a_page_that_counts_as_somebody_else_gets_nothing_and_ends_the_door() -> Tested {
    let mut trial = trial_of(&pane()).await?;
    let (mut page, mut server) = trial.greeting().await?;
    // It does not wait for the answer.
    page.send(Message::Binary(FRAME.into())).await?;
    let early = timeout(Duration::from_millis(100), server.read(&mut [0; 9])).await;
    assert!(early.is_err(), "nothing goes on before the answer");
    server.write_all(&welcome(person())?).await?;
    // It could be gone before it reads that.
    let _ = server.read(&mut [0; 9]).await;
    let said = page.next().await;
    assert!(
        !matches!(said, Some(Ok(Message::Binary(_)))),
        "the page heard of it: {said:?}"
    );
    let ended = timeout(PATIENCE, &mut trial.door).await??;
    assert!(matches!(ended, Ended::Another));
    // To connect can still work: a program that another test starts can hold
    // the listener for a moment. But nobody answers.
    let said = timeout(Duration::from_millis(100), trial.try_get()).await;
    assert!(!matches!(said, Ok(Ok(page)) if page.contains("200 OK")));
    Ok(())
}

#[tokio::test]
async fn a_page_hears_why_the_server_refused_it() -> Tested {
    let trial = trial().await?;
    let (mut page, mut server) = trial.greeting().await?;
    let failed = Failed {
        request_id: None,
        code: phux_protocol::wire::frame::ErrorCode::VersionIncompatible,
        message: "no".to_owned(),
        refusal: None,
        outcome: None,
        operation: None,
    };
    let mut no = BytesMut::new();
    ToClient::from(failed).encode(&mut no)?;
    server.write_all(&no).await?;
    assert_eq!(hears(&mut page).await?.into_data(), no);
    assert!(matches!(page.next().await, Some(Ok(Message::Close(_)))));
    Ok(())
}

#[tokio::test]
async fn a_head_without_an_end_is_not_waited_for() -> Tested {
    let trial = trial().await?;
    let mut tcp = TcpStream::connect(&trial.host).await?;
    let head = format!("GET / HTTP/1.1\r\nHost: {}\r\nX: ", trial.host);
    tcp.write_all(head.as_bytes()).await?;
    let more = [b'x'; 1024];
    let refused = async {
        while tcp.write_all(&more).await.is_ok() {
            tokio::task::yield_now().await;
        }
    };
    timeout(PATIENCE / 2, refused).await?;
    Ok(())
}

#[tokio::test]
async fn more_than_enough_connections_are_turned_away() -> Tested {
    let trial = trial().await?;
    let mut held = Vec::new();
    for _ in 0..MOST {
        held.push(TcpStream::connect(&trial.host).await?);
    }
    let mut late = TcpStream::connect(&trial.host).await?;
    let said = timeout(PATIENCE / 2, late.read(&mut [0; 9])).await?;
    assert!(matches!(said, Ok(0) | Err(_)), "{said:?}");
    // Room again when one leaves.
    assert!(held.pop().is_some());
    let page = async {
        while !matches!(trial.try_get().await, Ok(page) if page.contains("200 OK")) {
            tokio::task::yield_now().await;
        }
    };
    timeout(PATIENCE / 2, page).await?;
    Ok(())
}
