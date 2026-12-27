//! `operation.result_json` rows, read back when a client retries an
//! operation. See `phux_frozen` for what a check proves.

/// What a mail send stored.
#[test]
fn mail() {
    phux_frozen::json::<phux_work::Mail>("mail").check();
}
