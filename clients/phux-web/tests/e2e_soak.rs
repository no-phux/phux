//! The release soak's browser participant (`release_soak --with-browser`,
//! `crates/phux-server/examples/release_soak/participant.rs`). The harness
//! builds it with the soak server's routes compiled in, and it connects the
//! way the shipped page does: WebTransport, then the WebSocket. The harness
//! makes one of the two dead, so the run proves the other: WebTransport with
//! the soak's bearer, or (`--loopback-posture`) plaintext `ws://`. It holds
//! that one connection for the whole run and prints a `phux-soak` JSON line
//! every second: the newest `SQ<12 digits>.` token on screen and when it
//! last grew. The harness judges those lines, measures Chrome's memory, and
//! stops Chrome at the end. A dropped connection fails it, as it fails a
//! wire client.
//!
//! Without `PHUX_TEST_SOAK_WS_URL` at build time it returns at once, so it
//! never runs in the browser suites.

use std::time::Duration;

use gloo_timers::future::sleep;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[path = "browser_support/page.rs"]
mod page;

const WS_URL: Option<&str> = option_env!("PHUX_TEST_SOAK_WS_URL");
/// The WebTransport session URL, `?token=<hex>` when it needs the bearer.
const WT_URL: &str = match option_env!("PHUX_TEST_SOAK_WT_URL") {
    Some(url) => url,
    None => "",
};

#[wasm_bindgen_test]
async fn follows_the_soak_producer() {
    let Some(ws) = WS_URL else {
        return;
    };
    let canvas = page::canvas("soak");
    let client = phux_web::client::run_with_fallback(WT_URL, ws, canvas.clone(), 200, 60)
        .await
        .expect("attach to the soak server");
    let performance = web_sys::window().unwrap().performance().unwrap();
    let started = performance.now();
    let (mut high, mut advanced_ms) = (0, 0.0);
    loop {
        let state = canvas.get_attribute(phux_web::client::CONNECTION_ATTRIBUTE);
        assert_eq!(
            state.as_deref(),
            Some("connected"),
            "the soak connection dropped: {:?}",
            canvas.get_attribute(phux_web::client::ERROR_ATTRIBUTE)
        );
        let elapsed_ms = performance.now() - started;
        let seen = client
            .rows_text()
            .iter()
            .map(|row| newest_token(row))
            .max()
            .unwrap_or(0);
        if seen > high {
            advanced_ms = elapsed_ms;
        }
        high = seen;
        let line = format!(
            r#"phux-soak {{"elapsed_ms":{elapsed_ms:.0},"high":{high},"advanced_ms":{advanced_ms:.0}}}"#
        );
        web_sys::console::log_1(&JsValue::from_str(&line));
        sleep(Duration::from_secs(1)).await;
    }
}

/// The largest `SQ<12 digits>.` token in `text`, or 0.
fn newest_token(text: &str) -> u64 {
    text.match_indices("SQ")
        .filter_map(|(at, _)| {
            let digits = text.get(at + 2..at + 15)?.strip_suffix('.')?;
            if !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.parse().ok()
        })
        .max()
        .unwrap_or(0)
}
