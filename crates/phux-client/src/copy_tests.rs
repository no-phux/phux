use super::*;

#[test]
fn sha256_hex_is_lowercase() {
    let mut digest = [0u8; 32];
    digest[0] = 0x0a;
    digest[31] = 0xff;
    let hex = sha256_hex(&digest);
    assert!(hex.starts_with("0a"));
    assert!(hex.ends_with("ff"));
    assert_eq!(hex.len(), 64);
}
