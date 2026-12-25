//! Constructors and build wiring for [`TerminalActor`], default colors, and
//! libghostty effect handlers.

use super::hangup::HangupPolicy;
use super::process_facet::ChildFacts;
use super::{
    CancellationToken, CanonicalTerminal, Cell, CommandBuilder, ConsumerAckRequest,
    ConsumerAttachRequest, ConsumerDetachRequest, DEFAULT_CELL_PX, DEFAULT_INPUT_MAILBOX,
    DEFAULT_SCROLLBACK, EncodedInputRequest, GhosttyTerminal, InputEncoderSnapshot,
    NativeRequestReceivers, PerTerminalFocusEncoder, PerTerminalKeyEncoder,
    PerTerminalMouseEncoder, PerTerminalPasteEncoder, PtyEvent, PtyOwned, PtySource, Rc, RefCell,
    ResourceCore, ResourceKind, ResourceLifecycle, SizeReportSize, SnapshotSynthesizer,
    TerminalActor, TerminalActorBundle, TerminalActorError, TerminalHandle, adopt_pty, effects,
    mpsc, spawn_pty, watch,
};
use phux_config_core::limits::ScrollbackLimits;

impl TerminalActor {
    /// A PTY-less actor of the given size (tests). Scrollback is
    /// `DEFAULT_SCROLLBACK`; the runtime uses [`Self::build_with_token`].
    #[allow(clippy::new_ret_no_self, reason = "bundle-shaped constructor")]
    pub fn new(cols: u16, rows: u16) -> Result<TerminalActorBundle, TerminalActorError> {
        Self::build(
            cols,
            rows,
            PtySource::None,
            DEFAULT_SCROLLBACK,
            CancellationToken::new(),
            None,
            HangupPolicy::default(),
        )
    }

    /// An actor backed by a real PTY running `cmd`. Hand `actor` to
    /// `spawn_local`; keep `handle` and `token`.
    pub fn new_with_command(
        cmd: CommandBuilder,
        cols: u16,
        rows: u16,
    ) -> Result<TerminalActorBundle, TerminalActorError> {
        Self::build(
            cols,
            rows,
            PtySource::Spawn(cmd),
            DEFAULT_SCROLLBACK,
            CancellationToken::new(),
            None,
            HangupPolicy::default(),
        )
    }

    /// Build an actor cancelled by `token` (usually a runtime child token);
    /// the bundle's `token` is a clone of it. The runtime path.
    pub fn build_with_token(
        cols: u16,
        rows: u16,
        cmd: Option<CommandBuilder>,
        scrollback: ScrollbackLimits,
        token: CancellationToken,
    ) -> Result<TerminalActorBundle, TerminalActorError> {
        Self::build(
            cols,
            rows,
            cmd.map_or(PtySource::None, PtySource::Spawn),
            scrollback,
            token,
            None,
            HangupPolicy::default(),
        )
    }

    /// Like [`Self::build_with_token`], seeding host default colors before
    /// any child output is parsed.
    pub fn build_with_token_and_colors(
        cols: u16,
        rows: u16,
        cmd: Option<CommandBuilder>,
        scrollback: ScrollbackLimits,
        token: CancellationToken,
        default_colors: Option<phux_protocol::caps::TerminalDefaultColors>,
    ) -> Result<TerminalActorBundle, TerminalActorError> {
        Self::build(
            cols,
            rows,
            cmd.map_or(PtySource::None, PtySource::Spawn),
            scrollback,
            token,
            default_colors,
            HangupPolicy::default(),
        )
    }

    /// Rebuild an actor around a PTY master fd and child pid inherited across
    /// a graceful-upgrade exec, replaying `seed` so the grid
    /// matches the old image.
    pub fn new_with_adopted_pty(
        master_fd: std::os::fd::RawFd,
        child_pid: i32,
        cols: u16,
        rows: u16,
        scrollback: ScrollbackLimits,
        token: CancellationToken,
        seed: &[u8],
    ) -> Result<TerminalActorBundle, TerminalActorError> {
        let mut bundle = Self::build(
            cols,
            rows,
            PtySource::Adopt {
                master_fd,
                child_pid,
            },
            scrollback,
            token,
            None,
            HangupPolicy::default(),
        )?;
        bundle.actor.seed_before_run(seed);
        Ok(bundle)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "straight-line wiring: one channel pair per request mailbox, then a single actor + handle struct literal. Splitting on an arbitrary boundary separates a channel's two halves from where the actor/handle consume them, which is harder to follow than the linear form."
    )]
    pub(super) fn build(
        cols: u16,
        rows: u16,
        pty_source: PtySource,
        scrollback: ScrollbackLimits,
        token: CancellationToken,
        default_colors: Option<phux_protocol::caps::TerminalDefaultColors>,
        hangup: HangupPolicy,
    ) -> Result<TerminalActorBundle, TerminalActorError> {
        let mut terminal = {
            let mut terminal = GhosttyTerminal::new(cols, rows)?;
            // The canonical image geometry must match the fallback winsize
            // before a client donates real cell metrics.
            terminal.resize(
                cols,
                rows,
                u32::from(DEFAULT_CELL_PX.0),
                u32::from(DEFAULT_CELL_PX.1),
            )?;
            terminal.set_scrollback_max_lines(Some(scrollback.lines as usize))?;
            terminal
        };
        // Install the byte limit too: libghostty applies whichever bound is
        // hit first, and its constructor default would otherwise decide.
        terminal.set_scrollback_max_bytes(Some(scrollback.bytes as usize))?;
        terminal.set_continuation_max_bytes(64 * 1024 * 1024)?;
        phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal)?;
        if let Some(colors) = default_colors {
            Self::install_default_colors(&mut terminal, colors)?;
        }
        let size_report = Rc::new(Cell::new(SizeReportSize {
            rows,
            columns: cols,
            cell_width: u32::from(DEFAULT_CELL_PX.0),
            cell_height: u32::from(DEFAULT_CELL_PX.1),
        }));
        let synth = SnapshotSynthesizer::new()?;
        let mut key_enc = PerTerminalKeyEncoder::new()?;
        let mut mouse_enc = PerTerminalMouseEncoder::new()?;
        let initial_input_snapshot = InputEncoderSnapshot::capture(
            &terminal,
            DEFAULT_CELL_PX,
            &mut key_enc,
            &mut mouse_enc,
        )?;
        let (input_tx, input_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (encoded_input_tx, encoded_input_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (input_snapshot_tx, input_snapshot_rx) = watch::channel(initial_input_snapshot);
        let (snapshot_tx, snapshot_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (native_bootstrap_tx, native_bootstrap_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (native_publication_tx, native_publication_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (native_history_tx, native_history_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (native_release_tx, native_release_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let native_requests = NativeRequestReceivers {
            bootstrap: native_bootstrap_rx,
            publication: native_publication_rx,
            history: native_history_rx,
            release: native_release_rx,
        };
        let (set_default_colors_tx, set_default_colors_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (screen_tx, screen_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (upgrade_tx, upgrade_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (control_tx, control_rx) = mpsc::channel(super::CONTROL_MAILBOX);
        let (agent_parent_tx, agent_parent_rx) =
            mpsc::channel(phux_agent_session::parent::AGENT_PARENT_MAILBOX);
        let (pwd_tx, pwd_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (process_tx, process_rx) = mpsc::channel(DEFAULT_INPUT_MAILBOX);
        let (resize_tx, resize_rx) = super::ResizeSender::channel(DEFAULT_INPUT_MAILBOX);
        let (consumer_attach_tx, consumer_attach_rx) =
            mpsc::channel::<ConsumerAttachRequest>(DEFAULT_INPUT_MAILBOX);
        let (consumer_detach_tx, consumer_detach_rx) =
            mpsc::channel::<ConsumerDetachRequest>(DEFAULT_INPUT_MAILBOX);
        let (consumer_ack_tx, consumer_ack_rx) =
            mpsc::channel::<ConsumerAckRequest>(DEFAULT_INPUT_MAILBOX);
        let bundle_token = token.clone();
        // A Terminal is a root resource: it has no parent in this program.
        let (core, core_channels) = ResourceCore::new(
            ResourceKind::Terminal,
            None,
            token,
            phux_resource::output_broadcast_capacity(),
        );

        let (pty_rx, pty_tx, pty) =
            initialize_pty(pty_source, cols, rows, hangup.orphan_drain_budget())?;
        let child_facts = ChildFacts::capture(pty.as_ref());
        // R12: the identity a restart reconciles this activation by.
        let proc = pty
            .as_ref()
            .and_then(|p| p.child.process_id())
            .and_then(|pid| i32::try_from(pid).ok())
            .and_then(phux_resource::proc_query::proc_identity);
        let fast_pty = pty.as_ref().map(|pty| std::sync::Arc::clone(&pty.fast));
        let pending_effects = effects::PendingEffects::default();
        Self::install_effects(&mut terminal, &size_report, &pending_effects)?;
        if let Some(tx) = &pty_tx {
            Self::install_pty_writer(
                &mut terminal,
                tx,
                fast_pty.as_ref().map(std::sync::Arc::downgrade),
            )?;
        }

        let actor = Self {
            terminal: RefCell::new(CanonicalTerminal::Plain(Some(terminal))),
            synth: RefCell::new(synth),
            // Initial content may exist; start dirty so the first tick emits.
            terminal_dirty_since_tick: true,
            core,
            process: super::process::TerminalProcess {
                key_enc: RefCell::new(key_enc),
                mouse_enc: RefCell::new(mouse_enc),
                focus_enc: RefCell::new(PerTerminalFocusEncoder::new()),
                paste_enc: RefCell::new(PerTerminalPasteEncoder::new()),
                input_rx,
                encoded_input_rx,
                input_snapshot_tx,
                last_input_at: Cell::new(None),
                last_output_at: Cell::new(None),
                pty_rx,
                pty_tx,
                pty,
                hangup,
                resize_pending: false,
                prompt: effects::PromptTracker::default(),
                child_start_ms: child_facts.start_ms,
                released_child_pid: None,
                exit: None,
                lifecycle: ResourceLifecycle::Running,
            },
            snapshot_rx,
            native_requests,
            publication: super::publication::PublicationOwner::default(),
            set_default_colors_rx,
            screen_rx,
            upgrade_rx,
            control_rx,
            agent_parent_rx,
            pwd_rx,
            process_rx,
            resize_rx,
            consumer_attach_rx,
            consumer_detach_rx,
            consumer_ack_rx,
            pty_burst: Vec::new(),
            event_sink: None,
            last_title: String::new(),
            last_progress: String::new(),
            program_status: super::program_status::ProgramStatus::default(),
            program_status_sink: None,
            resume: super::resume::Resume::default(),
            program_resume: super::program_resume::ProgramResumeScan::default(),
            icon: super::osc_scan::IconScan::default(),
            icon_owed: None,
            program_note_sink: None,
            keep: None,
            agent_detect: None,
            agent_state_sink: None,
            live_session_probe: None,
            agent_session_append: None,
            agent_dirty_since_detect: false,
            occupant_sampled: false,
            agent_start: None,
            last_ask: None,
            ask_retry_owed: false,
            in_output_burst: false,
            output_since_idle_tick: false,
            // The child's real starting directory, not `$HOME`.
            last_known_cwd: RefCell::new(child_facts.cwd),
            cwd_announced: Cell::new(false),
            effects: pending_effects,
            cols,
            rows,
            cell_px: DEFAULT_CELL_PX,
            size_report,
        };
        let facet = TerminalHandle {
            presentation: phux_terminal_api::TerminalEngineFactory::presentation(
                &crate::TerminalEngine,
            ),
            consumer_attach: consumer_attach_tx,
            consumer_detach: consumer_detach_tx,
            consumer_ack: consumer_ack_tx,
            upgrade: upgrade_tx,
            control: control_tx,
            input: input_tx,
            ordered_input: phux_terminal_api::input::InputPort::new(
                crate::ordered_input::EngineInput {
                    encoded: encoded_input_tx,
                    credits: super::InputCreditPool::default(),
                    snapshot: input_snapshot_rx,
                    sizes: resize_tx.waits(),
                    fast: fast_pty.as_ref().map(std::sync::Arc::downgrade),
                },
            ),
            native_bootstrap: native_bootstrap_tx,
            native_publication: native_publication_tx,
            native_history: native_history_tx,
            native_release: native_release_tx,
            snapshot: snapshot_tx,
            set_default_colors: set_default_colors_tx,
            screen: screen_tx,
            pwd: pwd_tx,
            process: process_tx,
            resize: resize_tx,
            cols,
            rows,
        };
        let handle = facet
            .into_resource(actor.core.parent(), core_channels.output)
            .with_companion(phux_agent_session::parent::AgentParent {
                mailbox: agent_parent_tx,
            });
        Ok(TerminalActorBundle {
            actor,
            handle,
            token: bundle_token,
            exit_notify: Some(core_channels.exit_notify),
            proc,
        })
    }

    /// Set the colours that OSC 10 and 11 answer. A program that asked to
    /// hear of a new theme (mode 2031) is told when they change.
    pub(super) fn install_default_colors(
        terminal: &mut GhosttyTerminal<'static>,
        colors: phux_protocol::caps::TerminalDefaultColors,
    ) -> Result<(), TerminalActorError> {
        let rgb = |c: phux_protocol::caps::TerminalColor| {
            Some(libghostty_vt::color::Rgb {
                r: c.r,
                g: c.g,
                b: c.b,
            })
        };
        let (foreground, background) = (rgb(colors.foreground), rgb(colors.background));
        if terminal.default_fg_color()? == foreground && terminal.default_bg_color()? == background
        {
            return Ok(());
        }
        terminal.set_default_fg_color(foreground)?;
        terminal.set_default_bg_color(background)?;
        if terminal.mode(libghostty_vt::mode::Mode::COLOR_SCHEME_REPORT)?
            && let Some(scheme) = color_scheme(terminal)
        {
<<<<<<< HEAD
            // `CSI ? 997 ; 1 n` is the longest there is.
            let mut report = [0; 16];
            let len = scheme.encode(&mut report)?;
            if let Ok(handlers) = terminal.effect_handler_mut::<phux_vt::effects::EffectHandlers>()
                && let Some(write) = &mut handlers.pty_write
            {
                write(&report[..len]);
||||||| bc7a24c38
        use libghostty_vt::color::Rgb as RgbColor;

        terminal.set_default_fg_color(Some(RgbColor {
            r: colors.foreground.r,
            g: colors.foreground.g,
            b: colors.foreground.b,
        }))?;
        terminal.set_default_bg_color(Some(RgbColor {
            r: colors.background.r,
            g: colors.background.g,
            b: colors.background.b,
        }))?;
=======
            // Spelled out here: Blood's engine has no encoder for it.
            let report: &[u8] = match scheme {
                libghostty_vt::report::ColorScheme::Dark => b"\x1b[?997;1n",
                libghostty_vt::report::ColorScheme::Light => b"\x1b[?997;2n",
            };
            if let Ok(handlers) = terminal.effect_handler_mut::<phux_vt::effects::EffectHandlers>()
                && let Some(write) = &mut handlers.pty_write
            {
                write(report);
>>>>>>> origin/BLOOD
            }
        }
        Ok(())
    }

    /// Install libghostty's effect handlers.
    ///
    /// `on_size` answers XTWINOPS size queries from the shared geometry; the
    /// shell-integration callbacks queue [`effects::Effect`]s on `pending`.
    pub(super) fn install_effects(
        terminal: &mut GhosttyTerminal<'static>,
        size_report: &Rc<Cell<SizeReportSize>>,
        pending: &effects::PendingEffects,
    ) -> Result<(), TerminalActorError> {
        phux_vt::effects::update(terminal, |h| {
            let size_report = Rc::clone(size_report);
            h.size = Some(Box::new(move || Some(size_report.get())));
            h.color_scheme = Some(Box::new(color_scheme));
        })?;
        effects::install(terminal, pending)?;
        Ok(())
    }

    /// Route terminal-generated replies (DA, color and status queries, ...)
    /// back to the child. With a fast path they queue on it, so a keystroke
    /// written inline cannot jump ahead of a reply; otherwise they go to the
    /// writer bridge. The callback fires inside `vt_write`, so it only
    /// enqueues, and holds the sender and the fast path weakly: a strong
    /// clone would keep the writer channel open and deadlock `shutdown_pty`'s
    /// join.
    pub(super) fn install_pty_writer(
        terminal: &mut GhosttyTerminal<'static>,
        tx: &mpsc::Sender<EncodedInputRequest>,
        fast: Option<std::sync::Weak<super::fast_pty::PtyFastPath>>,
    ) -> Result<(), TerminalActorError> {
        let writer: phux_vt::effects::PtyWriteFn = if let Some(fast) = fast {
            Box::new(move |bytes| {
                // Writer gone: nobody to reply to.
                if let Some(fast) = fast.upgrade() {
                    let _ = fast.enqueue(EncodedInputRequest::legacy(bytes.to_vec()));
                }
            })
        } else {
            let tx = tx.downgrade();
            Box::new(move |bytes| {
                // Writer gone: nobody to reply to.
                if let Some(tx) = tx.upgrade() {
                    let _ =
                        super::try_send_to_writer(&tx, EncodedInputRequest::legacy(bytes.to_vec()));
                }
            })
        };
        phux_vt::effects::update(terminal, |h| h.pty_write = Some(writer))?;
        Ok(())
    }

    /// Write `bytes` into the terminal before the actor runs (tests,
    /// including integration tests).
    pub fn new_with_seed(
        cols: u16,
        rows: u16,
        bytes: &[u8],
    ) -> Result<TerminalActorBundle, TerminalActorError> {
        let mut bundle = Self::new(cols, rows)?;
        bundle.actor.seed_before_run(bytes);
        Ok(bundle)
    }

    /// Restore engine-owned state before reports and the actor loop start.
    pub(crate) fn seed_before_run(&mut self, bytes: &[u8]) {
        self.terminal.borrow_mut().vt_write(bytes);
        self.restore_program_status();
        self.refresh_title();
        self.publish_input_snapshot();
    }
}

/// Whether the default background is light or dark; `None` before a client
/// has told its colours.
fn color_scheme(terminal: &GhosttyTerminal<'_>) -> Option<libghostty_vt::report::ColorScheme> {
    use libghostty_vt::report::ColorScheme;

    let c = terminal.default_bg_color().ok()??;
    // The weights of ITU-R BT.601, out of 1000.
    let bright = 299 * u32::from(c.r) + 587 * u32::from(c.g) + 114 * u32::from(c.b);
    Some(if bright > 127_500 {
        ColorScheme::Light
    } else {
        ColorScheme::Dark
    })
}

type OptionalPty = (
    Option<mpsc::Receiver<PtyEvent>>,
    Option<mpsc::Sender<EncodedInputRequest>>,
    Option<PtyOwned>,
);

fn initialize_pty(
    source: PtySource,
    cols: u16,
    rows: u16,
    drain_budget: std::time::Duration,
) -> Result<OptionalPty, TerminalActorError> {
    let opened = match source {
        PtySource::None => return Ok((None, None, None)),
        PtySource::Spawn(command) => spawn_pty(command, cols, rows, drain_budget)?,
        PtySource::Adopt {
            master_fd,
            child_pid,
        } => adopt_pty(master_fd, child_pid, drain_budget)?,
        #[cfg(any(test, feature = "test-support"))]
        PtySource::Stub(stub) => (stub.output, stub.input, stub.owned),
    };
    Ok((Some(opened.0), Some(opened.1), Some(opened.2)))
}
