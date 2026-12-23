//! The standalone page (`index.html`, started by `boot.js`), as the phux
//! server serves it on its WebSocket listener.
//!
//! On load: read the server URL from `?ws=…` or a `phux pair` link's
//! `?url=…` (defaulting to the page's own origin, `wss://` under https) and
//! attach the terminal into `#phux-term`, sized to fill the window. A
//! `?token=<hex>` parameter, or a link's `#token=<hex>` fragment (scrubbed
//! from history once read), offers that bearer to a token-authenticated
//! `wss://` listener. Either way the page reconnects after the server
//! restarts or the network drops.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::prelude::{Closure, wasm_bindgen};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, HtmlCanvasElement, Window};

use crate::client::LiveClient;

/// Start the standalone page: connect, attach and fit `#phux-term`.
#[wasm_bindgen]
pub async fn start_page() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    mirror_title(&window)?;
    let location = window.location();
    let (url, token) = crate::page::connect_params(
        &location.search().unwrap_or_default(),
        &location.hash().unwrap_or_default(),
    );
    scrub_token_fragment(&window)?;
    let ws_url = url.unwrap_or_else(|| {
        crate::page::own_origin_url(
            &location.protocol().unwrap_or_default(),
            &location.host().unwrap_or_default(),
        )
    });
    let canvas: HtmlCanvasElement = window
        .document()
        .and_then(|document| document.get_element_by_id("phux-term"))
        .ok_or_else(|| JsValue::from_str("canvas element not found"))?
        .dyn_into()?;
    let client = match token.as_deref() {
        Some(token) => {
            crate::client::run_with_token(&ws_url, token, canvas.clone(), 80, 24).await?
        }
        None => crate::client::run(&ws_url, canvas.clone(), 80, 24).await?,
    };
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
    crate::page::fit_grid(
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
        crate::client::TITLE_EVENT,
        on_title.as_ref().unchecked_ref(),
    )?;
    // The page lives as long as the terminal it shows.
    on_title.forget();
    Ok(())
}
