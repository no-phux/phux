use super::{Inbox, Intent};
use crate::{
    attach::{
        driver::{
            terminal::{RawModeGuard, install_panic_hook_once},
            viewport::current_viewport,
        },
        tty_input::TtyInput,
    },
    render::{Theme, overlay::emit_buffer},
    settings::TuiSettings,
};
use phux_client::attach::{AttachError, input::StdinParser};
use ratatui::layout::Rect;
use std::io::{self, IsTerminal, Write};
use tokio::signal::unix::{Signal, SignalKind, signal};

/// A single raw-mode lifetime. Drop before lending the tty to native attach.
pub struct Window {
    _guard: RawModeGuard,
    input: TtyInput,
    parser: StdinParser,
    theme: Theme,
    resize: Signal,
    hup: Signal,
    term: Signal,
    interrupt: Signal,
    suspend: Signal,
    previous: Vec<u8>,
}

impl std::fmt::Debug for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Window").finish_non_exhaustive()
    }
}

impl Window {
    /// Enter the alternate screen on an interactive terminal.
    ///
    /// # Errors
    /// Returns terminal setup errors before reading input.
    pub fn open() -> Result<Self, AttachError> {
        if !io::stdout().is_terminal() {
            return Err(AttachError::NotATty);
        }
        phux_crash::install_terminal_restore_only();
        install_panic_hook_once();
        Ok(Self {
            theme: TuiSettings::load_tolerant().theme,
            resize: signal(SignalKind::window_change())?,
            hup: signal(SignalKind::hangup())?,
            term: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
            suspend: signal(SignalKind::from_raw(rustix::process::Signal::TSTP.as_raw()))?,
            _guard: RawModeGuard::install_with_stdout(&mut io::stdout(), false)?,
            input: TtyInput::open(),
            parser: crate::attach::driver::keyboard::parser(),
            previous: Vec::new(),
        })
    }

    /// Wait for the next external operation, repainting on edits and resize.
    ///
    /// # Errors
    /// Returns terminal read, size or paint failures.
    pub async fn next(&mut self, inbox: &mut Inbox) -> Result<Intent, AttachError> {
        let mut bytes = [0; 8192];
        loop {
            let view = current_viewport()?;
            let area = Rect::new(0, 0, view.cols, view.rows);
            self.draw(inbox, area)?;
            let wait = self.parser.flush_after();
            let events = tokio::select! {
                n = self.input.read(&mut bytes) => {
                    let n = n?;
                    if n == 0 { return Ok(Intent::Quit) }
                    let events = self.parser.feed(&bytes[..n]);
                    crate::attach::cursor_shape::hear_cursor_shape(&mut self.parser);
                    events
                }
                () = tokio::time::sleep(wait.unwrap_or_default()), if wait.is_some() => self.parser.flush(),
                _ = self.resize.recv() => { self.previous.clear(); continue },
                _ = self.term.recv() => return Ok(Intent::Quit),
                _ = self.hup.recv() => return Ok(Intent::Quit),
                _ = self.interrupt.recv() => return Ok(Intent::Quit),
                _ = self.suspend.recv() => return Ok(Intent::Quit),
            };
            // Never apply trailing bytes from one read to a different decision.
            if let Some(intent) = events.into_iter().find_map(|event| inbox.event(event))
                && (super::readable(area) || matches!(intent, Intent::Quit))
            {
                return Ok(intent);
            }
        }
    }

    fn draw(&mut self, inbox: &Inbox, area: Rect) -> io::Result<()> {
        let mut frame = Vec::new();
        emit_buffer(&mut frame, &inbox.paint(area, &self.theme))?;
        if frame != self.previous {
            let mut out = io::stdout().lock();
            out.write_all(&frame)?;
            out.flush()?;
            self.previous = frame;
        }
        Ok(())
    }
}
