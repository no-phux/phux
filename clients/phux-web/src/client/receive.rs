//! Receiving: protocol readiness and applying frames.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReceiveFlow {
    Continue,
    Stop,
}

#[derive(Clone, Copy)]
struct BatchEffects {
    flow: ReceiveFlow,
    render: bool,
    badges: bool,
    bell: bool,
}

pub(super) async fn await_protocol_ready(
    app: &Rc<RefCell<App>>,
    ready: oneshot::Receiver<Result<(), String>>,
    deadline_ms: u32,
) -> Result<(), JsValue> {
    match select(ready, TimeoutFuture::new(deadline_ms)).await {
        Either::Left((Ok(Ok(())), _)) => Ok(()),
        Either::Left((Ok(Err(message)), _)) => Err(JsValue::from_str(&message)),
        Either::Left((Err(_), _)) => {
            Err(JsValue::from_str("connection closed before ATTACH_READY"))
        }
        Either::Right(((), _)) => {
            close_with_transport_error(app, "protocol attach timed out");
            Err(JsValue::from_str("protocol attach timed out"))
        }
    }
}

pub(super) fn ensure_app_live(app: &Rc<RefCell<App>>) -> Result<(), JsValue> {
    if app.borrow().session.is_failed() {
        Err(JsValue::from_str(
            "connection failed while completing protocol readiness",
        ))
    } else {
        Ok(())
    }
}

/// Drive the session with one decoded server frame: ack and repaint as the
/// session asks.
pub(super) fn handle_frame(app: &Rc<RefCell<App>>, frame: FrameKind) -> ReceiveFlow {
    let effects = apply_frame(app, frame);
    session_picker::publish_news(app);
    effects.paint(app);
    effects.flow
}

impl Default for BatchEffects {
    fn default() -> Self {
        Self {
            flow: ReceiveFlow::Continue,
            render: false,
            badges: false,
            bell: false,
        }
    }
}

impl BatchEffects {
    pub(super) fn paint(self, app: &Rc<RefCell<App>>) {
        {
            let app = app.borrow();
            if self.render {
                app.search_stale.set(true);
                app.request_paint();
            }
            if self.badges {
                app.paint_badges();
            }
        }
        // One bell per frame, however many BELs it carries.
        if self.bell {
            ring_bell(app);
        }
    }
}

/// The program rang the bell: announce it with [`BELL_EVENT`], then wash
/// the canvas at most once a second ([`crate::bell::BellGate`]), or, when
/// the page prefers reduced motion, show the unread dot instead.
fn ring_bell(app: &Rc<RefCell<App>>) {
    let canvas = app.borrow().canvas.clone();
    // Dispatched with no borrow held: a listener may call the client.
    dispatch_custom(&canvas, BELL_EVENT, None);
    {
        let app = app.borrow();
        let Ok(now) = monotonic_now_ms() else {
            return;
        };
        let mut gate = app.bell.get();
        let ring = gate.ring(now, prefers_reduced_motion());
        app.bell.set(gate);
        match ring {
            crate::bell::Ring::Wash => app.request_paint(),
            crate::bell::Ring::Dot => {
                if !app.bell_unread.replace(true) {
                    app.paint_badges();
                }
                return;
            }
            crate::bell::Ring::Coalesced => return,
        }
    }
    let weak = Rc::downgrade(app);
    wasm_bindgen_futures::spawn_local(async move {
        TimeoutFuture::new(crate::bell::wash_ms()).await;
        if let Some(app) = weak.upgrade() {
            app.borrow().request_paint();
        }
    });
}

/// Whether the page asks for reduced motion (`prefers-reduced-motion`).
fn prefers_reduced_motion() -> bool {
    prefers("(prefers-reduced-motion: reduce)")
}

/// Whether the media `query` matches the page now.
pub(super) fn prefers(query: &str) -> bool {
    web_sys::window()
        .and_then(|window| window.match_media(query).ok().flatten())
        .is_some_and(|list| list.matches())
}

fn apply_frame(app: &Rc<RefCell<App>>, frame: FrameKind) -> BatchEffects {
    let path_reply = matches!(
        frame,
        FrameKind::PathResults { .. }
            | FrameKind::Attached { .. }
            | FrameKind::ResourceClosed { .. }
    );
    let mut a = app.borrow_mut();
    let old_focus = a.session.focused_pane();
    let outcome = a.session.on_frame(frame);
    if let Some(message) = outcome.fatal {
        web_sys::console::error_1(&JsValue::from_str(&format!(
            "phux-web protocol error: {message}",
        )));
        a.fail(&message);
        return BatchEffects {
            flow: ReceiveFlow::Stop,
            ..BatchEffects::default()
        };
    }
    if !outcome.send.is_empty()
        && let Err(message) = a.send(outcome.send)
    {
        a.fail(&message);
        return BatchEffects {
            flow: ReceiveFlow::Stop,
            ..BatchEffects::default()
        };
    }
    if let Err(message) = a.flush_input() {
        a.fail(&message);
        return BatchEffects {
            flow: ReceiveFlow::Stop,
            ..BatchEffects::default()
        };
    }
    if a.session.is_attach_ready() {
        a.signal_ready();
    }
    if old_focus != a.session.focused_pane() {
        a.focus_changed(old_focus);
    }
    if outcome.panes {
        a.publish_panes();
        super::app::show_view_only(&a.canvas, a.session.view_only());
        session_picker::paint(&a);
    }
    if path_reply {
        path_picker::paint(&a);
    }
    if outcome.approvals {
        approvals::paint(&a);
    }
    BatchEffects {
        flow: ReceiveFlow::Continue,
        render: outcome.render,
        badges: outcome.badges,
        bell: outcome.bell,
    }
}

/// Decode one server frame. A frame carrying a value this build does not
/// define (a newer 1.x server's) reads as `read_undecodable_frame` says: a
/// correlated reply becomes an `ERROR` settling its request, and anything
/// else is skipped (`Ok(None)`) with a console warning. Malformed bytes are
/// a protocol error.
pub(super) fn decode_server_frame(
    app: &Rc<RefCell<App>>,
    framed: &[u8],
) -> Result<Option<FrameKind>, String> {
    if app.borrow().session.is_failed() {
        return Err("web session already failed".to_owned());
    }
    let limits = app.borrow().session.bootstrap_limits();
    let decoded = match limits {
        Some(limits) => FrameKind::decode_with_limits(framed, limits),
        None => FrameKind::decode(framed),
    };
    let decoded = match decoded {
        Ok(decoded) => decoded,
        Err(error) => {
            let fallback = phux_client_core::newer_server::read_undecodable_frame(framed, error)
                .map_err(|error| format!("server sent undecodable frame: {error:?}"))?;
            if fallback.is_none() {
                web_sys::console::warn_1(&JsValue::from_str(
                    "phux-web: skipping a server frame this build cannot read",
                ));
            }
            return Ok(fallback);
        }
    };
    if !decoded.1.is_empty() {
        return Err("server frame contained trailing bytes".to_owned());
    }
    Ok(Some(decoded.0))
}

pub(super) fn close_with_protocol_error(app: &Rc<RefCell<App>>, message: &str) {
    web_sys::console::error_1(&JsValue::from_str(&format!(
        "phux-web protocol error: {message}",
    )));
    let mut app = app.borrow_mut();
    app.fail(message);
}

pub(super) fn close_with_transport_error(app: &Rc<RefCell<App>>, message: &str) {
    if app.borrow().session.is_failed() {
        return;
    }
    web_sys::console::error_1(&JsValue::from_str(&format!(
        "phux-web transport error: {message}"
    )));
    let mut app = app.borrow_mut();
    app.fail(message);
}
