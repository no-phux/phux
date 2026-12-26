use phux_core::ids::{ResourceId, SessionId};

use super::{ClientId, HEADLESS_TERMINAL_DIMS, ServerState};

/// Cell pixel size implied by one viewport report (`pixel / cells`); `None`
/// without metrics or for degenerate ones (sub-pixel cells).
fn viewport_cell_px(v: &phux_protocol::wire::frame::ViewportInfo) -> Option<(u16, u16)> {
    if v.cols == 0 || v.rows == 0 {
        return None;
    }
    let w = v.pixel_w? / v.cols;
    let h = v.pixel_h? / v.rows;
    (w > 0 && h > 0).then_some((w, h))
}

/// The smallest grid a vote-free detach may leave an unwatched Terminal at
/// (ADR-0145): 10 columns fit a short prompt and a typed command, and 3 rows
/// fit the prompt, its output, and the next prompt. A tile below this only
/// comes from a degenerate outer window, never a usable layout.
pub(crate) const MIN_USABLE_TERMINAL_DIMS: (u16, u16) = (10, 3);

impl ServerState {
    /// Subscribed panes of the client's attached session. Foreign resource
    /// subscriptions, including geometry-preserving views, do not become
    /// viewport targets. Authorization uses this same target set.
    #[must_use]
    pub(crate) fn viewport_terminals(&self, client: ClientId) -> Vec<ResourceId> {
        let Some(attached) = self.clients.attached.get(&client) else {
            return Vec::new();
        };
        self.sessions()
            .terminal_members(attached.session)
            .into_iter()
            .filter(|terminal| {
                self.resources()
                    .subscribers_for(*terminal)
                    .contains(&client)
            })
            .collect()
    }

    /// Record `client`'s current outer viewport (`phux-nk07`), as carried by
    /// `ATTACH` or a live `VIEWPORT_RESIZE`. No-op for an unattached client.
    pub(crate) fn set_client_viewport(
        &mut self,
        client: ClientId,
        viewport: phux_protocol::wire::frame::ViewportInfo,
    ) {
        // Direct fields, so the borrow splits from `lifecycle`; stamp only an
        // attached client's announcement.
        if let Some(c) = self.clients.attached.get_mut(&client) {
            self.lifecycle.viewport_clock += 1;
            c.viewport = Some(viewport);
            c.viewport_seq = self.lifecycle.viewport_clock;
            c.active_seq = self.lifecycle.viewport_clock;
        }
    }

    /// Record `client`'s new outer default colours (`VIEWPORT_COLORS`), which
    /// its later spawns inherit. No-op for an unattached client.
    pub(crate) fn set_client_default_colors(
        &mut self,
        client: ClientId,
        colors: phux_protocol::caps::TerminalDefaultColors,
    ) {
        if let Some(c) = self.clients.attached.get_mut(&client) {
            c.client_caps.default_colors = Some(colors);
        }
    }

    /// Give `client`'s default colours the say over the panes it views, as
    /// the view that was just used. `None` when they have it already or
    /// `client` never told its colours.
    pub(crate) fn take_palette(
        &mut self,
        client: ClientId,
    ) -> Option<phux_protocol::caps::TerminalDefaultColors> {
        if self.clients.palette_of == Some(client) {
            return None;
        }
        let colors = self
            .clients
            .attached
            .get(&client)?
            .client_caps
            .default_colors?;
        self.clients.palette_of = Some(client);
        Some(colors)
    }

    /// Whether `client`'s new colours show at once: not while another view
    /// that is still here was used after it.
    pub(crate) fn has_palette_say(&self, client: ClientId) -> bool {
        let used = |id: ClientId| self.clients.attached.get(&id).map(|c| c.active_seq);
        match self.clients.palette_of {
            Some(other) if other != client => {
                used(other).is_none_or(|seq| used(client) > Some(seq))
            }
            _ => used(client).is_some(),
        }
    }

    /// `client` was just used (typed, clicked, pasted, gained focus), so it
    /// is the most recently used view under every policy (a spawn takes its
    /// size, [`Self::spawn_dims`]). True when that changed and the `active`
    /// policy is on, so its panes should take its size; false for any other
    /// policy or a client that already was.
    pub(crate) fn note_client_activity(&mut self, client: ClientId) -> bool {
        let newest = self.clients.attached.values().map(|c| c.active_seq).max();
        let Some(c) = self.clients.attached.get_mut(&client) else {
            return false;
        };
        if c.active_seq > 0 && Some(c.active_seq) == newest {
            return false;
        }
        self.lifecycle.viewport_clock += 1;
        c.active_seq = self.lifecycle.viewport_clock;
        self.config.window_size == phux_config::WindowSize::Active
    }

    /// The grid a Terminal spawned into `session` without a size of its own
    /// (`phux spawn`, a placed create) starts at: the size of the session's
    /// view used last, else the headless size. A view that sizes its tiles
    /// (`RESIZE_TERMINAL`) votes no viewport, so the largest tile it gave
    /// one of the session's panes stands in for its window.
    // ponytail: a tile view's window is only as large as its largest tile;
    // a viewport-free window size would need the view to report one.
    #[must_use]
    pub(crate) fn spawn_dims(&self, session: SessionId) -> (u16, u16) {
        self.view_spawn_dims(session)
            .unwrap_or(HEADLESS_TERMINAL_DIMS)
    }

    /// [`Self::spawn_dims`] before its headless fallback: `None` while no
    /// view of `session` has a size, as for a session just being created.
    #[must_use]
    pub(crate) fn view_spawn_dims(&self, session: SessionId) -> Option<(u16, u16)> {
        let usable = |&(cols, rows): &(u16, u16)| cols > 0 && rows > 0;
        let area = |&(cols, rows): &(u16, u16)| u32::from(cols) * u32::from(rows);
        self.clients
            .attached
            .values()
            .filter(|c| c.session == session)
            .filter_map(|c| {
                let window = c.viewport.map(|v| (v.cols, v.rows)).filter(usable);
                let largest_tile = || {
                    c.explicit_sizes
                        .iter()
                        .filter(|(terminal, _)| {
                            self.registry().session_of(**terminal) == Some(session)
                        })
                        .map(|(_, &(dims, _))| dims)
                        .filter(usable)
                        .max_by_key(area)
                };
                Some((c.active_seq, window.or_else(largest_tile)?))
            })
            .max_by_key(|&(seq, _)| seq)
            .map(|(_, dims)| dims)
    }

    /// Claim (`locked`) or release `client`'s size lock. A claim is stamped
    /// newer than every earlier one, so the latest claimer holds a Terminal
    /// two locked views share. False, and nothing changes, for an unattached
    /// client or a release of no lock.
    pub(crate) fn set_client_size_lock(&mut self, client: ClientId, locked: bool) -> bool {
        let Some(c) = self.clients.attached.get_mut(&client) else {
            return false;
        };
        if !locked && c.size_lock_seq == 0 {
            return false;
        }
        self.lifecycle.viewport_clock += 1;
        c.size_lock_seq = if locked {
            self.lifecycle.viewport_clock
        } else {
            0
        };
        true
    }

    /// The view holding `terminal`'s size lock: the newest claim among the
    /// views of its session that subscribe to it. Only that view's
    /// `RESIZE_TERMINAL` and viewport size the Terminal while it holds it.
    #[must_use]
    pub(crate) fn terminal_size_owner(&self, terminal: ResourceId) -> Option<ClientId> {
        self.terminal_viewport_clients(terminal)
            .filter(|c| c.size_lock_seq > 0)
            .max_by_key(|c| c.size_lock_seq)
            .map(|c| c.id)
    }

    /// Record the size `client` just set on `terminal` with
    /// `RESIZE_TERMINAL`, for a later size-lock claim to put back.
    pub(crate) fn note_explicit_size(
        &mut self,
        client: ClientId,
        terminal: ResourceId,
        dims: (u16, u16),
        cell_px: Option<(u16, u16)>,
    ) {
        if let Some(c) = self.clients.attached.get_mut(&client) {
            c.explicit_sizes.insert(terminal, (dims, cell_px));
        }
    }

    /// `client` no longer shows `terminal` at a size of its own: forget the
    /// size it asked for. If the Terminal has that client's size, it goes to
    /// the size asked for by the attached view used last. With no such view
    /// it keeps the size, so a relaunch does not reflow it twice.
    pub(crate) fn give_back_size(&mut self, client: ClientId, terminal: ResourceId) {
        if let Some(c) = self.clients.attached.get_mut(&client) {
            c.explicit_sizes.remove(&terminal);
        }
        let is_held = self
            .terminal_size_owner(terminal)
            .is_some_and(|owner| owner != client);
        if is_held
            || self.clients.sized_by.get(&terminal) != Some(&client)
            || self.retained().exit(terminal).is_some()
        {
            return;
        }
        let Some((heir, dims, cell_px)) = self
            .terminal_viewport_clients(terminal)
            .filter_map(|c| {
                let &(dims, cell_px) = c.explicit_sizes.get(&terminal)?;
                Some((c.active_seq, c.id, dims, cell_px))
            })
            .max_by_key(|&(seq, id, ..)| (seq, id))
            .map(|(_, id, dims, cell_px)| (id, dims, cell_px))
        else {
            return;
        };
        if self.resize_engine(terminal, dims, cell_px) {
            self.note_sized_by(terminal, Some(heir));
        }
    }

    /// Resize `terminal`'s engine and record its new size. False when it has
    /// no engine to resize, or that one did not take the request.
    fn resize_engine(
        &mut self,
        terminal: ResourceId,
        dims: (u16, u16),
        cell_px: Option<(u16, u16)>,
    ) -> bool {
        let is_resized = self
            .resources()
            .handle(terminal)
            .and_then(|handle| handle.companion::<crate::resource::companions::Resizable>())
            .is_some_and(|engine| engine.resize(dims, cell_px));
        if is_resized && let Some(pane) = self.registry_mut().terminal_mut(terminal) {
            pane.dims = dims;
            return true;
        }
        false
    }

    /// The authoritative `(cols, rows)` for a Terminal from its subscribers'
    /// viewports and the `window-size` policy. `None` under `Manual` or with
    /// no usable viewport; zero dimensions are ignored. `latest` serves the
    /// `Latest` policy. A size-locked Terminal takes only its lock holder's
    /// viewport, and `None` when that view sizes its panes explicitly.
    #[must_use]
    pub(crate) fn resolve_terminal_geometry(
        &self,
        terminal: ResourceId,
        latest: Option<phux_protocol::wire::frame::ViewportInfo>,
    ) -> Option<(u16, u16)> {
        use phux_config::WindowSize;
        self.registry().terminal(terminal)?;
        if self.config.window_size != WindowSize::Manual
            && let Some(owner) = self.terminal_size_owner(terminal)
        {
            return self.clients.attached[&owner]
                .viewport
                .filter(|v| v.cols > 0 && v.rows > 0)
                .map(|v| (v.cols, v.rows));
        }
        match self.config.window_size {
            WindowSize::Manual => None,
            WindowSize::Latest => latest
                .filter(|v| v.cols > 0 && v.rows > 0)
                .map(|v| (v.cols, v.rows)),
            WindowSize::Active => self
                .terminal_viewport_clients(terminal)
                .filter_map(|c| Some((c.active_seq, c.viewport?)))
                .filter(|(_, v)| v.cols > 0 && v.rows > 0)
                .max_by_key(|(seq, _)| *seq)
                .map(|(_, v)| (v.cols, v.rows)),
            WindowSize::Smallest | WindowSize::Largest => {
                self.aggregate_terminal_geometry(terminal)
            }
        }
    }

    pub(super) fn terminal_viewport_clients(
        &self,
        terminal: ResourceId,
    ) -> impl Iterator<Item = &super::AttachedClient> {
        self.resources()
            .subscribers_for(terminal)
            .iter()
            .filter_map(|client| self.clients.attached.get(client))
            .filter(move |client| self.registry().session_of(terminal) == Some(client.session))
    }

    fn aggregate_terminal_geometry(&self, terminal: ResourceId) -> Option<(u16, u16)> {
        let viewports = self
            .terminal_viewport_clients(terminal)
            .filter_map(|client| client.viewport)
            .filter(|v| v.cols > 0 && v.rows > 0);
        let mut acc: Option<(u16, u16)> = None;
        for viewport in viewports {
            acc = Some(match (acc, self.config.window_size) {
                (None, _) => (viewport.cols, viewport.rows),
                (Some((c, r)), phux_config::WindowSize::Smallest) => {
                    (c.min(viewport.cols), r.min(viewport.rows))
                }
                (Some((c, r)), _) => (c.max(viewport.cols), r.max(viewport.rows)),
            });
        }
        acc
    }

    /// The cell pixel size a Terminal should report, from the most recent
    /// usable report among its subscribers (recency, not policy: a cell size
    /// belongs to one display). Pixels are then `cells x cell size`, keeping
    /// `ws_xpixel / ws_col` exact. `None` until some report has metrics.
    #[must_use]
    pub(crate) fn resolve_terminal_cell_px(&self, terminal: ResourceId) -> Option<(u16, u16)> {
        self.registry().terminal(terminal)?;
        self.terminal_viewport_clients(terminal)
            .filter_map(|c| Some((c.viewport_seq, viewport_cell_px(c.viewport.as_ref()?)?)))
            .max_by_key(|&(seq, _)| seq)
            .map(|(_, cell)| cell)
    }

    /// Recompute a departed view's Terminals; with no usable viewport left
    /// they return to the headless size. `Manual` is left alone.
    ///
    /// A view that cast no vote re-resolves nothing, so its
    /// explicit sizes outlive it. The exception (ADR-0145) is a Terminal it
    /// leaves with no subscriber at all and smaller than
    /// [`MIN_USABLE_TERMINAL_DIMS`] on either axis. Unwatched at that size,
    /// a shell cannot show a prompt and a command, so it returns to the
    /// headless size. A normally sized pane is never touched.
    pub(super) fn restore_terminal_geometry_after_detach(
        &mut self,
        terminals: Vec<ResourceId>,
        voted: bool,
    ) {
        if self.config.window_size == phux_config::WindowSize::Manual {
            return;
        }
        for terminal in terminals {
            // A locked Terminal keeps its holder's size.
            if (!voted && !self.is_stranded_below_usable(terminal))
                || self.terminal_size_owner(terminal).is_some()
            {
                continue;
            }
            let latest = self.latest_terminal_viewport(terminal);
            let (cols, rows) = self
                .resolve_terminal_geometry(terminal, latest)
                .unwrap_or(HEADLESS_TERMINAL_DIMS);
            let cell_px = self.resolve_terminal_cell_px(terminal);
            if self.retained().exit(terminal).is_some() {
                continue;
            }
            if self.resize_engine(terminal, (cols, rows), cell_px) {
                let sizer = self.viewport_sizer(terminal, (cols, rows));
                self.note_sized_by(terminal, sizer);
            }
        }
    }

    /// No subscriber is left to size `terminal`, and it is smaller than
    /// [`MIN_USABLE_TERMINAL_DIMS`] on either axis.
    fn is_stranded_below_usable(&self, terminal: ResourceId) -> bool {
        let (min_cols, min_rows) = MIN_USABLE_TERMINAL_DIMS;
        self.resources().subscribers_for(terminal).is_empty()
            && self
                .registry()
                .terminal(terminal)
                .is_some_and(|pane| pane.dims.0 < min_cols || pane.dims.1 < min_rows)
    }

    fn latest_terminal_viewport(
        &self,
        terminal: ResourceId,
    ) -> Option<phux_protocol::wire::frame::ViewportInfo> {
        self.terminal_viewport_clients(terminal)
            .filter_map(|client| Some((client.viewport_seq, client.viewport?)))
            .filter(|(_, viewport)| viewport.cols > 0 && viewport.rows > 0)
            .max_by_key(|(seq, _)| *seq)
            .map(|(_, viewport)| viewport)
    }
}
