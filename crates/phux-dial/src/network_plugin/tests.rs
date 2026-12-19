use super::*;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

fn python(args: &[&str]) -> NetworkPlugin {
    NetworkPlugin {
        path: "/usr/bin/python3".into(),
        args: ["-I", "-S", "-B"]
            .into_iter()
            .chain(args.iter().copied())
            .map(str::to_owned)
            .collect(),
        sha256: None,
    }
}

#[tokio::test]
async fn dead_listener_reports_once_then_parks() -> io::Result<()> {
    let route = python(&[
        "-c",
        r#"import socket
s=socket.socket(fileno=0)
s.setblocking(True)
s.recv(4096)
s.send(b'{"status":"bound","local":"127.0.0.1:8123"}')
s.recv(1)"#,
    ]);
    let listener = Listener::bind(&route, SocketAddr::from(([127, 0, 0, 1], 8123))).await?;
    listener.0.socket.send(b"x").await?;
    let result = tokio::time::timeout(Duration::from_secs(5), listener.accept()).await?;
    // Darwin may report a disconnected datagram socket before wait completes.
    assert!(
        result.is_err(),
        "unexpected accepted connection: {result:?}"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(20), listener.accept())
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn descriptor_round_trip() -> io::Result<()> {
    let route = python(&["../../examples/network/direct.py"]);
    let listener = Listener::bind(&route, SocketAddr::from(([127, 0, 0, 1], 0))).await?;
    for _ in 0..2 {
        let mut client = dial(&route, "127.0.0.1", listener.local_addr().port()).await?;
        let (mut server, peer) = listener.accept().await?;
        assert_eq!(peer, client.local_addr()?);
        assert_eq!(server.local_addr()?, client.peer_addr()?);
        server.write_all(b"ok").await?;
        assert_eq!(client.read_u16().await?, u16::from_be_bytes(*b"ok"));
    }
    Ok(())
}

#[tokio::test]
async fn proxy_receives_original_hostname() -> io::Result<()> {
    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let route = python(&[
        "../../examples/network/connect.py",
        "127.0.0.1",
        &proxy.local_addr()?.port().to_string(),
    ]);
    let serve = async {
        let (mut stream, _) = proxy.accept().await?;
        let expected = b"CONNECT Split.invalid:443 HTTP/1.1\r\nHost: Split.invalid:443\r\n\r\n";
        let mut request = vec![0; expected.len()];
        stream.read_exact(&mut request).await?;
        assert_eq!(request, expected);
        stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nx").await
    };
    let (mut tunnel, ()) = tokio::try_join!(dial(&route, "Split.invalid", 443), serve)?;
    assert_eq!(tunnel.read_u8().await?, b'x');
    Ok(())
}

#[tokio::test]
async fn refusal_crash_and_bad_pin_never_fall_back() {
    let deny = python(&[
        "-c",
        r#"import socket; socket.socket(fileno=0).send(b'{"status":"refused","reason":"blocked"}')"#,
    ]);
    assert!(
        dial(&deny, "localhost", 80)
            .await
            .is_err_and(|e| e.to_string().contains("blocked"))
    );
    let mut crash = python(&["-c", "exit(3)"]);
    assert!(
        dial(&crash, "localhost", 80)
            .await
            .is_err_and(|e| e.to_string().contains("exited"))
    );
    crash.sha256 = Some("0".repeat(64));
    assert!(
        dial(&crash, "localhost", 80)
            .await
            .is_err_and(|e| e.to_string().contains("sha256"))
    );
}

#[tokio::test(start_paused = true)]
async fn timeout_kills_stalled_child() {
    let route = python(&["-c", "import time; time.sleep(60)"]);
    assert!(
        dial(&route, "localhost", 80)
            .await
            .is_err_and(|e| e.kind() == io::ErrorKind::TimedOut)
    );
}
