//! What the door lets in, over real connections.

use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::{WebSocketStream, client_async};

use super::*;

const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const FRAME: &[u8] = &[0, 0, 0, 2, 7, 9];

struct Trial {
    host: String,
    server: tokio::net::UnixListener,
    _directory: tempfile::TempDir,
}

async fn trial() -> Trial {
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
    let door = Door::new(socket, host.clone(), SECRET.to_owned(), page, None);
    tokio::spawn(door.serve(listener));
    Trial {
        host,
        server,
        _directory: directory,
    }
}

impl Trial {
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
}

#[tokio::test]
async fn it_gives_out_the_page_and_nothing_else() {
    let trial = trial().await;
    let page = trial.get("/?session=a", &trial.host).await;
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.ends_with("\r\n\r\nindex.html"), "{page}");
    assert!(page.contains("frame-ancestors 'none'"), "{page}");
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
    let mut page = trial.opened().await;
    let (mut server, _) = trial.server.accept().await.unwrap();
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
    let mut first = trial.opened().await;
    let (mut before, _) = trial.server.accept().await.unwrap();
    let mut second = trial.opened().await;
    let (mut now, _) = trial.server.accept().await.unwrap();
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
