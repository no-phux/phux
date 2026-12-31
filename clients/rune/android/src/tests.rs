use super::*;

#[test]
fn only_the_native_workspace_reads_a_status_line_before_frames() {
    use std::io::{Read, Write};
    for workspace in [false, true] {
        let (mut phone, mut local) = bridge(if workspace { "\n" } else { "" }).unwrap();
        local.write_all(b"\0\0\0\x01x").unwrap();
        drop(local);
        let mut bytes = Vec::new();
        phone.read_to_end(&mut bytes).unwrap();
        let expected: &[u8] = if workspace {
            b"\n\0\0\0\x01x"
        } else {
            b"\0\0\0\x01x"
        };
        assert_eq!(bytes, expected);
    }
}

#[test]
fn a_computer_that_answers_without_its_phux_is_named_in_the_workspace() {
    use std::io::Read;
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let target = Target::quic(free.local_addr().unwrap().to_string());
    drop(free);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let why = runtime
        .block_on(Way::dial(&target, Duration::from_millis(200)))
        .unwrap_err();
    let mut said = String::new();
    let mut way = no_way(&why, true).unwrap();
    way.read_to_string(&mut said).unwrap();
    assert_eq!(said, "lost The computer answers, but phux does not\n");
    assert!(no_way(&why, false).is_none());
    let silent = WayError::Broke(std::io::ErrorKind::TimedOut.into());
    assert!(no_way(&silent, true).is_none());
}

#[test]
fn a_fresh_key_per_confirmation_and_no_unenrolled_dial() {
    let link = format!(
        "https://phux.sh/connect?url=wss://mini:8787&quic=quic://mini:8788&fp={}&ca=sha256:{}&token={}&enroll={}",
        "ab".repeat(32),
        "cd".repeat(32),
        "ef".repeat(32),
        "12".repeat(32)
    );
    let request = prepare(link.as_bytes()).unwrap();
    let key = Key::read(&request).unwrap();
    assert_eq!(
        request["code"],
        pairing_code(&"12".repeat(32), key.as_ref()).unwrap()
    );
    assert_ne!(
        key.id(),
        Key::read(&prepare(link.as_bytes()).unwrap()).unwrap().id()
    );
    assert!(phone::authenticated(&request).is_none());
    assert!(prepare(link.replace("&ca=", "&missing=").as_bytes()).is_none());
    assert!(prepare(b"phux://connect?enroll=broken").is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn relay_keeps_frame_boundaries_and_closes_with_the_page() {
    use tokio::net::UnixStream;
    let (page, local) = UnixStream::pair().unwrap();
    let (remote, server) = UnixStream::pair().unwrap();
    let mut page = Way::unix(page);
    let mut server = Way::unix(server);
    let exchange = async {
        page.queue(vec![0, 0, 0, 2, 1, 2].into());
        page.queue(vec![0, 0, 0, 1, 3].into());
        page.flush().await.unwrap();
        for _ in 0..2 {
            let frame = server.next().await.unwrap().unwrap();
            server.queue(frame);
            server.flush().await.unwrap();
        }
        assert_eq!(
            &page.next().await.unwrap().unwrap()[..],
            &[0, 0, 0, 2, 1, 2]
        );
        assert_eq!(&page.next().await.unwrap().unwrap()[..], &[0, 0, 0, 1, 3]);
        drop(page);
        assert!(server.next().await.unwrap().is_none());
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(relay(Way::unix(local), Way::unix(remote)), exchange);
    })
    .await
    .unwrap();
}
