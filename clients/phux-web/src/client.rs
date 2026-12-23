//! Browser glue: the transport, `<canvas>`, and input driving a
//! [`Connection`](crate::Connection); the protocol logic is [`crate::session`].
//! The WebSocket ([`run`], or [`run_with_token`] for a bearer) carries one
//! frame per message.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
#[cfg(test)]
use std::rc::Weak;

use crate::vt::{Grid, Vt};
use futures_channel::oneshot;
use futures_util::future::{Either, select};
use gloo_timers::future::TimeoutFuture;
use phux_protocol::BootstrapProfile;
use phux_protocol::input::InputEvent;
use phux_protocol::input::focus::FocusEvent;
use phux_protocol::input::key::{KeyEvent, ModSet};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_protocol::wire::frame::FrameKind;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    BinaryType, CanvasRenderingContext2d, ClipboardEvent, CompositionEvent, HtmlCanvasElement,
    HtmlTextAreaElement, KeyboardEvent, MessageEvent, WebSocket,
};

use crate::input::WheelAction;
use crate::search::{Search, find_matches, reveal_row};
use crate::selection::{Selection, cell_at};
use crate::session::{is_missing_session, is_version_refusal};
use crate::touch::{TouchGesture, TouchMode, TouchStep};
use crate::{Mark, Metrics, Overlay, render, render_cursor_row};

mod app;
mod approvals;
mod badges;
mod connect;
mod documents;
mod find;
mod gestures;
mod handle;
mod handlers;
mod keyboard;
mod paint;
mod path_picker;
mod pointer;
mod receive;
mod session_picker;
mod transport;

use app::*;
pub use badges::{ANNOUNCE_ID, BELL_DOT_CLASS, agent_of, announcement, ladder, mark};
pub use connect::*;
pub use documents::DOCUMENTS_CONTAINER_ID;
use gestures::*;
use handlers::*;
use keyboard::*;
use pointer::*;
use receive::*;
use transport::*;

#[cfg(test)]
thread_local! {
    static RETAINED_APP_FOR_TEST: RefCell<Option<Weak<RefCell<App>>>> = const {
        RefCell::new(None)
    };
}

/// Canvas attribute naming the connection state: `connected` once attached,
/// `disconnected` after the transport or protocol fails (while it redials),
/// `incompatible` when no redial can help (the server is on another protocol
/// major, the link ended, or the `?session=` asked for is missing).
pub const CONNECTION_ATTRIBUTE: &str = "data-phux-connection";

/// Canvas attribute holding why the connection stopped for good, set with
/// `incompatible`.
pub const ERROR_ATTRIBUTE: &str = "data-phux-error";

/// Canvas attribute holding the title the program set (OSC 0/2).
pub const TITLE_ATTRIBUTE: &str = "data-phux-title";

/// Bubbling `CustomEvent` dispatched on the canvas when the program's title
/// changes; `detail` is the new title (empty when cleared).
pub const TITLE_EVENT: &str = "phux-title";

/// Bubbling `CustomEvent` dispatched on the canvas when the program rings
/// the bell (BEL). The canvas also washes in `status.bell`, at most once a
/// second ([`crate::bell`]); a page that prefers reduced motion gets the
/// bell's unread dot beside the canvas instead, until the next input.
pub const BELL_EVENT: &str = "phux-bell";

/// Bubbling event after a full real canvas paint. `detail` has canonical
/// `panes`, total cell `cols`/`rows`, and backing `pixelWidth`/`pixelHeight`.
/// Cursor-only blink redraws do not emit it. Listeners may call the client.
pub const RENDER_EVENT: &str = "phux-render";

/// A settled input receipt, never local queue acceptance. Detail contains
/// `status` (`delivered`, `refused`, `unknown`), string `deliveryId`,
/// `operationId`, and `message`. Delivered after releasing the app borrow;
/// listeners may call the client.
pub const INPUT_DELIVERY_EVENT: &str = "phux-input-delivery";

/// Bubbling `CustomEvent` dispatched on the canvas when the session picker
/// switches session; `detail` is the new session's name. The standalone page
/// writes it into the address bar as `?session=`.
pub const SESSION_EVENT: &str = "phux-session";

/// DOM id of the element that holds the focused pane's agent badges.
pub const BADGE_CONTAINER_ID: &str = "phux-agent-badges";

/// A live connection handle. The event handlers run for the connection's
/// lifetime; this lets a caller (or test) inspect the rendered grid.
pub struct Client {
    app: Rc<RefCell<App>>,
}

/// Class of the hidden `<textarea>` that owns terminal input.
pub const INPUT_SURFACE_CLASS: &str = "phux-web-input";

/// Class of the find bar mounted after the canvas (hidden until opened);
/// its field is its `input`, its match count `.phux-find-count`.
pub const FIND_BAR_CLASS: &str = "phux-find";

#[derive(Default)]
struct AppBindings {
    websocket: Option<WebSocketBindings>,
    input: Option<InputBinding>,
    find: Option<find::FindBinding>,
    path_picker: Option<path_picker::PickerBinding>,
    session_picker: Option<path_picker::PickerBinding>,
    approvals: Option<approvals::ApprovalBinding>,
    blink: Option<BlinkBinding>,
    frame: Option<FrameBinding>,
    bootstrap_expiry: Option<BlinkBinding>,
}

struct App {
    session: crate::Connection,
    tx: WireTx,
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    metrics: Metrics,
    canvas_geometry: Cell<crate::canvas::CanvasGeometry>,
    host_paths_enabled: bool,
    /// The explicit hosted edge backend has no event stream or host filesystem.
    hosted_edge: bool,
    prefix: Cell<bool>,
    /// Cursor blink phase; toggled by an interval in `run`.
    cursor_on: Cell<bool>,
    /// Opt-in appearance; terminal defaults remain opaque elsewhere.
    glass_mode: Cell<bool>,
    /// Fractional wheel rows not yet scrolled (trackpads send small deltas).
    wheel_carry: Cell<f64>,
    /// The grid the canvas shows, so a cursor blink redraws one row
    /// without reading the whole grid back from the engine.
    painted: RefCell<Option<Grid>>,
    /// Pane-local cursor rows from the last full paint, without rereading grids.
    painted_cursor_rows: RefCell<Vec<(phux_protocol::ids::ResourceId, u16)>>,
    /// The program title last published to the page.
    title: RefCell<String>,
    /// The search matches the canvas shows, so a cursor blink keeps them.
    painted_marks: RefCell<Vec<Mark>>,
    /// The mouse selection over the viewport, and whether a drag is live.
    selection: Cell<Option<Selection>>,
    selecting: Cell<bool>,
    /// Find in the terminal, and whether new output has made its matches
    /// stale.
    search: RefCell<Search>,
    search_stale: Cell<bool>,
    /// The button a press forwarded to the program holds down, and the
    /// last cell a mouse report named (motion reports once per cell).
    forwarded_button: Cell<Option<MouseButton>>,
    mouse_cell: Cell<Option<(u16, u16)>>,
    /// Whether the pointer shows a link under a held Command/Ctrl.
    link_hover: Cell<bool>,
    /// The finger gesture over the canvas, while one is down.
    touch: Cell<Option<TouchGesture>>,
    /// An on-screen Ctrl held for the next typed key (a page's key bar sets
    /// it; a phone keyboard has no Ctrl of its own).
    ctrl_latch: Cell<bool>,
    /// The visual bell's flash gate, and whether a bell is unread (reduce
    /// motion shows a dot instead of a wash).
    bell: Cell<crate::bell::BellGate>,
    bell_unread: Cell<bool>,
    /// Badge states between paints, for announcements and "done, seen".
    badges: RefCell<badges::BadgeMemory>,
    /// A fresh terminal's default background and foreground: a pane still
    /// on them set no palette, so it paints the house terminal palette.
    engine_palette: (crate::vt::Rgb, crate::vt::Rgb),
    bindings: RefCell<AppBindings>,
    ready: RefCell<Option<oneshot::Sender<Result<(), String>>>>,
    failure_reason: RefCell<Option<String>>,
    reconnect: RefCell<Option<ReconnectConfig>>,
    self_owner: RefCell<Option<Rc<RefCell<App>>>>,
}

type AppReady = (Rc<RefCell<App>>, oneshot::Receiver<Result<(), String>>);

/// Set `key` on a JS object this client built.
fn set_js(object: &JsValue, key: &str, value: impl Into<JsValue>) {
    let _ = js_sys::Reflect::set(object, &key.into(), &value.into());
}

/// Dispatch a bubbling `CustomEvent` named `kind`, carrying `detail`.
fn dispatch_custom(target: &web_sys::EventTarget, kind: &str, detail: Option<&JsValue>) {
    let init = web_sys::CustomEventInit::new();
    init.set_bubbles(true);
    if let Some(detail) = detail {
        init.set_detail(detail);
    }
    if let Ok(event) = web_sys::CustomEvent::new_with_event_init_dict(kind, &init) {
        let _ = target.dispatch_event(&event);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]
mod tests;

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod presentation_tests;
