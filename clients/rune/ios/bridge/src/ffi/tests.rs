use super::*;

fn take(pointer: *mut c_char) -> serde_json::Value {
    assert!(!pointer.is_null(), "{}", last_error());
    // SAFETY: read a bridge result before returning it once to its owner.
    let result = unsafe { serde_json::from_slice(CStr::from_ptr(pointer).to_bytes()) };
    unsafe { phux_rune_ios_free(pointer) };
    result.unwrap()
}

#[test]
fn imported_invites_need_enrollment_before_connecting() {
    let ticket = "12".repeat(32);
    let token = "ef".repeat(32);
    let ca = "cd".repeat(32);
    let pin = "ab".repeat(32);
    for query in [
        format!("quic=quic://mini.example:8788&fp={pin}"),
        format!("iroh=iroh://{pin}"),
    ] {
        let link = CString::new(format!(
            "https://phux.sh/connect?{query}&name=Mini&ca=sha256:{ca}#token={token}&enroll={ticket}"
        ))
        .unwrap();
        let imported = take(unsafe { phux_rune_ios_pairing_import(link.as_ptr()) });
        assert_eq!(imported["ticket"], ticket);
        assert_eq!(imported["name"], "Mini");
        let config = CString::new(imported["configuration"].to_string()).unwrap();
        assert!(!config.to_str().unwrap().contains(&ticket));
        assert!(unsafe { phux_rune_ios_validate(config.as_ptr()) }.is_null());
        assert_eq!(
            take(phux_rune_ios_error()),
            json!({"error":"Enroll this phone before connecting to a remote host."})
        );
    }
}

#[test]
fn validate_accepts_native_metadata_and_redacts_unknown_fields() {
    let valid = c"{\"endpoint\":\"ws://localhost\",\"app\":\"Phux\",\"device\":\"iPhone\",\"session\":\"work\",\"resume\":true}";
    assert_eq!(
        take(unsafe { phux_rune_ios_validate(valid.as_ptr()) }),
        json!({"valid": true})
    );
    let invalid = c"{\"endpoint\":\"ws://localhost\",\"secret\":true}";
    assert!(unsafe { phux_rune_ios_validate(invalid.as_ptr()) }.is_null());
    assert_eq!(
        take(phux_rune_ios_error()),
        json!({"error":"Invalid native host configuration."})
    );
}
