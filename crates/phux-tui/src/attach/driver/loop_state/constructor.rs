//! Construction of one fresh attach incarnation and its owned facilities.
use super::*;

impl SessionLoop {
    /// Allocate the next L3/command correlation id.
    pub(super) const fn take_request_id(&mut self) -> u32 {
        let id = self.next_request_id;
        self.next_request_id = id.wrapping_add(1);
        id
    }

    /// Build every session-scoped local for one attach entry.
    #[allow(
        clippy::too_many_lines,
        reason = "single constructor keeps session-loop ownership visible"
    )]
    pub(in crate::attach::driver) fn new(
        negotiated: NegotiatedBootstrap,
        mut settings: TuiSettings,
        onboarding_claim: Option<AttachClaim>,
        initial_pick: EntryPick,
        carried_sidebar: Option<CarriedSidebar>,
    ) -> Result<Self, AttachError> {
        let defaults = HistoryCacheConfig::default();
        let history_config = HistoryCacheConfig {
            request_max_bytes: negotiated.limits.max_history_page_bytes(),
            prefetch_rows: defaults.max_materialized_rows,
            ..defaults
        };
        let configured_sidebar_width = settings.sidebar.width;
        if let Some(width) = carried_sidebar.and_then(|carried| carried.width) {
            settings.sidebar.width = width;
        }
        let (hosts_tx, hosts_rx) = tokio::sync::mpsc::unbounded_channel();
        let origin = crate::attach::hosts::recorded_origin();
        if origin.is_some() {
            crate::attach::hosts::spawn_provider(&settings.hosts, hosts_tx.clone());
        }
        let mut overlays = OverlayState::new();
        overlays.set_breakpoints(settings.chrome);
        let viewport = current_viewport_or_default();
        let viewport_dims = (viewport.cols.max(1), viewport.rows.max(1));
        let resize_cell_px = resize_cell_px(&viewport);
        Ok(Self {
            control_dial: None,
            slot_tabs_supported: negotiated
                .server_features_ext
                .contains(phux_protocol::ServerFeatureExt::SlotTabs),
            arrangement: None,
            peer_reader: None,
            arrangement_read_owed: false,
            arrangement_write_owed: false,
            input_replay: None,
            delivery_fence_paint_pending: HashSet::new(),
            pending_path: None,
            host_refresh_request: false,
            satellite_probe_at: None,
            session_picker_dirty: false,
            wants_state_sync: negotiated.profile.terminal_stream().output_mode()
                == phux_protocol::caps::OutputMode::StateSync,
            pending_attach_ready: None,
            pending_stream_binds: HashMap::new(),
            mirror: SessionMirror::new(SessionKernel::with_history_config(
                GhosttyAdapter::new(negotiated.limits),
                negotiated.profile,
                history_config,
            )),
            focus_history: crate::attach::focus::FocusHistory::default(),
            focus_reports: crate::attach::focus::FocusReports::default(),
            unseen: crate::attach::unseen::UnseenMarks::default(),
            own_client_id: None,
            layout_read_complete: false,
            deferred_arrangement_edits: Vec::new(),
            bootstrap_outbound: None,
            next_request_id: 1,
            missed_exits: Vec::new(),
            orphan_kills: super::super::orphans::OrphanKills::default(),
            agent_supported: negotiated
                .server_features_ext
                .contains(phux_protocol::ServerFeatureExt::ForwardAgent),
            agent_link: None,
            review: crate::attach::review::ReviewIndex::new(),
            pending_directory: None,
            vcs: VcsIndex::default(),
            sidebar_painter: settings
                .sidebar_painter()
                .with_agent_filter(crate::attach::client_state::filter()),
            jobs: Jobs::new(),
            bind_reflow_owed: false,
            sizing_withheld: WithheldWindows::new(),
            _hosts_tx: hosts_tx,
            hosts_rx,
            update_poll_ticks: UPDATE_POLL_TICKS,
            overlays,
            attention_navigation: AttentionNavigation::default(),
            drag: None,
            mouse_optout: HashSet::new(),
            configured_sidebar_width,
            sidebar_enabled: seed_sidebar_enabled(
                carried_sidebar.map(|carried| carried.enabled),
                settings.sidebar.enabled,
            ),
            viewport_dims,
            cell_px_dims: resize_cell_px.unwrap_or(HOST_CELL_PX_FALLBACK),
            resize_cell_px,
            rename_pending: None,
            rename_notice: None,
            peers: PeerWatch::new(origin),
            peer_presentation: PeerPresentation {
                collapsed_projects: crate::attach::client_state::collapsed(),
                ..PeerPresentation::default()
            },
            pick: initial_pick,
            parser: crate::attach::driver::keyboard::parser().asked_kitty(),
            clipboard_reads: crate::attach::clipboard_read::ClipboardReads::shared(
                negotiated
                    .server_features_ext
                    .contains(phux_protocol::ServerFeatureExt::ClipboardRead),
            ),
            open_urls: crate::attach::open_url::SharedOpenUrls::default(),
            stdin: TtyInput::open(),
            stdin_buf: [0u8; 4096],
            input_events: Vec::new(),
            lua: lua::LuaState::default(),
            pick_ask: crate::attach::pick_ask::PickAsks::default(),
            plugin_sessions: crate::attach::plugin_session::Sessions::default(),
            sigwinch: signal(SignalKind::window_change()).map_err(AttachError::Io)?,
            sigint: signal(SignalKind::interrupt()).map_err(AttachError::Io)?,
            sigterm: signal(SignalKind::terminate()).map_err(AttachError::Io)?,
            sighup: {
                let hangup = signal(SignalKind::hangup()).map_err(AttachError::Io)?;
                phux_crash::ending_signals_are_handled();
                hangup
            },
            detach_pending: false,
            esc_deadline: None,
            status_tick_at: None,
            pacer: PaintPacer::default(),
            paint_hold: None,
            painted_view: None,
            which_key_deadline: None,
            switch_request: None,
            reload_request: false,
            host_switch_request: None,
            project_toggle_request: None,
            agents_filter_request: None,
            onboarding_claim,
            settings,
            notifier: crate::attach::notify::Notifier::new(tokio::time::Instant::now()),
            notify_env: crate::attach::notify::deliver::HostEnv::detect(),
            notify_seq: 0,
        })
    }

    /// The exec widgets whose bounded interval runners belong to this attach.
    pub(in crate::attach::driver) fn exec_feeds(&self) -> Vec<ExecFeed> {
        self.settings
            .status_bar
            .as_ref()
            .map_or_default(StatusBarPainter::exec_feeds)
    }
}
