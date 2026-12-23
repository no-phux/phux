use super::*;

use tokio::io::AsyncReadExt;

use crate::transport::web_page::{CSP, MAX_SENDS, SENDS, respond};

type TestResult = Result<(), Box<dyn std::error::Error>>;

// Test builds serve web_page's stand-in bundle: `/` and the wasm module.

fn answer(head: &str) -> (String, &'static [u8]) {
    let (response, body) = respond(head.as_bytes());
    (String::from_utf8_lossy(&response).into_owned(), body)
}

fn assert_hardened(response: &str) {
    for header in [
        format!("Content-Security-Policy: {CSP}\r\n"),
        "Referrer-Policy: no-referrer\r\n".to_owned(),
        "X-Content-Type-Options: nosniff\r\n".to_owned(),
        "Connection: close\r\n".to_owned(),
    ] {
        assert!(response.contains(&header), "{header:?} missing: {response}");
    }
}

#[test]
fn the_page_and_its_assets_are_served_with_security_headers() {
    let (response, body) = answer("GET / HTTP/1.1\r\nHost: h:1\r\n\r\n");
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert!(response.contains("Content-Type: text/html; charset=utf-8\r\n"));
    assert!(response.contains("Content-Length: 15\r\n"));
    assert_eq!(body, b"<!doctype html>");
    assert_hardened(&response);

    // The query and fragment never pick a file.
    let (response, body) = answer("GET /pkg/phux_web_bg.wasm?v=1 HTTP/1.1\r\n\r\n");
    assert!(response.contains("Content-Type: application/wasm\r\n"));
    assert_eq!(body, b"\0asm");

    // HEAD: the same head, no body.
    let (response, body) = answer("HEAD / HTTP/1.1\r\n\r\n");
    assert!(response.contains("Content-Length: 15\r\n"));
    assert!(body.is_empty());
}

#[test]
fn nothing_outside_the_bundle_is_served() {
    for target in [
        "/index.html",
        "/pkg/",
        "/pkg/../Cargo.toml",
        "/../../etc/passwd",
        "//etc/passwd",
        "/%2e%2e/Cargo.toml",
        "",
    ] {
        let (response, body) = answer(&format!("GET {target} HTTP/1.1\r\n\r\n"));
        assert!(response.starts_with("HTTP/1.1 404 Not Found\r\n"), "{target}");
        assert_eq!(body, b"not found\n");
        assert_hardened(&response);
    }
    let (response, _) = answer("POST / HTTP/1.1\r\n\r\n");
    assert!(response.starts_with("HTTP/1.1 405 Method Not Allowed\r\n"));
    assert!(response.contains("Allow: GET, HEAD\r\n"));
}

/// Send `head` in `chunk`-byte writes and read the whole response.
async fn fetch(addr: SocketAddr, head: &str, chunk: usize) -> io::Result<String> {
    let mut tcp = TcpStream::connect(addr).await?;
    tcp.set_nodelay(true)?;
    for part in head.as_bytes().chunks(chunk) {
        tcp.write_all(part).await?;
        tcp.flush().await?;
    }
    let mut response = Vec::new();
    tcp.read_to_end(&mut response).await?;
    Ok(String::from_utf8_lossy(&response).into_owned())
}

async fn get(addr: SocketAddr, target: &str) -> io::Result<String> {
    fetch(addr, &format!("GET {target} HTTP/1.1\r\nHost: {addr}\r\n\r\n"), usize::MAX).await
}

/// A token-gated listener answers a plain `GET` without a token and admits
/// no connection for it; a bearer upgrade on the same port still works.
#[tokio::test]
async fn the_listener_serves_the_page_without_a_token_and_still_upgrades() -> TestResult {
    let (listener, addr, token, _tokens) = token_listener().await;
    let clients = async {
        let page = get(addr, "/").await?;
        let module = get(addr, "/pkg/phux_web_bg.wasm").await?;
        // A head trickled in byte by byte still ends where it ends.
        let trickled = fetch(addr, "GET / HTTP/1.1\r\nHost: h\r\n\r\n", 1).await?;
        let outside = get(addr, "/etc/passwd").await?;
        let tcp = TcpStream::connect(addr).await?;
        let (mut ws, _) =
            tokio_tungstenite::client_async(bearer_request(addr, &token), tcp).await?;
        ws.send(Message::Binary(FRAME.to_vec().into())).await?;
        Ok::<_, Box<dyn std::error::Error>>((page, module, trickled, outside, ws))
    };
    let server = async {
        let (mut reader, _writer, _peer) = listener.accept().await?;
        reader.read_frame().await
    };
    let (read, clients) =
        tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(server, clients) })
            .await?;
    let (page, module, trickled, outside, _ws) = clients?;
    assert_eq!(read?.as_deref(), Some(&FRAME[..]));

    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.ends_with("\r\n\r\n<!doctype html>"), "{page}");
    assert_hardened(&page);
    assert!(module.contains("Content-Type: application/wasm\r\n"), "{module}");
    assert!(trickled.starts_with("HTTP/1.1 200 OK\r\n"), "{trickled}");
    assert!(outside.starts_with("HTTP/1.1 404 Not Found\r\n"), "{outside}");
    Ok(())
}

/// With every send permit taken, a request is closed unanswered instead of
/// spawning another send; a freed permit serves the next one.
#[tokio::test]
async fn page_sends_in_flight_are_bounded() -> TestResult {
    let listener = WsListener::bind("127.0.0.1:0".parse()?, AllowedOrigins::default()).await?;
    let addr = listener.local_addr()?;
    let held = SENDS.try_acquire_many(u32::try_from(MAX_SENDS)?)?;
    let drive = async {
        // Admissions run only while the listener is polled; nothing upgrades.
        let _ = tokio::time::timeout(Duration::from_secs(10), listener.accept()).await;
    };
    let clients = async {
        let refused = get(addr, "/").await?;
        drop(held);
        let served = get(addr, "/").await?;
        io::Result::Ok((refused, served))
    };
    let (refused, served) = tokio::select! {
        () = drive => return Err("the listener stopped".into()),
        result = clients => result?,
    };
    assert_eq!(refused, "");
    assert!(served.starts_with("HTTP/1.1 200 OK\r\n"), "{served}");
    Ok(())
}
