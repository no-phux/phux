//! The session picker: list the server's sessions and switch on the same
//! connection. Hidden for a share link, which sees only its one session.
//! DOM text is always textContent, never server HTML.

use std::cell::RefCell;
use std::rc::Rc;

use crate::session::SwitchNews;
use phux_protocol::ids::SessionId;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Element, Event};

use super::path_picker::PickerBinding;
use super::{App, SESSION_EVENT, dispatch_custom};

pub(super) fn install(app: &Rc<RefCell<App>>) -> Result<(), JsValue> {
    if app.borrow().hosted_edge {
        return Ok(());
    }
    let canvas = app.borrow().canvas.clone();
    let document = canvas
        .owner_document()
        .ok_or_else(|| JsValue::from_str("no document"))?;
    let container = document.create_element("section")?;
    container.set_id("phux-sessions");
    container.set_attribute("hidden", "")?;
    container.set_inner_html(
        "<button type='button' data-action='toggle' aria-expanded='false' \
         title='Ctrl+a s'>Sessions</button>\
         <div class='phux-path-panel' hidden>\
         <div class='phux-path-status' role='status' aria-live='polite'></div>\
         <div class='phux-path-results' aria-label='Sessions'></div>\
         <button type='button' data-action='close'>Close</button></div>",
    );
    let parent = canvas
        .parent_element()
        .ok_or_else(|| JsValue::from_str("canvas has no parent"))?;
    parent.insert_before(&container, Some(&canvas))?;
    let weak = Rc::downgrade(app);
    let on_click = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        let Some(app) = weak.upgrade() else { return };
        let Some(button) = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok())
            .and_then(|target| target.closest("button[data-action]").ok().flatten())
        else {
            return;
        };
        match button.get_attribute("data-action").as_deref() {
            Some("toggle") => toggle(&app),
            Some("close") => hide(&app.borrow()),
            Some("switch") => {
                let id = button
                    .get_attribute("data-id")
                    .and_then(|id| id.parse().ok());
                if let Some(id) = id {
                    switch(&app, SessionId::new(id));
                }
            }
            _ => {}
        }
    });
    container.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref())?;
    app.borrow()
        .bindings
        .borrow_mut()
        .session_picker
        .replace(PickerBinding {
            container,
            callback: on_click,
        });
    paint(&app.borrow());
    Ok(())
}

/// Open the list (Ctrl+a s), when this connection may switch.
pub(super) fn open(app: &Rc<RefCell<App>>) {
    if panel(&app.borrow()).is_some_and(|panel| panel.has_attribute("hidden")) {
        toggle(app);
    }
}

fn container(app: &App) -> Option<Element> {
    app.bindings
        .borrow()
        .session_picker
        .as_ref()
        .map(|binding| binding.container.clone())
}

fn find(app: &App, selector: &str) -> Option<Element> {
    container(app)?.query_selector(selector).ok()?
}

fn panel(app: &App) -> Option<Element> {
    find(app, ".phux-path-panel")
}

fn toggle(app: &Rc<RefCell<App>>) {
    let Some(panel) = panel(&app.borrow()) else {
        return;
    };
    if !panel.has_attribute("hidden") {
        hide(&app.borrow());
        return;
    }
    let request = app.borrow_mut().session.session_list_request();
    let Some(request) = request else {
        return;
    };
    let sent = app.borrow().tx.send(&request);
    if let Err(message) = sent {
        super::close_with_transport_error(app, &message);
        return;
    }
    let app = app.borrow();
    let _ = panel.remove_attribute("hidden");
    if let Some(toggle) = find(&app, "button[data-action='toggle']") {
        let _ = toggle.set_attribute("aria-expanded", "true");
        if let Ok(toggle) = toggle.dyn_into::<web_sys::HtmlElement>() {
            let _ = toggle.focus();
        }
    }
    paint(&app);
}

fn hide(app: &App) {
    if let Some(panel) = panel(app) {
        let _ = panel.set_attribute("hidden", "");
    }
    if let Some(toggle) = find(app, "button[data-action='toggle']") {
        let _ = toggle.set_attribute("aria-expanded", "false");
    }
    let _ = app.canvas.focus();
}

fn switch(app: &Rc<RefCell<App>>, id: SessionId) {
    let frame = app.borrow_mut().session.switch_session_frame(id);
    let Some(frame) = frame else {
        status(
            &app.borrow(),
            "That session can't be opened right now. Try again in a moment.",
        );
        return;
    };
    let sent = app.borrow().tx.send(&frame);
    if let Err(message) = sent {
        super::close_with_transport_error(app, &message);
        return;
    }
    let app = app.borrow();
    hide(&app);
    // The old session's selection, find matches and held button name its
    // cells and its program, not the next session's.
    app.clear_selection();
    app.selecting.set(false);
    app.forwarded_button.set(None);
    app.mouse_cell.set(None);
    app.search.borrow_mut().clear();
    super::find::set_label(&app, "");
}

/// Tell the page what a finished switch did: the new session's name as
/// [`SESSION_EVENT`] once it is `ATTACHED` (the page writes it into the
/// address bar), or, when the chosen one was gone, a notice that the page
/// went back. Dispatched with no borrow held: a listener may call the client.
pub(super) fn publish_news(app: &Rc<RefCell<App>>) {
    let news = app.borrow_mut().session.take_switch_news();
    let canvas = app.borrow().canvas.clone();
    match news {
        Some(SwitchNews::Switched(name)) => {
            dispatch_custom(&canvas, SESSION_EVENT, Some(&JsValue::from_str(&name)));
        }
        Some(SwitchNews::Returned(notice)) => super::app::show_input_notice(&canvas, &notice),
        None => {}
    }
}

fn status(app: &App, text: &str) {
    if let Some(element) = find(app, ".phux-path-status") {
        element.set_text_content(Some(text));
    }
}

/// Show the picker when this connection may switch, and redraw the list
/// only when it changed (a redraw would drop keyboard focus in it).
pub(super) fn paint(app: &App) {
    let Some(root) = container(app) else { return };
    if !app.session.can_switch_sessions() {
        let _ = root.set_attribute("hidden", "");
        return;
    }
    let _ = root.remove_attribute("hidden");
    let Some(list) = find(app, ".phux-path-results") else {
        return;
    };
    let current = app.session.attached_session();
    let sessions = app.session.session_list();
    let drawn = format!(
        "{}{current:?}{sessions:?}",
        app.session.session_list_pending()
    );
    if list.get_attribute("data-drawn").as_deref() == Some(drawn.as_str()) {
        return;
    }
    let _ = list.set_attribute("data-drawn", &drawn);
    list.set_text_content(None);
    let sessions = match sessions {
        _ if app.session.session_list_pending() => {
            status(app, "Listing sessions...");
            return;
        }
        None => return,
        Some(Err(message)) => {
            status(app, message);
            return;
        }
        Some(Ok(sessions)) => sessions,
    };
    status(
        app,
        if sessions.iter().any(|session| Some(session.id) != current) {
            ""
        } else {
            "No other sessions on this server."
        },
    );
    let Some(document) = list.owner_document() else {
        return;
    };
    for session in sessions {
        let Ok(button) = document.create_element("button") else {
            continue;
        };
        let _ = button.set_attribute("type", "button");
        let _ = button.set_attribute("data-action", "switch");
        let _ = button.set_attribute("data-id", &session.id.get().to_string());
        let label = if Some(session.id) == current {
            let _ = button.set_attribute("aria-current", "true");
            let _ = button.set_attribute("disabled", "");
            format!("{} (open)", session.name)
        } else {
            session.name.clone()
        };
        button.set_text_content(Some(&label));
        let _ = list.append_child(&button);
    }
}
