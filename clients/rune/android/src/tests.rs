use super::*;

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
