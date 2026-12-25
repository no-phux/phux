use super::{
    ConsumerReference, Dirty, GhosttyTerminal, ReferenceCursorMode, RenderWalk, RowEnd, RowTail,
    SnapshotBytes, SnapshotSynthesizer, SynthesisError, TerminalGeneration, assemble_diff,
    emit_epilogue, emit_screen_mode, fresh_render_trio, grid_dims, render_row_body,
    walk_viewport_rows,
};

impl<'alloc> SnapshotSynthesizer<'alloc> {
    /// Synthesize one consumer's incremental diff against its own
    /// [`ConsumerReference`].
    ///
    /// libghostty's `RenderState::update` consumes the shared terminal's dirty
    /// bits, so with N consumers on one pane only the first would see changes.
    /// This compares rendered row bodies against the per-consumer reference
    /// instead, so each consumer gets a correct diff regardless of the others.
    ///
    /// A non-empty diff advances `reference` before returning (emit-once). An
    /// empty body means the viewport is byte-identical to the reference.
    pub fn synthesize_against_reference(
        &mut self,
        terminal: &GhosttyTerminal<'alloc>,
        reference: &mut ConsumerReference,
    ) -> Result<SnapshotBytes, SynthesisError> {
        // Single-consumer wrapper; `tick_emit` calls `prepare_tick` +
        // `diff_consumer` directly so N consumers share one render.
        let (cols, rows_n, live_cm) = self.prepare_tick(terminal)?;
        Ok(self.diff_consumer(cols, rows_n, live_cm, reference))
    }

    /// The generation every pooled walk passes to [`RenderPool::begin`],
    /// bumped first (forcing a rebuild) if a foreign walk drained the
    /// terminal's dirty bits since the last pooled walk. Every pooled reader
    /// goes through here so none serves stale rows; only
    /// [`Self::prepare_tick`] clears the dirty flags a walk accumulates.
    pub(super) const fn pool_walk_generation(&mut self) -> TerminalGeneration {
        if self.foreign_walk.replace(false) {
            self.pool_generation = self.pool_generation.wrapping_add(1);
        }
        self.pool_generation
    }

    /// Render the grid once per tick into the shared `tick_*` buffers and
    /// return `(cols, rows, live_cm)`. Each consumer's
    /// [`Self::diff_consumer`] then diffs against them, so N consumers cost
    /// one render and one set of cursor/mode FFI reads.
    ///
    /// Only rows the pooled render state rebuilt since the last tick are
    /// re-rendered; the rest keep last tick's bodies, which are byte-identical
    /// because a clean row's cached cells are unchanged. A full render runs
    /// instead whenever that cannot be trusted: the first tick, a pool rebuild
    /// (geometry change, or a foreign walk drained the dirty bits), a
    /// libghostty full redraw (screen switch, viewport move, palette or other
    /// terminal-wide change), or a previous tick that failed midway.
    pub(crate) fn prepare_tick(
        &mut self,
        terminal: &GhosttyTerminal<'alloc>,
    ) -> Result<(u16, u16, ReferenceCursorMode), SynthesisError> {
        let span = tracing::debug_span!(
            "prepare_tick",
            full = tracing::field::Empty,
            rendered_rows = tracing::field::Empty,
        )
        .entered();
        let generation = self.pool_walk_generation();
        let RenderWalk {
            snapshot,
            rows,
            cells,
        } = self.pool.begin(terminal, generation)?;
        let (cols, rows_n) = grid_dims(&snapshot)?;
        let dirty = snapshot.dirty()?;
        let rows_usize = usize::from(rows_n);
        let full = !self.tick_rows_valid
            || dirty == Dirty::Full
            || self.tick_cols != cols
            || self.tick_rows.len() != rows_usize;
        span.record("full", full);

        // Invalid until every dirty row is rendered and its flag cleared: an
        // error below leaves a partial state the next tick must not trust.
        self.tick_rows_valid = false;
        if full {
            // Clear every in-range buffer so a row the iterator skips cannot
            // leave stale content from a prior tick.
            self.tick_rows.resize_with(rows_usize, Vec::new);
            for body in &mut self.tick_rows {
                body.clear();
            }
            self.tick_tails.resize_with(rows_usize, RowTail::default);
        }
        let mut rendered_rows: usize = 0;
        if full || dirty != Dirty::Clean {
            // Fresh pen per row keeps each row body self-contained and
            // comparable across ticks.
            let (tick_rows, tails) = (&mut self.tick_rows, &mut self.tick_tails);
            // A changed row that wraps, or wrapped, re-renders the row below,
            // whose bytes replay its last glyph (see `render_row_body`).
            let mut above_changed = false;
            walk_viewport_rows(rows, &snapshot, rows_n, |row_index, row| {
                let dirty = full || row.dirty()?;
                if !dirty && !above_changed {
                    return Ok(());
                }
                let i = usize::from(row_index);
                let (done, rest) = tails.split_at_mut(i);
                let tail = &mut rest[0];
                let (was_end, was_col, was_glyph) =
                    (tail.end, tail.col, std::mem::take(&mut tail.glyph));
                let body = &mut tick_rows[i];
                body.clear();
                render_row_body(cells, row, (row_index, cols), done.last(), body, tail)?;
                above_changed = dirty
                    && (was_end, tail.end) != (RowEnd::Stops, RowEnd::Stops)
                    && (was_end, was_col, was_glyph.as_slice())
                        != (tail.end, tail.col, tail.glyph.as_slice());
                if dirty {
                    row.set_dirty(false)?;
                }
                rendered_rows += 1;
                Ok(())
            })?;
        }
        span.record("rendered_rows", rendered_rows);
        #[cfg(test)]
        {
            self.last_rendered_rows = rendered_rows;
        }
        // The global flag is independent of the row flags cleared above.
        snapshot.set_dirty(Dirty::Clean)?;
        self.tick_cols = cols;
        self.tick_rows_valid = true;

        // Cursor/mode + epilogue + screen toggle: consumer-independent, so
        // capture/precompute them once while the snapshot is live.
        let live_cm = ReferenceCursorMode::capture(&snapshot, terminal)?;
        self.tick_epilogue.clear();
        emit_epilogue(&mut self.tick_epilogue, &snapshot, terminal)?;
        self.tick_screen_toggle.clear();
        emit_screen_mode(&mut self.tick_screen_toggle, terminal)?;
        Ok((cols, rows_n, live_cm))
    }

    /// Record that the canonical terminal experienced a full-screen
    /// invalidation (such as a resize reflow), so every consumer's next diff
    /// repaints in full even if a foreign walk drains dirty bits before the
    /// next tick or dimensions return to their previous values.
    pub const fn note_full_redraw(&mut self) {
        self.full_redraw_epoch = self.full_redraw_epoch.wrapping_add(1);
    }

    /// Record that `terminal` was walked through a render state other than
    /// the pool. That walk drained the terminal's dirty bits, so the pool's
    /// cached rows may be stale; the next [`Self::prepare_tick`] rebuilds the
    /// pool and renders in full.
    pub(crate) fn note_foreign_walk(&self) {
        self.foreign_walk.set(true);
    }

    /// Diff one consumer against the shared tick buffers from
    /// [`Self::prepare_tick`], advancing its reference (emit-once). An empty
    /// body means the consumer is already current.
    pub(crate) fn diff_consumer(
        &self,
        cols: u16,
        rows_n: u16,
        live_cm: ReferenceCursorMode,
        reference: &mut ConsumerReference,
    ) -> SnapshotBytes {
        let span = tracing::debug_span!(
            "diff_consumer",
            changed_row_count = tracing::field::Empty,
            out_bytes = tracing::field::Empty,
        )
        .entered();
        // A dimension change, alt-screen switch, or full-redraw epoch change
        // invalidates the consumer's visible buffer, so every row must repaint
        // even when its bytes happen to match a row from the prior state.
        let geometry_changed = reference.cols != cols || reference.rows != rows_n;
        if geometry_changed {
            reference.reset_geometry(cols, rows_n);
        }
        let epoch_changed = reference.full_redraw_epoch != self.full_redraw_epoch;
        let screen_switched = reference.cursor_mode.alt_screen_set() != live_cm.alt_screen_set();
        let repaint_all = geometry_changed || epoch_changed || screen_switched;

        // Clone changed rows into the reference: `tick_rows` is shared with
        // the other consumers this tick.
        {
            let ConsumerReference {
                rows_body,
                changed_scratch: changed,
                ..
            } = &mut *reference;
            changed.clear();
            for (idx, (rendered, stored)) in
                self.tick_rows.iter().zip(rows_body.iter_mut()).enumerate()
            {
                if repaint_all || *stored != *rendered {
                    stored.clear();
                    stored.extend_from_slice(rendered);
                    changed.push(u16::try_from(idx).unwrap_or(u16::MAX));
                }
            }
        }

        let cursor_mode_changed = reference.cursor_mode != live_cm;
        if reference.changed_scratch.is_empty() && !cursor_mode_changed && !epoch_changed {
            span.record("changed_row_count", 0_usize);
            span.record("out_bytes", 0_usize);
            return SnapshotBytes {
                cols,
                rows: rows_n,
                bytes: Vec::new(),
                scrollback: Vec::new(),
                leaves_out: false,
            };
        }
        let changed_row_count = reference.changed_scratch.len();

        // Screen toggle first, and only on this consumer's alt-screen
        // transition, so content lands on the right buffer.
        let toggle: &[u8] = if reference.cursor_mode.alt_screen_set() == live_cm.alt_screen_set() {
            &[]
        } else {
            &self.tick_screen_toggle
        };
        let out = assemble_diff(
            toggle,
            &reference.changed_scratch,
            &reference.rows_body,
            &self.tick_epilogue,
        );
        reference.cursor_mode = live_cm;
        reference.full_redraw_epoch = self.full_redraw_epoch;

        span.record("changed_row_count", changed_row_count);
        span.record("out_bytes", out.len());
        SnapshotBytes {
            cols,
            rows: rows_n,
            bytes: out,
            scrollback: Vec::new(),
            leaves_out: false,
        }
    }

    /// Prime `reference` to the current `terminal` state without emitting
    /// bytes, so the first diff after attach reports only later changes.
    #[allow(
        clippy::needless_pass_by_ref_mut,
        reason = "`&mut self` is retained for semver compatibility of this externally visible method"
    )]
    pub fn prime_reference(
        &mut self,
        terminal: &GhosttyTerminal<'alloc>,
        reference: &mut ConsumerReference,
    ) -> Result<(), SynthesisError> {
        // The attach snapshot just walked with a fresh render state and
        // consumed the terminal's dirty bits, so the pool may hold older
        // rows. Prime from another fresh walk to match the snapshot's cut;
        // the next tick rebuilds the pool for the same reason.
        self.note_foreign_walk();
        let (mut render_state, mut rows, mut cells) = fresh_render_trio()?;
        let snapshot = render_state.update(terminal)?;
        let (cols, rows_n) = grid_dims(&snapshot)?;
        reference.reset_geometry(cols, rows_n);

        let mut above = RowTail::default();
        walk_viewport_rows(&mut rows, &snapshot, rows_n, |row_index, row| {
            let mut body: Vec<u8> = Vec::with_capacity(usize::from(cols));
            let mut tail = RowTail::default();
            render_row_body(
                &mut cells,
                row,
                (row_index, cols),
                Some(&above),
                &mut body,
                &mut tail,
            )?;
            reference.rows_body[usize::from(row_index)] = body;
            above = tail;
            Ok(())
        })?;
        reference.cursor_mode = ReferenceCursorMode::capture(&snapshot, terminal)?;
        reference.full_redraw_epoch = self.full_redraw_epoch;
        Ok(())
    }
}
