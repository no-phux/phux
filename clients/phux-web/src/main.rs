//! phux-web binary entry (Trunk builds this).
//!
//! On load: read the server URL from `?ws=…` or a `phux pair` link's
//! `?url=…` (defaulting to `ws://<host>/session`) and attach the terminal
//! into `#phux-term`, sized to fill the window. A `?token=<hex>` parameter,
//! or the pair link's `#token=<hex>` fragment (scrubbed from history once
//! read), offers that bearer to a token-authenticated `wss://` listener.
//! `?session=NAME` (or a session key) opens that session; the session
//! picker keeps it current as you switch. Either way the page reconnects
//! after the server restarts or the network drops.

use std::cell::Cell;
use std::rc::Rc;

use phux_web::client::LiveClient;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, HtmlCanvasElement, Window};

fn main() {
    wasm_bindgen_futures::spawn_local(async {
        if let Err(err) = auto_start().await {
            web_sys::console::error_1(&err);
        }
    });
}

async fn auto_start() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    mirror_title(&window)?;
    let location = window.location();
    let (url, token) = phux_web::page::connect_params(
        &location.search().unwrap_or_default(),
        &location.hash().unwrap_or_default(),
    );
    let session = phux_web::page::session_param(&location.search().unwrap_or_default());
    scrub_token_fragment(&window)?;
    let ws_url =
        url.unwrap_or_else(|| format!("ws://{}/session", location.host().unwrap_or_default()));
    let canvas: HtmlCanvasElement = window
        .document()
        .and_then(|document| document.get_element_by_id("phux-term"))
        .ok_or_else(|| JsValue::from_str("canvas element not found"))?
        .dyn_into()?;
    track_session(&window, &canvas)?;
    let client = phux_web::client::run_session(
        &ws_url,
        token.as_deref(),
        session.as_deref(),
        canvas.clone(),
        80,
        24,
    )
    .await?;
    let live = client.enable_auto_reconnect(&ws_url, token.as_deref());
    fit_to_window(&window, &canvas, live)
}

/// Drop a pair link's `#token=` from the address bar and history.
fn scrub_token_fragment(window: &Window) -> Result<(), JsValue> {
    let location = window.location();
    if !location.hash()?.contains("token=") {
        return Ok(());
    }
    let bare = format!("{}{}", location.pathname()?, location.search()?);
    window
        .history()?
        .replace_state_with_url(&JsValue::NULL, "", Some(&bare))
}

/// Write the session the picker switched to into the address bar, so a
/// reload or a copied URL opens it again.
fn track_session(window: &Window, canvas: &HtmlCanvasElement) -> Result<(), JsValue> {
    let page = window.clone();
    let on_switch =
        Closure::<dyn FnMut(web_sys::CustomEvent)>::new(move |event: web_sys::CustomEvent| {
            let Some(session) = event.detail().as_string() else {
                return;
            };
            let location = page.location();
            let (Ok(path), Ok(search), Ok(hash)) =
                (location.pathname(), location.search(), location.hash())
            else {
                return;
            };
            let search = phux_web::page::with_session(&search, &session);
            if let Ok(history) = page.history() {
                let url = format!("{path}{search}{hash}");
                let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&url));
            }
        });
    canvas.add_event_listener_with_callback(
        phux_web::client::SESSION_EVENT,
        on_switch.as_ref().unchecked_ref(),
    )?;
    // The page lives as long as the terminal it shows.
    on_switch.forget();
    Ok(())
}

/// Keep the terminal filling the window: refit at most once a frame when
/// the page's column or the visual viewport (a phone keyboard) resizes.
fn fit_to_window(
    window: &Window,
    canvas: &HtmlCanvasElement,
    live: LiveClient,
) -> Result<(), JsValue> {
    let container = canvas
        .parent_element()
        .ok_or_else(|| JsValue::from_str("canvas has no container"))?;
    let queued = Rc::new(Cell::new(false));
    let refit = {
        let (window, canvas, container, queued) = (
            window.clone(),
            canvas.clone(),
            container.clone(),
            Rc::clone(&queued),
        );
        let last = Cell::new(None);
        Closure::<dyn FnMut()>::new(move || {
            queued.set(false);
            let size = fitted_size(&window, &canvas, &container);
            if let Some((cols, rows)) = size.filter(|_| size != last.get()) {
                last.set(size);
                live.resize(cols, rows);
            }
        })
    };
    let schedule = {
        let window = window.clone();
        Closure::<dyn FnMut()>::new(move || {
            if !queued.replace(true) {
                let _ = window.request_animation_frame(refit.as_ref().unchecked_ref());
            }
        })
    };
    // Observing reports the first size too, so this also makes the first fit.
    let observer = web_sys::ResizeObserver::new(schedule.as_ref().unchecked_ref())?;
    observer.observe(&container);
    match window.visual_viewport() {
        Some(viewport) => viewport
            .add_event_listener_with_callback("resize", schedule.as_ref().unchecked_ref())?,
        None => {
            window.add_event_listener_with_callback("resize", schedule.as_ref().unchecked_ref())?;
        }
    }
    // The page lives as long as the terminal it fits.
    std::mem::forget(observer);
    schedule.forget();
    Ok(())
}

/// The grid that fills the container's width and reaches the bottom of what
/// is visible, from the cell size the renderer published on the canvas.
fn fitted_size(
    window: &Window,
    canvas: &HtmlCanvasElement,
    container: &Element,
) -> Option<(u16, u16)> {
    let style = window.get_computed_style(container).ok()??;
    let padding = |side: &str| {
        let value = style.get_property_value(&format!("padding-{side}")).ok()?;
        value.trim_end_matches("px").parse::<f64>().ok()
    };
    let cell = |name: &str| canvas.get_attribute(name)?.parse::<f64>().ok();
    let width =
        f64::from(container.client_width()) - padding("inline-start")? - padding("inline-end")?;
    // Pinch zoom shrinks the visual viewport too; only a keyboard should.
    let bottom = match window.visual_viewport().filter(|v| v.scale() <= 1.0) {
        Some(viewport) => viewport.offset_top() + viewport.height(),
        None => window.inner_height().ok()?.as_f64()?,
    };
    let height = bottom - canvas.get_bounding_client_rect().top() - padding("block-end")?;
    phux_web::page::fit_grid(
        width,
        height,
        cell("data-phux-cell-width")?,
        cell("data-phux-cell-height")?,
    )
}

/// Show the program's title (OSC 0/2) as the page title.
fn mirror_title(window: &web_sys::Window) -> Result<(), JsValue> {
    let Some(document) = window.document() else {
        return Ok(());
    };
    let page = document.clone();
    let on_title =
        Closure::<dyn FnMut(web_sys::CustomEvent)>::new(move |event: web_sys::CustomEvent| {
            let title = event.detail().as_string().unwrap_or_default();
            page.set_title(&if title.is_empty() {
                "phux".to_owned()
            } else {
                format!("{title} - phux")
            });
        });
    document.add_event_listener_with_callback(
        phux_web::client::TITLE_EVENT,
        on_title.as_ref().unchecked_ref(),
    )?;
    // The page lives as long as the terminal it shows.
    on_title.forget();
    Ok(())
}
