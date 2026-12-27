//! The checks between Swift and Rust, called as Swift calls them.
use std::ffi::CString;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::ffi::last_error;

static RELEASED: AtomicUsize = AtomicUsize::new(0);

extern "C" fn sign(_: *mut c_void, _: *const u8, _: usize, _: *mut u8, _: usize) -> isize {
    -1
}

extern "C" fn count(_: *mut c_void) {
    RELEASED.fetch_add(1, Ordering::SeqCst);
}

extern "C" fn ignore(_: *mut c_void) {}

fn create(point: &[u8], release: Release) -> *mut c_void {
    unsafe { phux_rune_ios_identity_create(point.as_ptr(), point.len(), null_mut(), sign, release) }
}

/// What a call that gives a string gave: `None` when it failed.
fn given(pointer: *mut c_char) -> Option<String> {
    (!pointer.is_null()).then(|| unsafe { CString::from_raw(pointer) }.into_string().unwrap())
}

fn configuration(endpoint: &str, more: &str) -> CString {
    CString::new(format!(r#"{{"endpoint":"{endpoint}"{more}}}"#)).unwrap()
}

#[test]
fn a_device_key_is_a_whole_uncompressed_point() {
    let mut point = [7u8; 65];
    point[0] = 4;
    let none =
        unsafe { phux_rune_ios_identity_create(std::ptr::null(), 65, null_mut(), sign, ignore) };
    assert!(none.is_null());
    assert_eq!(last_error(), "The device key is not a P-256 public point.");
    for short in [&point[..0], &point[..64]] {
        assert!(create(short, ignore).is_null(), "{} bytes", short.len());
        assert_eq!(last_error(), "The device key is not a P-256 public point.");
    }
    point[0] = 2;
    assert!(create(&point, ignore).is_null(), "a compressed point");
    assert!(last_error().contains("not an uncompressed"));

    point[0] = 4;
    let before = RELEASED.load(Ordering::SeqCst);
    let identity = create(&point, count);
    let signer = unsafe { optional_signer(identity) }.expect("the key");
    assert_eq!(signer.public_point(), point, "the key keeps its point");
    assert!(
        signer.sign(b"x").is_err(),
        "a refused signature is an error"
    );
    unsafe { phux_rune_ios_identity_destroy(identity) };
    assert_eq!(
        RELEASED.load(Ordering::SeqCst),
        before,
        "a dial still has it"
    );
    drop(signer);
    assert_eq!(RELEASED.load(Ordering::SeqCst), before + 1);
}

#[test]
fn a_phone_without_a_device_key_has_none() {
    assert!(unsafe { optional_signer(null_mut()) }.is_none());
    unsafe { phux_rune_ios_identity_destroy(null_mut()) };
    let ticket = CString::new("ticket").unwrap();
    let config = configuration("quic://host.example:1", "");
    let code = unsafe { phux_rune_ios_pairing_code(ticket.as_ptr(), null_mut()) };
    assert_eq!(given(code), None);
    assert_eq!(last_error(), "The device key is unavailable.");
    let enrolled = unsafe { phux_rune_ios_enroll(config.as_ptr(), ticket.as_ptr(), null_mut()) };
    assert_eq!(given(enrolled), None);
}

#[test]
fn a_configuration_that_cannot_connect_is_not_called_valid() {
    let valid = Some(r#"{"valid":true}"#.to_owned());
    let check = |config: &CString| {
        given(unsafe { phux_rune_ios_identity_validate(config.as_ptr(), null_mut()) })
    };
    assert_eq!(check(&configuration("ws://127.0.0.1:1", "")), valid);
    assert_eq!(check(&configuration("wss://host.example:1", "")), None);
    assert!(
        last_error().contains("pairing certificate pin and token"),
        "{}",
        last_error()
    );
    assert_eq!(check(&CString::new("{}").unwrap()), None);
    assert_eq!(last_error(), "Invalid native host configuration.");

    let enroll =
        |config: &CString| given(unsafe { phux_rune_ios_enrollment_validate(config.as_ptr()) });
    assert_eq!(enroll(&configuration("ws://127.0.0.1:1", "")), None);
    assert!(last_error().contains("quic://"), "{}", last_error());
}

#[test]
fn an_error_never_names_the_ticket_or_the_token() {
    let error = "refused SECRET-T by SECRET-K".to_owned();
    assert_eq!(
        redact(error.clone(), "SECRET-T", Some("SECRET-K")),
        "refused [redacted] by [redacted]"
    );
    assert_eq!(redact(error.clone(), "", None), error);

    let config = CString::new(r#"{"endpoint":"ws://127.0.0.1:1","SECRET-K":1}"#).unwrap();
    let refused = unsafe { phux_rune_ios_identity_validate(config.as_ptr(), null_mut()) };
    assert_eq!(given(refused), None);
    assert!(!last_error().contains("SECRET-K"));
}

#[test]
fn a_string_from_swift_is_there_and_bounded_and_text() {
    assert_eq!(
        unsafe { text(std::ptr::null()) },
        Err("Missing native string.".to_owned())
    );
    let most = CString::new("a".repeat(1024 * 1024)).unwrap();
    assert!(unsafe { text(most.as_ptr()) }.is_ok());
    let more = CString::new("a".repeat(1024 * 1024 + 1)).unwrap();
    assert!(unsafe { text(more.as_ptr()) }.is_err());
    let bytes = CString::new([0xff]).unwrap();
    assert!(unsafe { text(bytes.as_ptr()) }.is_err());
}
