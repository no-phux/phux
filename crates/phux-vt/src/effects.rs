//! Closure-backed libghostty effect handlers that compose.
//!
//! libghostty-vt takes one effect-handler type per terminal, and registering
//! one replaces whatever was registered before. phux installs its effects
//! from several places (the actor's size and shell-integration hooks, the
//! PTY reply writer, the client engine's bell and clipboard hooks), so each
//! of them edits the shared [`EffectHandlers`] through [`update`], which
//! re-registers exactly the effects that have a closure.

use libghostty_vt::Terminal;
use libghostty_vt::effect::{
    ClipboardWrite, DesktopNotification, OnBell, OnClipboardWrite, OnColorScheme,
    OnDesktopNotification, OnProgramStatus, OnProgressReport, OnPtyWrite, OnSemanticPrompt, OnSize,
    ProgramStatus, ProgressReport, Replied, SemanticPrompt,
};
use libghostty_vt::report::{ColorScheme, SizeReportSize};

/// A reply to the PTY (DA, mode and status queries, and similar).
pub type PtyWriteFn = Box<dyn for<'t> FnMut(&'t [u8])>;
/// The answer to an XTWINOPS size query, or `None` to report nothing.
pub type SizeFn = Box<dyn FnMut() -> Option<SizeReportSize>>;
/// The answer to `CSI ? 996 n`, whether the colours are light or dark.
pub type ColorSchemeFn = Box<dyn FnMut(&Terminal<'_>) -> Option<ColorScheme>>;
/// A clipboard write, which must be answered before returning.
pub type ClipboardWriteFn = Box<dyn for<'t> FnMut(ClipboardWrite<'t>) -> Replied>;
/// An OSC 133 semantic prompt step.
pub type SemanticPromptFn = Box<dyn for<'t> FnMut(SemanticPrompt<'t>)>;
/// An OSC 9;4 progress report.
pub type ProgressReportFn = Box<dyn for<'t> FnMut(ProgressReport<'t>)>;
/// A valid OSC 7501 program status report.
pub type ProgramStatusFn = Box<dyn for<'t> FnMut(ProgramStatus<'t>)>;
/// An OSC 9 or OSC 777 desktop notification.
pub type DesktopNotificationFn = Box<dyn for<'t> FnMut(DesktopNotification<'t>)>;

/// The effects phux handles, each enabled only while it has a closure.
#[derive(Default)]
pub struct EffectHandlers {
    /// [`OnPtyWrite`].
    pub pty_write: Option<PtyWriteFn>,
    /// [`OnBell`].
    pub bell: Option<Box<dyn FnMut()>>,
    /// [`OnSize`].
    pub size: Option<SizeFn>,
    /// [`OnColorScheme`].
    pub color_scheme: Option<ColorSchemeFn>,
    /// [`OnClipboardWrite`].
    pub clipboard_write: Option<ClipboardWriteFn>,
    /// [`OnSemanticPrompt`].
    pub semantic_prompt: Option<SemanticPromptFn>,
    /// [`OnProgressReport`].
    pub progress_report: Option<ProgressReportFn>,
    /// [`OnProgramStatus`].
    pub program_status: Option<ProgramStatusFn>,
    /// [`OnDesktopNotification`].
    pub desktop_notification: Option<DesktopNotificationFn>,
}

impl std::fmt::Debug for EffectHandlers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EffectHandlers")
            .field("pty_write", &self.pty_write.is_some())
            .field("bell", &self.bell.is_some())
            .field("size", &self.size.is_some())
            .field("color_scheme", &self.color_scheme.is_some())
            .field("clipboard_write", &self.clipboard_write.is_some())
            .field("semantic_prompt", &self.semantic_prompt.is_some())
            .field("progress_report", &self.progress_report.is_some())
            .field("program_status", &self.program_status.is_some())
            .field("desktop_notification", &self.desktop_notification.is_some())
            .finish()
    }
}

/// Edit `terminal`'s handlers with `edit` and register the result.
///
/// Handlers set by earlier calls are kept unless `edit` replaces them.
///
/// # Errors
///
/// Returns libghostty's error when an effect cannot be registered.
pub fn update(
    terminal: &mut Terminal<'_>,
    edit: impl FnOnce(&mut EffectHandlers),
) -> Result<(), libghostty_vt::Error> {
    let mut handlers = terminal
        .effect_handler_mut::<EffectHandlers>()
        .map_or_else(|_| EffectHandlers::default(), std::mem::take);
    edit(&mut handlers);
    register(terminal, handlers)
}

fn register(
    terminal: &mut Terminal<'_>,
    handlers: EffectHandlers,
) -> Result<(), libghostty_vt::Error> {
    let EffectHandlers {
        pty_write,
        bell,
        size,
        color_scheme,
        clipboard_write,
        semantic_prompt,
        progress_report,
        program_status,
        desktop_notification,
    } = &handlers;
    let enabled = [
        pty_write.is_some(),
        bell.is_some(),
        size.is_some(),
        color_scheme.is_some(),
        clipboard_write.is_some(),
        semantic_prompt.is_some(),
        progress_report.is_some(),
        program_status.is_some(),
        desktop_notification.is_some(),
    ];
    let mut effects = terminal.register_effects(handlers)?;
    let [
        pty_write,
        bell,
        size,
        color_scheme,
        clipboard_write,
        semantic_prompt,
        progress_report,
        program_status,
        desktop_notification,
    ] = enabled;
    if pty_write {
        effects = effects.with_on_pty_write()?;
    }
    if bell {
        effects = effects.with_on_bell()?;
    }
    if size {
        effects = effects.with_on_size()?;
    }
    if color_scheme {
        effects = effects.with_on_color_scheme()?;
    }
    if clipboard_write {
        effects = effects.with_on_clipboard_write()?;
    }
    if semantic_prompt {
        effects = effects.with_on_semantic_prompt()?;
    }
    if progress_report {
        effects = effects.with_on_progress_report()?;
    }
    if program_status {
        effects = effects.with_on_program_status()?;
    }
    if desktop_notification {
        effects.with_on_desktop_notification()?;
    }
    Ok(())
}

impl OnPtyWrite for EffectHandlers {
    fn on_pty_write<'t>(&mut self, _terminal: &'t Terminal<'_>, data: &'t [u8]) {
        if let Some(f) = &mut self.pty_write {
            f(data);
        }
    }
}

impl OnBell for EffectHandlers {
    fn on_bell(&mut self, _terminal: &Terminal<'_>) {
        if let Some(f) = &mut self.bell {
            f();
        }
    }
}

impl OnSize for EffectHandlers {
    fn on_size(&mut self, _terminal: &Terminal<'_>) -> Option<SizeReportSize> {
        self.size.as_mut().and_then(|f| f())
    }
}

impl OnColorScheme for EffectHandlers {
    fn on_color_scheme(&mut self, terminal: &Terminal<'_>) -> Option<ColorScheme> {
        self.color_scheme.as_mut().and_then(|f| f(terminal))
    }
}

impl OnClipboardWrite for EffectHandlers {
    fn on_clipboard_write<'t>(
        &mut self,
        _terminal: &'t Terminal<'_>,
        write: ClipboardWrite<'t>,
    ) -> Replied {
        match &mut self.clipboard_write {
            Some(f) => f(write),
            // Registered only with a closure; refuse rather than drop it.
            None => write
                .reply(Err(libghostty_vt::effect::ClipboardWriteError::Denied))
                .finish(),
        }
    }
}

impl OnSemanticPrompt for EffectHandlers {
    fn on_semantic_prompt<'t>(&mut self, _terminal: &'t Terminal<'_>, report: SemanticPrompt<'t>) {
        if let Some(f) = &mut self.semantic_prompt {
            f(report);
        }
    }
}

impl OnProgressReport for EffectHandlers {
    fn on_progress_report<'t>(&mut self, _terminal: &'t Terminal<'_>, notif: ProgressReport<'t>) {
        if let Some(f) = &mut self.progress_report {
            f(notif);
        }
    }
}

impl OnProgramStatus for EffectHandlers {
    fn on_program_status<'t>(&mut self, _terminal: &'t Terminal<'_>, report: ProgramStatus<'t>) {
        if let Some(f) = &mut self.program_status {
            f(report);
        }
    }
}

impl OnDesktopNotification for EffectHandlers {
    fn on_desktop_notification<'t>(
        &mut self,
        _terminal: &'t Terminal<'_>,
        notif: DesktopNotification<'t>,
    ) {
        if let Some(f) = &mut self.desktop_notification {
            f(notif);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn later_updates_keep_earlier_handlers() -> Result<(), libghostty_vt::Error> {
        let replies = Rc::new(RefCell::new(Vec::new()));
        let bells = Rc::new(RefCell::new(0));
        let mut terminal = Terminal::new(20, 2)?;
        update(&mut terminal, |h| {
            let replies = Rc::clone(&replies);
            h.pty_write = Some(Box::new(move |bytes| {
                replies.borrow_mut().extend_from_slice(bytes);
            }));
        })?;
        update(&mut terminal, |h| {
            let bells = Rc::clone(&bells);
            h.bell = Some(Box::new(move || *bells.borrow_mut() += 1));
        })?;
        terminal.vt_write(b"\x07\x1b[5n");
        assert_eq!(*bells.borrow(), 1);
        assert_eq!(&*replies.borrow(), b"\x1b[0n");
        Ok(())
    }
}
