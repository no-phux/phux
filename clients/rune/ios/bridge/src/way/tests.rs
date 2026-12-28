use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

const ONE: &[u8] = b"\0\0\0\x02ab";
const TWO: &[u8] = b"\0\0\0\x01c";

#[test]
fn open_requires_saved_trust_and_never_reports_secrets() {
    let config = c"{\"endpoint\":\"quic://example.org:8788\",\"token\":\"secret\"}";
    assert!(unsafe { phux_blood_way_open(config.as_ptr(), ptr::null_mut()) }.is_null());
    assert!(!crate::ffi::last_error().contains("secret"));
    let paired =
        c"{\"endpoint\":\"quic://localhost:8788\",\"key_id\":\"phone\",\"chain_pem\":\"chain\"}";
    assert!(unsafe { phux_blood_way_open(paired.as_ptr(), ptr::null_mut()) }.is_null());
    assert!(crate::ffi::last_error().contains("device key"));
    let config = c"{\"endpoint\":\"quic://localhost:8788\"}";
    let handle = unsafe { phux_blood_way_open(config.as_ptr(), ptr::null_mut()) };
    assert!(!handle.is_null());
    unsafe { phux_blood_way_close(handle) };
}

#[test]
fn only_whole_frames_fit_and_both_limits_apply() {
    let (phone, mut worker) = channels();
    let handle = Box::into_raw(Box::new(phone)).cast();
    let send = |bytes: &[u8]| unsafe { phux_blood_way_send(handle, bytes.as_ptr(), bytes.len()) };
    assert_eq!(send(&ONE[..5]), -1);
    assert_eq!(send(&[ONE, TWO].concat()), -1);
    assert_eq!(send(&[0; 4]), -1);
    assert_eq!(worker.outgoing.capacity(), FRAMES);
    let budget = unsafe { &*handle.cast::<Phone>() }.budget.clone();
    let permit = budget.try_acquire_many_owned(BYTES as u32).unwrap();
    assert_eq!(send(ONE), 0);
    drop(permit);
    for _ in 0..FRAMES {
        assert_eq!(send(ONE), 1);
    }
    assert_eq!(send(TWO), 0);
    assert_eq!(worker.outgoing.try_recv().unwrap().bytes.as_ref(), ONE);
    assert_eq!(send(TWO), 1);
    drop(worker);
    assert_eq!(send(ONE), -1);
    unsafe { phux_blood_way_close(handle) };
}

#[tokio::test]
async fn poll_distinguishes_permanent_failures_and_redacts_details() {
    for (error, code, reason) in [
        (WayError::Refused("secret".into()), -3, "refused"),
        (WayError::Nonsense("secret".into()), -3, "invalid frame"),
        (
            WayError::Broke(std::io::Error::other("secret")),
            -1,
            "failed",
        ),
    ] {
        let (phone, worker) = channels();
        let handle = Box::into_raw(Box::new(phone)).cast();
        worker.run(async { Err(error) }).await;
        let mut data = ptr::null();
        assert_eq!(unsafe { phux_blood_way_poll(handle, &mut data) }, code);
        let message = crate::ffi::last_error();
        assert!(message.contains(reason));
        assert!(!message.contains("secret"));
        assert!(data.is_null());
        unsafe { phux_blood_way_close(handle) };
    }
}

#[tokio::test]
async fn close_cancels_pending_dial() {
    let (phone, worker) = channels();
    drop(phone);
    tokio::time::timeout(Duration::from_secs(1), worker.run(std::future::pending()))
        .await
        .unwrap();
}

#[tokio::test]
async fn transport_preserves_prefix_order_and_eof() {
    let (phone, worker) = channels();
    let handle = Box::into_raw(Box::new(phone)).cast();
    let (socket, mut peer) = UnixStream::pair().unwrap();
    let mut data = ptr::null();
    unsafe {
        assert_eq!(phux_blood_way_poll(handle, &mut data), 0);
        assert_eq!(phux_blood_way_send(handle, ONE.as_ptr(), ONE.len()), 1);
    }
    let exchange = async {
        let mut got = [0; ONE.len()];
        peer.read_exact(&mut got).await.unwrap();
        assert_eq!(got, ONE);
        peer.write_all(&TWO[..2]).await.unwrap();
        peer.write_all(&[&TWO[2..], ONE].concat()).await.unwrap();
        peer.shutdown().await.unwrap();
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(worker.run(async { Ok(Way::unix(socket)) }), exchange);
    })
    .await
    .unwrap();
    unsafe {
        assert_eq!(phux_blood_way_poll(handle, &mut data), -2);
        for frame in [TWO, ONE] {
            assert_eq!(phux_blood_way_poll(handle, &mut data), frame.len() as isize);
            assert_eq!(std::slice::from_raw_parts(data, frame.len()), frame);
        }
        assert_eq!(phux_blood_way_poll(handle, &mut data), -1);
        assert!(data.is_null());
        phux_blood_way_close(handle);
    }
}
