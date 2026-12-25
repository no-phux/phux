//! Establishing a connection: WebSocket, hosted, and the redial loop.

use super::*;

const CONNECT_DEADLINE_MS: u32 = 10_000;

const PHUX_WS_PROTOCOL: &str = "phux.v1";
const PHUX_WS_BEARER_PREFIX: &str = "phux.bearer.";

struct AttemptDeadline {
    end_ms: f64,
}

/// A transport an establishment owns until the app takes it; dropped while
/// still armed (a failed or cancelled attempt), it closes.
pub(super) struct Attempt<T> {
    transport: Option<T>,
    close: fn(&T),
}

pub(super) struct AppEstablishment {
    app: Option<Rc<RefCell<App>>>,
}

pub(super) struct ReconnectConfig {
    pub(super) ws_url: String,
    /// The bearer offered on each redial, for a token-authenticated `wss://`.
    pub(super) token: Option<String>,
    /// The session each redial attaches again (`?session=`, or the last
    /// one switched to); `None` is Intake or the most recent.
    pub(super) session: Option<crate::session::SessionPin>,
    pub(super) canvas: HtmlCanvasElement,
    pub(super) cols: u16,
    pub(super) rows: u16,
    pub(super) input_delivery: Rc<RefCell<crate::session::input_delivery::InputDelivery>>,
    pub(super) live: LiveClient,
}

/// The client currently serving a self-reconnecting connection, from
/// [`Client::enable_auto_reconnect`]. Each redial swaps in a fresh client; a
/// resize while the transport is down is kept for the next attach.
#[derive(Clone, Default)]
pub struct LiveClient(Rc<RefCell<LiveSlot>>);

#[derive(Default)]
struct LiveSlot {
    app: std::rc::Weak<RefCell<App>>,
    pending_size: Option<(u16, u16)>,
}

impl LiveClient {
    /// Follow `app`, applying a resize that arrived while it was dialing.
    pub(super) fn serve(&self, app: &Rc<RefCell<App>>) {
        let pending = {
            let mut slot = self.0.borrow_mut();
            slot.app = Rc::downgrade(app);
            slot.pending_size.take()
        };
        if let Some((cols, rows)) = pending {
            self.resize(cols, rows);
        }
    }

    /// Resize the attached terminal, or the next one a redial attaches.
    pub fn resize(&self, cols: u16, rows: u16) {
        let app = self.0.borrow().app.upgrade();
        match app.filter(|app| !app.borrow().session.is_failed()) {
            Some(app) => super::handle::resize_app(&app, cols, rows),
            None => self.0.borrow_mut().pending_size = Some((cols, rows)),
        }
    }
}

/// Redial delay after `attempt` failures in a row: 0.5 s doubling to a 15 s
/// cap, up to a quarter early by `jitter` (0..1) so pages don't redial in step.
#[must_use]
pub fn backoff_ms(attempt: u32, jitter: f64) -> u32 {
    let base = 500u32.saturating_mul(1 << attempt.min(5)).min(15_000);
    base - (f64::from(base / 4) * jitter.clamp(0.0, 1.0)) as u32
}

/// Wait `ms`, or less: the page coming back online or to a visible tab
/// redials now.
async fn redial_pause(ms: u32) {
    let (tx, rx) = oneshot::channel::<()>();
    let tx = RefCell::new(Some(tx));
    let wake = Closure::<dyn FnMut()>::new(move || {
        let visible = web_sys::window()
            .and_then(|window| window.document())
            .is_none_or(|document| !document.hidden());
        if let Some(tx) = tx.borrow_mut().take_if(|_| visible) {
            let _ = tx.send(());
        }
    });
    let window = web_sys::window();
    let targets = [
        window
            .clone()
            .map(|window| (web_sys::EventTarget::from(window), "online")),
        window
            .and_then(|window| window.document())
            .map(|document| (document.into(), "visibilitychange")),
    ];
    for (target, kind) in targets.iter().flatten() {
        let _ = target.add_event_listener_with_callback(kind, wake.as_ref().unchecked_ref());
    }
    let _ = select(TimeoutFuture::new(ms), rx).await;
    for (target, kind) in targets.iter().flatten() {
        let _ = target.remove_event_listener_with_callback(kind, wake.as_ref().unchecked_ref());
    }
}

impl<T> Attempt<T> {
    pub(super) fn get(&self) -> &T {
        self.transport
            .as_ref()
            .expect("transport attempt is still armed")
    }

    fn transfer_to_app(&mut self) {
        self.transport.take();
    }
}

impl Attempt<WebSocket> {
    pub(super) fn websocket(socket: WebSocket) -> Self {
        Self {
            transport: Some(socket),
            close: |socket| drop(socket.close()),
        }
    }
}

impl<T> Drop for Attempt<T> {
    fn drop(&mut self) {
        if let Some(transport) = self.transport.take() {
            (self.close)(&transport);
        }
    }
}

impl AppEstablishment {
    pub(super) fn new(app: Rc<RefCell<App>>) -> Self {
        Self { app: Some(app) }
    }

    fn app(&self) -> &Rc<RefCell<App>> {
        self.app.as_ref().expect("App establishment is still armed")
    }

    pub(super) fn complete(mut self) -> Client {
        Client {
            app: self.app.take().expect("App establishment is still armed"),
        }
    }
}

impl Drop for AppEstablishment {
    fn drop(&mut self) {
        if let Some(app) = self.app.take() {
            app.borrow_mut().dispose();
        }
    }
}

impl AttemptDeadline {
    pub(super) fn new() -> Result<Self, JsValue> {
        let now = monotonic_now_ms()?;
        Ok(Self {
            end_ms: now + f64::from(CONNECT_DEADLINE_MS),
        })
    }

    fn remaining_ms(&self) -> u32 {
        let remaining = monotonic_now_ms()
            .map(|now| (self.end_ms - now).ceil())
            .unwrap_or(0.0);
        remaining.clamp(0.0, f64::from(CONNECT_DEADLINE_MS)) as u32
    }
}

pub(super) fn monotonic_now_ms() -> Result<f64, JsValue> {
    web_sys::window()
        .and_then(|window| window.performance())
        .map(|performance| performance.now())
        .ok_or_else(|| JsValue::from_str("monotonic browser clock unavailable"))
}

async fn load_vt() -> Result<Rc<Vt>, JsValue> {
    match select(
        Box::pin(async {
            crate::fonts::load().await?;
            Vt::load().await
        }),
        Box::pin(TimeoutFuture::new(CONNECT_DEADLINE_MS)),
    )
    .await
    {
        Either::Left((result, _)) => result,
        Either::Right(((), _)) => Err(JsValue::from_str("terminal engine load timed out")),
    }
}

/// Connect to a phux server over WebSocket and render the attached terminal
/// into the given canvas, routing keyboard input back. Resolves only after the
/// aggregate attach reaches READY; handlers then run for the connection's lifetime.
pub async fn run(
    ws_url: &str,
    canvas: HtmlCanvasElement,
    cols: u16,
    rows: u16,
) -> Result<Client, JsValue> {
    run_session(ws_url, None, None, canvas, cols, rows).await
}

/// [`run`] for a token-authenticated `wss://` listener: the hex bearer
/// `token` rides `Sec-WebSocket-Protocol` (the browser API cannot set
/// headers), never the URL. A malformed token fails before any dial.
pub async fn run_with_token(
    ws_url: &str,
    token: &str,
    canvas: HtmlCanvasElement,
    cols: u16,
    rows: u16,
) -> Result<Client, JsValue> {
    run_session(ws_url, Some(token), None, canvas, cols, rows).await
}

/// [`run`], or [`run_with_token`] with a bearer, attaching the session with
/// the name or key `session` instead of Intake or the most recent one. A
/// server without that session fails it with a message starting
/// [`crate::session::MISSING_SESSION`]; nothing is created.
pub async fn run_session(
    ws_url: &str,
    token: Option<&str>,
    session: Option<&str>,
    canvas: HtmlCanvasElement,
    cols: u16,
    rows: u16,
) -> Result<Client, JsValue> {
    let pin = session.map(|session| crate::session::SessionPin::Url(session.to_owned()));
    run_pinned(ws_url, token, pin, canvas, cols, rows).await
}

/// [`run_session`] saying how firmly to ask: a redial after a switch asks
/// for the switched session softly.
async fn run_pinned(
    ws_url: &str,
    token: Option<&str>,
    session: Option<crate::session::SessionPin>,
    canvas: HtmlCanvasElement,
    cols: u16,
    rows: u16,
) -> Result<Client, JsValue> {
    if token.is_some_and(|token| !valid_bearer(token)) {
        return Err(JsValue::from_str("the bearer token must be non-empty hex"));
    }
    let vt = load_vt().await?;
    let direct = WsMode::Direct {
        synthesized_only: false,
        session,
    };
    run_websocket(ws_url, token, canvas, cols, rows, direct, &vt).await
}

/// How a WebSocket connection starts: the plain wire, or the hosted
/// live-demo preamble whose lifecycle events go to a callback.
enum WsMode {
    Direct {
        synthesized_only: bool,
        session: Option<crate::session::SessionPin>,
    },
    Hosted(js_sys::Function),
}

/// Connect over WebSocket for the hosted live-demo Worker.
///
/// The first message must be the text `phux.session.v1` envelope. HELLO waits
/// until that preamble arrives; later binary messages are the phux wire.
pub async fn run_hosted(
    ws_url: &str,
    canvas: HtmlCanvasElement,
    cols: u16,
    rows: u16,
    callback: js_sys::Function,
) -> Result<Client, JsValue> {
    let vt = load_vt().await?;
    let hosted = WsMode::Hosted(callback);
    run_websocket(ws_url, None, canvas, cols, rows, hosted, &vt).await
}

/// Connect over WebSocket while explicitly advertising synthesized
/// compatibility profiles only.
pub async fn run_synthesized_compat(
    ws_url: &str,
    canvas: HtmlCanvasElement,
    cols: u16,
    rows: u16,
) -> Result<Client, JsValue> {
    let vt = load_vt().await?;
    let compat = WsMode::Direct {
        synthesized_only: true,
        session: None,
    };
    run_websocket(ws_url, None, canvas, cols, rows, compat, &vt).await
}

async fn run_websocket(
    ws_url: &str,
    bearer_hex: Option<&str>,
    canvas: HtmlCanvasElement,
    cols: u16,
    rows: u16,
    mode: WsMode,
    vt: &Rc<Vt>,
) -> Result<Client, JsValue> {
    let deadline = AttemptDeadline::new()?;
    let ws = websocket(ws_url, bearer_hex)?;
    let mut attempt = Attempt::websocket(ws);
    attempt.get().set_binary_type(BinaryType::Arraybuffer);

    let app_socket = attempt.get().clone();
    let tx = WireTx::new(app_socket.clone());
    let synthesized_only = matches!(
        mode,
        WsMode::Direct {
            synthesized_only: true,
            ..
        }
    );
    let (app, ready) = build_app(vt, tx, canvas, cols, rows, synthesized_only)?;
    if let WsMode::Direct { session, .. } = &mode {
        app.borrow_mut().session.pin_session(session.clone());
    }
    let app_attempt = AppEstablishment::new(Rc::clone(&app));
    attempt.transfer_to_app();

    match mode {
        WsMode::Direct { .. } => install_websocket_handlers(&app, &app_socket),
        WsMode::Hosted(callback) => install_hosted_websocket_handlers(&app, &app_socket, callback),
    }
    complete_establishment(app_attempt, ready, &deadline).await
}

/// Wait for the aggregate ATTACH_READY, then bind input, the path picker,
/// and the cursor blink.
async fn complete_establishment(
    establishment: AppEstablishment,
    ready: oneshot::Receiver<Result<(), String>>,
    deadline: &AttemptDeadline,
) -> Result<Client, JsValue> {
    let app = establishment.app();
    await_protocol_ready(app, ready, deadline.remaining_ms()).await?;
    ensure_app_live(app)?;
    install_input(app)?;
    path_picker::install(app)?;
    session_picker::install(app)?;
    install_cursor_blink(app)?;
    Ok(establishment.complete())
}

pub(super) fn spawn_reconnect(mut config: ReconnectConfig) {
    wasm_bindgen_futures::spawn_local(async move {
        TimeoutFuture::new(250).await;
        let mut failures = 0;
        loop {
            if let Some((cols, rows)) = config.live.0.borrow_mut().pending_size.take() {
                (config.cols, config.rows) = (cols.max(1), rows.max(1));
            }
            for (delivery_id, report) in config.input_delivery.borrow_mut().expire_disconnected() {
                super::app::publish_input_report(&config.canvas, delivery_id, &report);
            }
            let attempt = run_pinned(
                &config.ws_url,
                config.token.as_deref(),
                config.session.clone(),
                config.canvas.clone(),
                config.cols,
                config.rows,
            )
            .await;
            match attempt {
                Ok(client) => {
                    {
                        let mut app = client.app.borrow_mut();
                        app.session
                            .adopt_input_delivery(Rc::clone(&config.input_delivery));
                        if let Err(message) = app.flush_input() {
                            app.session.fail_protocol(&message);
                            app.dispose();
                            continue;
                        }
                        app.request_paint();
                    }
                    client.supervise(&config.ws_url, config.token.as_deref(), config.live);
                    return;
                }
                Err(error) => {
                    let refused = |m: &String| is_version_refusal(m) || is_missing_session(m);
                    if let Some(message) = error.as_string().filter(refused) {
                        for (delivery_id, report) in
                            config.input_delivery.borrow_mut().stop_reconnecting()
                        {
                            super::app::publish_input_report(&config.canvas, delivery_id, &report);
                        }
                        mark_incompatible(&config.canvas, &message);
                        return;
                    }
                    redial_pause(backoff_ms(failures, js_sys::Math::random())).await;
                    failures += 1;
                }
            }
        }
    });
}

/// Stop where no redial can help and say why: the canvas is marked
/// `incompatible` with the reason in [`ERROR_ATTRIBUTE`], shown beside it,
/// and the console carries it too.
pub(super) fn mark_incompatible(canvas: &HtmlCanvasElement, message: &str) {
    web_sys::console::error_1(&JsValue::from_str(&format!("phux-web: {message}")));
    let _ = canvas.set_attribute(CONNECTION_ATTRIBUTE, "incompatible");
    let _ = canvas.set_attribute(ERROR_ATTRIBUTE, message);
    let _ = canvas.set_attribute("title", message);
    super::app::show_input_notice(canvas, message);
}

pub(super) fn websocket(ws_url: &str, bearer_hex: Option<&str>) -> Result<WebSocket, JsValue> {
    let Some(token) = bearer_hex else {
        return WebSocket::new(ws_url);
    };
    let protocols = js_sys::Array::new();
    for protocol in authenticated_websocket_protocols(token) {
        protocols.push(&JsValue::from_str(&protocol));
    }
    WebSocket::new_with_str_sequence(ws_url, protocols.as_ref())
        .map_err(|_| JsValue::from_str("authenticated WebSocket initialization failed"))
}

pub(super) fn authenticated_websocket_protocols(token: &str) -> [String; 2] {
    [
        PHUX_WS_PROTOCOL.to_owned(),
        format!("{PHUX_WS_BEARER_PREFIX}{token}"),
    ]
}

/// Whether `token` is a bearer the client may offer: non-empty, even-length
/// hex, so it cannot smuggle anything into the subprotocol header.
pub(super) fn valid_bearer(token: &str) -> bool {
    !token.is_empty()
        && token.len().is_multiple_of(2)
        && token.bytes().all(|b| b.is_ascii_hexdigit())
}
