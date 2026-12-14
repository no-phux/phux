//! Browser end-to-end proof that a bearer authenticates WSS without being
//! placed in the WebSocket URL or echoed as the negotiated subprotocol.

use js_sys::{Array, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::WebSocket;

wasm_bindgen_test_configure!(run_in_browser);

#[path = "browser_support/page.rs"]
mod page;
use page::{canvas, wait_for_marker};

const WSS_URL: &str = match option_env!("PHUX_TEST_WSS_URL") {
    Some(url) => url,
    None => "wss://127.0.0.1:47655/",
};
const TOKEN: &str = match option_env!("PHUX_TEST_TOKEN") {
    Some(token) => token,
    None => "00",
};

struct WebSocketCapture;

impl WebSocketCapture {
    fn install() -> Self {
        js_sys::eval(
            r#"
            globalThis.__phuxOriginalWebSocket = globalThis.WebSocket;
            globalThis.__phuxWebSocketCalls = [];
            globalThis.WebSocket = class extends globalThis.__phuxOriginalWebSocket {
              constructor(url, protocols) {
                super(url, protocols);
                globalThis.__phuxWebSocketCalls.push({
                  url: String(url),
                  protocols: Array.from(protocols || []),
                  socket: this,
                });
              }
            };
            "#,
        )
        .expect("install isolated WebSocket capture");
        Self
    }

    fn first_call(&self) -> (String, Vec<String>, WebSocket) {
        let calls = self.calls();
        let call = calls.get(0);
        let url = Reflect::get(&call, &JsValue::from_str("url"))
            .unwrap()
            .as_string()
            .unwrap();
        let protocols: Array = Reflect::get(&call, &JsValue::from_str("protocols"))
            .unwrap()
            .unchecked_into();
        let protocols = protocols
            .iter()
            .filter_map(|value| value.as_string())
            .collect();
        let socket = Reflect::get(&call, &JsValue::from_str("socket"))
            .unwrap()
            .unchecked_into();
        (url, protocols, socket)
    }

    fn calls(&self) -> Array {
        js_sys::eval("globalThis.__phuxWebSocketCalls")
            .expect("read WebSocket capture")
            .unchecked_into()
    }
}

impl Drop for WebSocketCapture {
    fn drop(&mut self) {
        let _ = js_sys::eval(
            r#"
            globalThis.WebSocket = globalThis.__phuxOriginalWebSocket;
            delete globalThis.__phuxOriginalWebSocket;
            delete globalThis.__phuxWebSocketCalls;
            "#,
        );
    }
}

#[wasm_bindgen_test]
async fn a_token_authenticates_wss_without_leaking_it() {
    let capture = WebSocketCapture::install();
    let client =
        phux_web::client::run_with_token(WSS_URL, TOKEN, canvas("authenticated-canvas"), 80, 24)
            .await
            .expect("the bearer authenticates WSS");
    assert!(
        wait_for_marker(&client).await,
        "authenticated WSS never rendered marker"
    );

    let (url, offered, socket) = capture.first_call();
    assert_eq!(
        url, WSS_URL,
        "WSS URL must not be rewritten with credentials"
    );
    assert!(!url.contains(TOKEN), "bearer leaked into WSS URL");
    assert_eq!(
        offered,
        ["phux.v1".to_owned(), format!("phux.bearer.{TOKEN}")],
        "browser offered the authenticated subprotocol carrier"
    );
    assert_eq!(
        socket.protocol(),
        "phux.v1",
        "server echoed a public protocol only"
    );
    assert!(
        !socket.protocol().contains(TOKEN),
        "server echoed the bearer secret"
    );
    drop(client);

    let wrong = format!(
        "{:02x}{}",
        u8::from_str_radix(&TOKEN[..2], 16).unwrap() ^ 0xff,
        &TOKEN[2..]
    );
    assert!(
        phux_web::client::run_with_token(WSS_URL, &wrong, canvas("wrong-token-canvas"), 80, 24)
            .await
            .is_err(),
        "wrong browser token authenticated"
    );
    assert!(
        phux_web::client::run(WSS_URL, canvas("missing-token-canvas"), 80, 24)
            .await
            .is_err(),
        "missing browser token authenticated"
    );
    assert_eq!(
        capture.calls().length(),
        3,
        "every scenario reached the WSS constructor"
    );
}
