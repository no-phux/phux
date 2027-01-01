use super::{PtySize, SizeReportSize, TerminalActor, warn};

impl TerminalActor {
    /// Apply a resize to the `Terminal` and the PTY winsize, returning
    /// whether the grid reflowed. A cell-pixel change at the same grid updates
    /// pixel geometry, winsize and input encoding, and nothing is laid out anew.
    pub(in crate::actor) fn handle_resize(
        &mut self,
        cols: u16,
        rows: u16,
        cell_px: Option<(u16, u16)>,
    ) -> bool {
        // libghostty rejects zero dimensions; clamp to 1 like the ATTACH
        // path.
        let cols = cols.max(1);
        let rows = rows.max(1);
        // A failed ioctl stays pending and retries.
        if cols == self.cols && rows == self.rows && cell_px.is_none_or(|cell| cell == self.cell_px)
        {
            self.apply_pty_resize();
            return false;
        }
        // Laid out at the new size, a row that was broken for the old one
        // would be written over.
        self.take_in_queued_output();
        // Sticky cell size: see the `ResizeRequest::cell_px` doc.
        let (cell_w, cell_h) = cell_px.unwrap_or(self.cell_px);

        // Pixel dimensions are `cells x cell size`, always nonzero.
        let applied = {
            let mut term = self.changing();
            if let Err(err) = term.resize(cols, rows, u32::from(cell_w), u32::from(cell_h)) {
                warn!(?err, cols, rows, "terminal resize failed");
                return false;
            }
            // Cache what libghostty settled on, not the request.
            term.try_terminal().map_or((cols, rows), |t| {
                (t.cols().unwrap_or(cols), t.rows().unwrap_or(rows))
            })
        };
        if applied == (self.cols, self.rows) {
            self.install_cell_px(cell_w, cell_h);
            return false;
        }
        if let Some(pty) = &self.process.pty {
            pty.fast.begin_reflow();
        }
        self.cols = applied.0;
        self.rows = applied.1;
        self.install_cell_px(cell_w, cell_h);
        self.owe_packing();
        // A reflow may move what the detector reads.
        self.agent_dirty_since_detect = true;
        true
    }

    /// Record a cell size for winsize, XTWINOPS, and mouse encoding, and
    /// push it to the kernel. Does not touch the grid.
    fn install_cell_px(&mut self, cell_w: u16, cell_h: u16) {
        self.cell_px = (cell_w, cell_h);
        self.size_report.set(SizeReportSize {
            rows: self.rows,
            columns: self.cols,
            cell_width: u32::from(cell_w),
            cell_height: u32::from(cell_h),
        });
        self.publish_input_snapshot();
        self.process.resize_pending = true;
        self.apply_pty_resize();
    }

    /// A failed kernel resize is not a settled no-op. A later identical
    /// request retries only the ioctl.
    fn apply_pty_resize(&mut self) {
        if !self.process.resize_pending {
            return;
        }
        let Some(pty) = &self.process.pty else {
            self.process.resize_pending = false;
            return;
        };
        let (cell_w, cell_h) = self.cell_px;
        let size = PtySize {
            rows: self.rows,
            cols: self.cols,
            pixel_width: self.cols.saturating_mul(cell_w),
            pixel_height: self.rows.saturating_mul(cell_h),
        };
        let Ok(master) = pty.master.lock() else {
            warn!("pty resize master lock poisoned");
            return;
        };
        match master.resize(size) {
            Ok(()) => self.process.resize_pending = false,
            Err(err) => warn!(
                ?err,
                cols = self.cols,
                rows = self.rows,
                "pty resize ioctl failed"
            ),
        }
    }
}
