//! The live [`Client`] handle a page holds. `HostedClient` documents the
//! methods it forwards here.

use super::*;

impl Client {
    /// Keep this connection alive past transport loss: after a failure, a
    /// fresh client redials the WebSocket (offering `token` as the bearer
    /// when given) until one attaches, then supervises itself the same way.
    /// The client is retained by its own handlers from here on; the returned
    /// [`LiveClient`] follows whichever client is serving.
    pub fn enable_auto_reconnect(&self, ws_url: &str, token: Option<&str>) -> LiveClient {
        let live = LiveClient::default();
        self.supervise(ws_url, token, live.clone());
        live
    }

    pub(super) fn supervise(&self, ws_url: &str, token: Option<&str>, live: LiveClient) {
        let (canvas, cols, rows) = {
            let app = self.app.borrow();
            let grid = app.session.grid();
            (app.canvas.clone(), grid.cols, grid.rows)
        };
        let config = ReconnectConfig {
            ws_url: ws_url.to_owned(),
            token: token.map(str::to_owned),
            session: self
                .app
                .borrow()
                .session
                .requested_session()
                .map(str::to_owned),
            canvas,
            cols,
            rows,
            input_delivery: self.app.borrow().session.input_delivery_state(),
            live: live.clone(),
        };
        let mut app = self.app.borrow_mut();
        if app.session.is_failed() {
            drop(app);
            spawn_reconnect(config);
            return;
        }
        app.reconnect.get_mut().replace(config);
        app.self_owner.get_mut().replace(Rc::clone(&self.app));
        drop(app);
        live.serve(&self.app);
    }

    pub(crate) fn retain_until_failure(&self) {
        let mut app = self.app.borrow_mut();
        if !app.session.is_failed() {
            app.self_owner.get_mut().replace(Rc::clone(&self.app));
            #[cfg(test)]
            RETAINED_APP_FOR_TEST.with(|retained| {
                retained.replace(Some(Rc::downgrade(&self.app)));
            });
        }
    }

    /// One `String` per grid row, for tests.
    #[must_use]
    pub fn rows_text(&self) -> Vec<String> {
        let grid = self.app.borrow().session.grid();
        let cols = usize::from(grid.cols);
        grid.cells
            .chunks(cols.max(1))
            .map(|row| row.iter().map(|c| c.ch).collect::<String>())
            .collect()
    }

    #[must_use]
    pub fn selected_profile(&self) -> Option<BootstrapProfile> {
        self.app.borrow().session.selected_profile()
    }

    /// Agent badges the DOM currently shows for the focused pane.
    #[must_use]
    pub fn agent_badges(&self) -> Vec<crate::AgentBadge> {
        self.app.borrow().session.agent_badges()
    }

    /// Whether the transport or protocol has failed since readiness. Callers
    /// can create a fresh client with the same URLs to reconnect.
    #[must_use]
    pub fn is_failed(&self) -> bool {
        self.app.borrow().session.is_failed()
    }

    pub fn split_pane(&self, axis: &str) -> Result<(), JsValue> {
        pane_action(&self.app, PaneAction::Split(axis))
    }

    pub fn focus_next_pane(&self) -> Result<(), JsValue> {
        pane_action(&self.app, PaneAction::Next)
    }

    pub fn set_glass_mode(&self, enabled: bool) {
        let app = self.app.borrow();
        if app.glass_mode.replace(enabled) != enabled {
            app.request_paint();
        }
    }

    pub fn focus_pane(&self, selector: &str) -> Result<(), JsValue> {
        let id = self
            .app
            .borrow()
            .session
            .pane_rects()
            .into_iter()
            .map(|(id, _)| id)
            .find(|id| id.to_string() == selector)
            .ok_or_else(|| JsValue::from_str("That pane is not visible."))?;
        pane_action(&self.app, PaneAction::Focus(&id))
    }

    pub fn send_text(&self, text: &str) -> Result<(), JsValue> {
        if text.len() > 4096 {
            return Err(JsValue::from_str(
                "Text exceeds the 4096-byte hosted input limit.",
            ));
        }
        match self.submit_user_paste(text)? {
            phux_client_core::input_replay::InputSubmission::QueuedRaw
            | phux_client_core::input_replay::InputSubmission::AwaitingReceipt { .. } => Ok(()),
            _ if text.is_empty() => Ok(()),
            _ => Err(JsValue::from_str(
                "Terminal input is unavailable or refused; read the input notice.",
            )),
        }
    }

    /// Queue a user paste atomically. Only a later correlated receipt proves
    /// delivery; `QueuedRaw` has no delivery guarantee.
    pub fn submit_user_paste(
        &self,
        text: &str,
    ) -> Result<phux_client_core::input_replay::InputSubmission, JsValue> {
        submit_user_paste(&self.app, text).map_err(|message| JsValue::from_str(&message))
    }

    pub fn close_view(&self) -> Result<(), JsValue> {
        pane_action(&self.app, PaneAction::CloseView)
    }

    pub fn kill_pane(&self) -> Result<(), JsValue> {
        pane_action(&self.app, PaneAction::Kill)
    }

    pub fn send_key(&self, key: &str) -> Result<(), JsValue> {
        let event = crate::input::on_screen_key(key)
            .ok_or_else(|| JsValue::from_str("unsupported on-screen key"))?;
        let events = typed_keys(&self.app, vec![event]);
        send_input(&self.app, events);
        Ok(())
    }

    pub fn set_ctrl_latch(&self, held: bool) {
        let app = self.app.borrow();
        app.ctrl_latch.set(held);
        app.publish_modifiers();
    }

    pub fn close(&self) {
        self.app.borrow_mut().dispose();
    }

    /// A reconnect reattaches at this size.
    pub fn resize(&self, cols: u16, rows: u16) {
        resize_app(&self.app, cols, rows);
    }

    /// Privacy-safe terminal failure reason, if this connection ended.
    #[must_use]
    pub fn failure_reason(&self) -> Option<String> {
        self.app.borrow().failure_reason.borrow().clone()
    }
}

/// [`Client::resize`], shared with [`LiveClient::resize`].
pub(super) fn resize_app(app: &Rc<RefCell<App>>, cols: u16, rows: u16) {
    app.borrow().clear_selection();
    let mut app = app.borrow_mut();
    if let Some(config) = app.reconnect.get_mut().as_mut() {
        config.cols = cols.max(1);
        config.rows = rows.max(1);
    }
    let frames = app.session.resize_panes(cols, rows);
    if let Err(message) = app.send(frames) {
        app.fail(&message);
    }
    app.request_paint();
}

impl Drop for Client {
    fn drop(&mut self) {
        let supervised = self.app.borrow().self_owner.borrow().is_some();
        if !supervised {
            self.app.borrow_mut().dispose();
        }
    }
}

/// The user-paste path [`Client::submit_user_paste`] and the DOM `paste`
/// handler share. Handlers hold the app, never a temporary [`Client`]:
/// dropping an unsupervised `Client` disposes the connection.
pub(super) fn submit_user_paste(
    app: &Rc<RefCell<App>>,
    text: &str,
) -> Result<phux_client_core::input_replay::InputSubmission, String> {
    use phux_client_core::input_replay::InputSubmission;
    if text.is_empty() {
        return Ok(InputSubmission::NotQueued);
    }
    if text.len() > MAX_OUTBOUND_BYTES - 4096 {
        let app = app.borrow();
        let submission = app
            .session
            .refuse_browser_input("paste exceeds the browser's atomic outbound byte budget");
        app.publish_input_reports();
        return Ok(submission);
    }
    let paste = {
        let app = app.borrow();
        match app.session.prepare_user_paste(text) {
            Ok(paste) => paste,
            Err(submission) => {
                app.publish_input_reports();
                return Ok(submission);
            }
        }
    };
    let submission = super::keyboard::submit_event(app, InputEvent::Paste(paste))?;
    if matches!(
        submission,
        InputSubmission::QueuedRaw | InputSubmission::AwaitingReceipt { .. }
    ) {
        let app = app.borrow();
        app.acknowledge_input();
        app.clear_selection();
        if app.session.scroll_to_bottom() {
            app.request_paint();
        }
    }
    Ok(submission)
}
