//! Outbound transports and the DOM bindings a connection owns.

use super::*;

pub(super) const MAX_OUTBOUND_BYTES: usize = 1024 * 1024;

/// The send half of the connection's WebSocket: one binary message per frame.
pub(super) struct WireTx {
    socket: WebSocket,
}

type EventCallback = Closure<dyn FnMut(web_sys::Event)>;

/// A socket's four handlers, kept alive until the socket lets go of them.
pub(super) struct WebSocketBindings {
    pub(super) socket: WebSocket,
    pub(super) _handlers: WebSocketHandlers,
}

/// `onopen`, `onmessage`, `onerror`, and `onclose`.
pub(super) type WebSocketHandlers = (
    Closure<dyn FnMut()>,
    Closure<dyn FnMut(MessageEvent)>,
    EventCallback,
    EventCallback,
);

/// The input surface and every listener it and the canvas carry.
pub(super) struct InputBinding {
    pub(super) surface: HtmlTextAreaElement,
    pub(super) listeners: Listeners,
}

/// DOM event listeners removed together.
#[derive(Default)]
pub(super) struct Listeners(Vec<Listener>);

struct Listener {
    target: web_sys::EventTarget,
    kind: &'static str,
    callback: Closure<dyn FnMut(web_sys::Event)>,
}

/// The one animation-frame callback that paints, and its pending request.
pub(super) struct FrameBinding {
    pub(super) window: web_sys::Window,
    pub(super) callback: Closure<dyn FnMut()>,
    pub(super) pending: Cell<Option<i32>>,
}

pub(super) struct BlinkBinding {
    pub(super) window: web_sys::Window,
    pub(super) interval: i32,
    pub(super) _callback: Closure<dyn FnMut()>,
}

impl WireTx {
    pub(super) const fn new(socket: WebSocket) -> Self {
        Self { socket }
    }

    pub(super) fn preflight_input(&self, frame: &[u8]) -> Result<(), String> {
        if self.socket.ready_state() != WebSocket::OPEN {
            return Err("WebSocket is not open".to_owned());
        }
        let queued = self.socket.buffered_amount() as usize;
        if queued.saturating_add(frame.len()) > MAX_OUTBOUND_BYTES {
            return Err("WebSocket outbound byte budget exceeded".to_owned());
        }
        Ok(())
    }

    /// `false` means no socket handoff happened; the failing frame itself is
    /// therefore safe to roll back, unlike a throwing send.
    pub(super) fn handoff_input(&self, frame: &[u8]) -> Result<(), (String, bool)> {
        self.preflight_input(frame)
            .map_err(|message| (message, false))?;
        self.socket
            .send_with_u8_array(frame)
            .map_err(|_| ("WebSocket send failed".to_owned(), true))
    }

    pub(super) fn send(&self, frame: &[u8]) -> Result<(), String> {
        self.preflight_input(frame)?;
        self.socket
            .send_with_u8_array(frame)
            .map_err(|_| "WebSocket send failed".to_owned())
    }

    pub(super) fn close(&self) {
        let _ = self.socket.close();
    }
}

impl AppBindings {
    /// Drop every binding, in field order.
    pub(super) fn dispose(&mut self) {
        *self = Self::default();
    }
}

impl Drop for WebSocketBindings {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onerror(None);
        self.socket.set_onclose(None);
    }
}

impl Drop for InputBinding {
    fn drop(&mut self) {
        // Unlisten first: removing a focused surface can fire its blur.
        drop(std::mem::take(&mut self.listeners));
        self.surface.remove();
    }
}

impl Listeners {
    pub(super) fn listen(
        &mut self,
        target: &web_sys::EventTarget,
        kind: &'static str,
        handler: impl FnMut(web_sys::Event) + 'static,
    ) -> Result<(), JsValue> {
        let callback = Closure::<dyn FnMut(web_sys::Event)>::new(handler);
        target.add_event_listener_with_callback(kind, callback.as_ref().unchecked_ref())?;
        self.0.push(Listener {
            target: target.clone(),
            kind,
            callback,
        });
        Ok(())
    }
}

impl Drop for Listeners {
    fn drop(&mut self) {
        for listener in &self.0 {
            let _ = listener.target.remove_event_listener_with_callback(
                listener.kind,
                listener.callback.as_ref().unchecked_ref(),
            );
        }
    }
}

impl FrameBinding {
    pub(super) fn request(&self) {
        if self.pending.get().is_some() {
            return;
        }
        if let Ok(id) = self
            .window
            .request_animation_frame(self.callback.as_ref().unchecked_ref())
        {
            self.pending.set(Some(id));
        }
    }
}

impl Drop for FrameBinding {
    fn drop(&mut self) {
        if let Some(id) = self.pending.take() {
            let _ = self.window.cancel_animation_frame(id);
        }
    }
}

impl Drop for BlinkBinding {
    fn drop(&mut self) {
        self.window.clear_interval_with_handle(self.interval);
    }
}
