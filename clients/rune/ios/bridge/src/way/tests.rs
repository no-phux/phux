use std::time::Duration;

use super::*;

const ONE: &[u8] = b"\0\0\0\x02ab";
const TWO: &[u8] = b"\0\0\0\x01c";
const LONG: Duration = Duration::from_secs(5);

#[test]
fn it_needs_saved_trust_and_never_says_secrets() {
    let open = |config: &std::ffi::CStr| unsafe {
        phux_blood_way_pipe(config.as_ptr(), std::ptr::null_mut())
    };
    let bare = c"{\"endpoint\":\"quic://example.org:8788\",\"token\":\"secret\"}";
    assert_eq!(open(bare), -1);
    assert!(!crate::ffi::last_error().contains("secret"));
    let keyless =
        c"{\"endpoint\":\"quic://localhost:8788\",\"key_id\":\"phone\",\"chain_pem\":\"chain\"}";
    assert_eq!(open(keyless), -1);
    assert!(crate::ffi::last_error().contains("device key"));
}

#[tokio::test]
async fn its_first_line_says_why_there_is_no_way_and_no_secret() {
    let broke = WayError::Broke(io::Error::other("secret"));
    for (error, line) in [
        (
            WayError::Refused("secret".into()),
            "refused The server refused the connection.\n",
        ),
        (broke, "lost The connection failed.\n"),
    ] {
        let (mut ours, near) = UnixStream::pair().unwrap();
        run(near, async { Err(error) }).await;
        let mut said = String::new();
        ours.read_to_string(&mut said).await.unwrap();
        assert_eq!(said, line);
    }
}

#[tokio::test]
async fn an_end_that_is_closed_ends_a_dial() {
    let (ours, near) = UnixStream::pair().unwrap();
    drop(ours);
    tokio::time::timeout(LONG, run(near, std::future::pending()))
        .await
        .unwrap();
}

#[tokio::test]
async fn frames_go_both_ways_in_order_and_an_end_goes_along() {
    let (mut ours, near) = UnixStream::pair().unwrap();
    let (far, mut server) = UnixStream::pair().unwrap();
    let talk = async {
        assert_eq!(ours.read_u8().await.unwrap(), b'\n');
        // Cut in the middle of a frame, as a socket may.
        ours.write_all(&ONE[..5]).await.unwrap();
        ours.write_all(&[&ONE[5..], TWO].concat()).await.unwrap();
        let mut got = [0; ONE.len() + TWO.len()];
        server.read_exact(&mut got).await.unwrap();
        assert_eq!(got.as_slice(), [ONE, TWO].concat());
        server.write_all(&[TWO, ONE].concat()).await.unwrap();
        drop(server);
        let mut got = Vec::new();
        ours.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, [TWO, ONE].concat());
    };
    tokio::time::timeout(LONG, async {
        tokio::join!(run(near, async { Ok(Way::unix(far)) }), talk);
    })
    .await
    .unwrap();
}
