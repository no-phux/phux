use phux_terminal_api::handoff::{EngineCopy, TakeBack, Wants};

use super::{
    ProcessHandoff, PwdRequest, ScreenReply, ScreenRequest, SetDefaultColorsRequest, SnapshotBytes,
    SnapshotRequest, SynthesisError, TerminalActor, TextRequest, warn,
};

impl TerminalActor {
    /// Answer a bounded `SnapshotRequest` with replay bytes and their raw cut.
    pub(super) fn reply_bounded_snapshot(&self, req: SnapshotRequest) {
        let byte_limit = req
            .max_frames
            .checked_sub(2)
            .map(|chunks| chunks.saturating_mul(req.chunk_bytes).min(req.max_bytes))
            .ok_or(crate::grid::SynthesisError::LimitExceeded);
        let snap = byte_limit.and_then(|max_bytes| {
            self.synthesize_with_scrollback_bounded(req.scrollback, max_bytes, req.image_protocols)
        });
        if let Err(err) = &snap {
            warn!(error = %err, "bounded snapshot synthesis failed");
        }
        let _ = req.reply.send(
            snap.map(|mut snapshot| {
                // Its rest is the first of the output after this.
                snapshot.bytes.extend_from_slice(self.unfinished.bytes());
                (snapshot, self.core.seq())
            })
            .map_err(Into::into),
        );
    }

    /// Install a client's reported default palette, then acknowledge.
    pub(super) fn install_client_default_colors(&self, req: SetDefaultColorsRequest) {
        // The run loop takes no request while a capture holds the terminal.
        let result = self
            .changing()
            .try_terminal_mut()
            .map_or(Ok(()), |terminal| {
                Self::install_default_colors(terminal, req.colors)
            });
        if let Err(err) = result {
            warn!(error = %err, "failed to install client default colors");
        }
        let _ = req.reply.send(());
    }

    /// Answer `GET_SCREEN`, falling back to an empty screen of the request's
    /// shape when projection fails.
    pub(super) fn reply_screen_state(&self, req: ScreenRequest) {
        let want_cells = req.cells;
        let reply = match self.screen_state(req.pane, req.scrollback, req.cells, req.format) {
            Ok(screen) => ScreenReply::Projection(Box::new(screen)),
            // Budget refusal must reach the caller typed, not as an empty screen.
            Err(SynthesisError::NoAgentStart) => ScreenReply::NoAgentStart,
            Err(SynthesisError::RenderBudgetExceeded { required, budget }) => {
                ScreenReply::TooLarge {
                    required_bytes: required,
                    budget_bytes: budget,
                }
            }
            Err(err) => {
                warn!(error = %err, "screen projection failed; replying with empty");
                ScreenReply::Projection(Box::new(phux_core::screen::ScreenState {
                    schema_version: phux_core::screen::SCHEMA_VERSION,
                    pane: req.pane,
                    cols: self.cols,
                    rows: self.rows,
                    cursor: None,
                    lines: Vec::new(),
                    scrollback: Vec::new(),
                    // Honour the requested shape: empty cells, not `None`.
                    cells: want_cells.then(Vec::new),
                    ..phux_core::screen::ScreenState::default()
                }))
            }
        };
        let _ = req.reply.send(reply);
    }

    /// Read one block of rows for a search.
    pub(super) fn reply_text_block(&mut self, req: TextRequest) {
        if req.reply.is_closed() {
            return;
        }
        self.terminal.borrow_mut().fill();
        let canonical = self.terminal.borrow();
        let block = canonical.try_terminal().map(|terminal| {
            crate::grid::text_block(terminal, &mut self.row_count, req.up, req.then)
        });
        let block = block.and_then(|block| {
            block
                .inspect_err(|err| warn!(error = %err, "reading rows for a search failed"))
                .ok()
        });
        let _ = req.reply.send(block);
    }

    /// Both screens and every mode, or else a picture, or neither when it is
    /// as the last copy says.
    fn carried(&self, wants: Wants) -> (Option<EngineCopy>, SnapshotBytes) {
        let (is_copied, may_draw) = match wants {
            Wants::Copy { copied } => (copied && self.copied.get(), false),
            Wants::Engine { copied } => (copied && self.copied.get(), true),
            Wants::Picture => (false, true),
        };
        let engine = if is_copied || wants == Wants::Picture {
            None
        } else {
            let mut canonical = self.terminal.borrow_mut();
            canonical.fill();
            (canonical.try_terminal_mut()).and_then(crate::actor::goes_on::whole)
        };
        let nothing = SnapshotBytes {
            cols: self.cols,
            rows: self.rows,
            bytes: Vec::new(),
            scrollback: Vec::new(),
            leaves_out: false,
        };
        if is_copied || !may_draw || engine.is_some() {
            return (engine, nothing);
        }
        let picture = self
            .synthesize_with_scrollback(Some(0))
            .unwrap_or_else(|err| {
                warn!(error = %err, "upgrade snapshot synthesis failed; replying empty");
                nothing
            });
        (engine, picture)
    }

    /// What the next server process needs of this pane: its PTY and what its
    /// engine goes on from.
    pub(in crate::actor) fn handoff(&self, hold: TakeBack, wants: Wants) -> ProcessHandoff {
        let (engine, picture) = self.carried(wants);
        let pty = self.process.pty.as_ref();
        let master_fd = pty.and_then(|p| {
            let master = p.master.lock().ok()?;
            let fd = master.as_raw_fd()?;
            // SAFETY: the master guard keeps `fd` open until `dup`
            // returns an independently owned descriptor.
            let borrowed = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) };
            let duplicate = rustix::io::dup(borrowed)
                .inspect_err(|err| {
                    warn!(
                        error = %err,
                        "upgrade: could not duplicate the PTY master; the server may be out of \
                         file descriptors"
                    );
                })
                .ok();
            drop(master);
            duplicate
        });
        let child_pid = pty
            .and_then(|p| p.child.process_id())
            .and_then(|id| i32::try_from(id).ok());
        let cwd = pty
            .and_then(|p| p.child.process_id())
            .and_then(phux_resource::cwd_query::process_cwd)
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| {
                let last = self.last_known_cwd.borrow().clone();
                (!last.is_empty()).then_some(last)
            });
        let cell_px = (self.cell_px != (0, 0)).then_some(self.cell_px);
        ProcessHandoff {
            master_fd,
            child_pid,
            cols: self.cols,
            rows: self.rows,
            cell_px,
            osc_title: self.live_osc_title(),
            cwd,
            engine,
            vt_replay_bytes: picture.bytes,
            scrollback_bytes: picture.scrollback,
            program_resume_token: self
                .program_resume
                .token()
                .map(phux_terminal_api::handoff::RedactedToken::new),
            program_status: self.program_status.replay(),
            unfinished: self.unfinished.bytes().to_vec(),
            hold,
        }
    }

    /// Answer with the PTY child's live cwd, or `None` (no PTY, no pid, or
    /// the query failed).
    pub(super) fn reply_pane_cwd(&self, req: PwdRequest) {
        let cwd = self
            .process
            .pty
            .as_ref()
            .and_then(|p| p.child.process_id())
            .and_then(phux_resource::cwd_query::process_cwd)
            .map(|p| p.to_string_lossy().into_owned());
        let _ = req.reply.send(cwd);
    }
}
