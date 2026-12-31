//! The last command of a shell that marks its commands (`OSC 133`), read off
//! the grid as the person typed it.

use libghostty_vt::Terminal as GhosttyTerminal;
use libghostty_vt::grid_ref::TrackedGridRef;
use libghostty_vt::point::{Coordinate, Point, Space};
use libghostty_vt::screen::{CellSemanticContent, CellWide, RowSemanticPrompt, Screen};

use phux_resource::proc_query::{self, LineModes};
use phux_terminal_api::agent_detect::Ran;

use super::TerminalActor;
use super::effects::Effect;

/// Rows of one command that are read.
const ROWS: u32 = 16;
/// Rows from the last one up in which a command that was typed ahead is found.
const LOOKED_AT: u32 = 256;
/// Characters of one command that are kept.
const CHARS: usize = 200;

/// Where the shell reads its next command, and what it ran last.
#[derive(Debug, Default)]
pub(super) struct Typed {
    /// Where the input starts. It moves with the text.
    input: Option<TrackedGridRef<'static>>,
    /// Where the last command stands. What is above was run before.
    last: Option<TrackedGridRef<'static>>,
    running: bool,
    ran: Ran,
}

impl Typed {
    /// All that is there was run before.
    pub(super) fn starts_below(&mut self, terminal: &GhosttyTerminal<'static>) {
        self.last = input_start(terminal);
    }

    /// Fold the marks of one write: the last command, when it is another one or
    /// has ended. `terminal` shows what that write left.
    fn observe(&mut self, terminal: &GhosttyTerminal<'static>, effects: &[Effect]) -> Option<Ran> {
        let mut changed = false;
        let mut is_new = false;
        for (n, effect) in effects.iter().enumerate() {
            match effect {
                Effect::InputStart => {
                    self.input = input_start(terminal);
                    is_new = true;
                }
                Effect::CommandStart => {
                    let input = if is_new {
                        // It was typed ahead: the cursor has left its row in
                        // this same write.
                        let is_next_here = effects[n..].contains(&Effect::InputStart);
                        entered_row(terminal, self.last.as_ref(), is_next_here)
                    } else {
                        self.input.take()
                    };
                    let typed = input.as_ref().and_then(|input| typed_at(terminal, input));
                    self.last = input.or_else(|| self.last.take());
                    // A bare Return is no command.
                    self.running = typed.as_deref() != Some("");
                    if self.running {
                        self.ran = Ran {
                            command: typed,
                            exit: None,
                        };
                        changed = true;
                    }
                }
                Effect::CommandEnd { exit_code } if self.running => {
                    self.running = false;
                    self.ran.exit = *exit_code;
                    changed = true;
                }
                _ => {}
            }
        }
        changed.then(|| self.ran.clone())
    }

    /// Whether the shell still reads its line: the cursor has not left it. For one
    /// that does not mark that a command starts.
    fn is_being_typed(&self, terminal: &GhosttyTerminal<'static>) -> Option<bool> {
        if terminal.active_screen().ok()? == Screen::Alternate {
            return None;
        }
        let first = self.input.as_ref()?.point(Space::Screen).ok()??.y;
        let above = terminal
            .total_rows()
            .ok()?
            .checked_sub(terminal.rows().ok()?.into())?;
        let cursor = u32::try_from(above).ok()? + u32::from(terminal.cursor_y().ok()?);
        let mut rows = first..cursor.min(first + ROWS);
        Some(cursor >= first && rows.all(|y| is_wrapped(terminal, y) == Some(true)))
    }

    /// Bytes for the end of a snapshot, which has no marks of its own: they mark
    /// where the line that is being typed starts, and put the cursor back.
    fn start_mark(&self, terminal: &GhosttyTerminal<'static>) -> Option<String> {
        if !self.is_being_typed(terminal)? {
            return None;
        }
        let start = self.input.as_ref()?.point(Space::Active).ok()??;
        let (x, y) = (terminal.cursor_x().ok()?, terminal.cursor_y().ok()?);
        Some(format!(
            "\x1b[{};{}H\x1b]133;B\x1b\\\x1b[{};{}H",
            start.y + 1,
            start.x + 1,
            y + 1,
            x + 1
        ))
    }
}

impl TerminalActor {
    /// The tty's modes. dash reads lines at its prompt, too; there its marks
    /// say that nothing else does.
    pub(super) fn line_modes(&self) -> Option<LineModes> {
        let mut modes = self.master_fd().and_then(proc_query::line_modes)?;
        modes.line &= !self.is_at_prompt();
        Some(modes)
    }

    /// See [`Typed::start_mark`]. Empty when no shell reads a line.
    pub(super) fn input_mark(&self) -> String {
        let canonical = self.terminal.borrow();
        let terminal = canonical.try_terminal();
        terminal
            .and_then(|terminal| self.typed.start_mark(terminal))
            .unwrap_or_default()
    }

    fn is_at_prompt(&self) -> bool {
        let canonical = self.terminal.borrow();
        let terminal = canonical.try_terminal();
        terminal.is_some_and(|terminal| self.typed.is_being_typed(terminal).unwrap_or(false))
    }

    /// Tell the detector which command began, and how one ended.
    pub(super) fn observe_command(&mut self, effects: &[Effect]) {
        let ran = {
            let canonical = self.terminal.borrow();
            canonical
                .try_terminal()
                .and_then(|terminal| self.typed.observe(terminal, effects))
        };
        if let (Some(ran), Some(detector)) = (ran, self.agent_detect.as_mut()) {
            // At its end the shell has the pane again: name it now, not at the
            // next tick.
            self.occupant_sampled &= self.typed.running;
            detector.observe_ran(ran);
        }
    }
}

fn input_start(terminal: &GhosttyTerminal<'static>) -> Option<TrackedGridRef<'static>> {
    let (x, y) = (terminal.cursor_x().ok()?, terminal.cursor_y().ok()?);
    track(terminal, Point::Active(Coordinate { x, y: y.into() }))
}

fn track(terminal: &GhosttyTerminal<'static>, at: Point) -> Option<TrackedGridRef<'static>> {
    terminal.track_grid_ref(at).ok()
}

/// The row where the first command below `last` begins, by the marks of the
/// rows; the last prompt is still being typed at when `is_next_here`. A bare
/// Return is none, unless there is nothing else.
fn entered_row(
    terminal: &GhosttyTerminal<'static>,
    last: Option<&TrackedGridRef<'_>>,
    is_next_here: bool,
) -> Option<TrackedGridRef<'static>> {
    let end = u32::try_from(terminal.total_rows().ok()?).ok()?;
    let last = last.and_then(|last| last.point(Space::Screen).ok()?);
    let below = last.map_or(0, |last| last.y + 1);
    let rows = below.max(end.saturating_sub(LOOKED_AT))..end;
    let is_prompt = |y: &u32| mark_of(terminal, *y) == Some(RowSemanticPrompt::Prompt);
    let mut prompts: Vec<_> = rows.filter(is_prompt).collect();
    if is_next_here {
        prompts.pop();
    }
    let typed = prompts.iter().find_map(|first| input_of(terminal, *first));
    let y = typed.or_else(|| prompts.first().copied())?;
    track(terminal, Point::Screen(Coordinate { x: 0, y }))
}

/// The row of a prompt from `first` on where something was typed.
fn input_of(terminal: &GhosttyTerminal<'_>, first: u32) -> Option<u32> {
    let is_its =
        |y: &u32| *y == first || mark_of(terminal, *y) == Some(RowSemanticPrompt::Continuation);
    let mut its = (first..first + ROWS).take_while(is_its);
    its.find(|y| typed_on(terminal, *y).is_some_and(|row| !row.is_empty()))
}

fn mark_of(terminal: &GhosttyTerminal<'_>, y: u32) -> Option<RowSemanticPrompt> {
    let at = terminal
        .grid_ref(Point::Screen(Coordinate { x: 0, y }))
        .ok()?;
    at.row().ok()?.semantic_prompt().ok()
}

/// What the shell marked as typed from the row of `input` on, on one line.
/// Empty for a bare Return, and `None` when that row
/// is gone.
fn typed_at(terminal: &GhosttyTerminal<'_>, input: &TrackedGridRef<'_>) -> Option<String> {
    if terminal.active_screen().ok()? == Screen::Alternate {
        return None;
    }
    let first = input.point(Space::Screen).ok()??.y;
    let end = u32::try_from(terminal.total_rows().ok()?).ok()?;
    let mut text = String::new();
    for y in first..end.min(first + ROWS) {
        let row = typed_on(terminal, y)?;
        if row.is_empty() || text.chars().count() >= CHARS {
            break;
        }
        text.push_str(&row);
        if !is_wrapped(terminal, y)? {
            text.push(' ');
        }
    }
    Some(text.trim().chars().take(CHARS).collect())
}

/// The marked cells of row `y`, up to the first one that nothing was written
/// to: what stands behind that is a prompt at the right edge.
fn typed_on(terminal: &GhosttyTerminal<'_>, y: u32) -> Option<String> {
    let mut row = String::new();
    let mut cluster = ['\0'; 16];
    for x in 0..terminal.cols().ok()? {
        let at = terminal.grid_ref(Point::Screen(Coordinate { x, y })).ok()?;
        let cell = at.cell().ok()?;
        let typed = cell.semantic_content().ok()? == CellSemanticContent::Input;
        let half = matches!(
            cell.wide().ok()?,
            CellWide::SpacerTail | CellWide::SpacerHead
        );
        if !typed && row.is_empty() || half {
            continue;
        }
        // A cluster that does not fit is no command anyone has to read.
        let len = at.graphemes(&mut cluster).unwrap_or(0);
        if !typed || len == 0 {
            break;
        }
        row.extend(&cluster[..len]);
    }
    Some(row)
}

fn is_wrapped(terminal: &GhosttyTerminal<'_>, y: u32) -> Option<bool> {
    let at = terminal
        .grid_ref(Point::Screen(Coordinate { x: 0, y }))
        .ok()?;
    at.row().ok()?.is_wrapped().ok()
}

#[cfg(test)]
mod tests {
    use super::super::effects::{PendingEffects, install};
    use super::*;

    /// The command and its exit status, for a write that told of one.
    type Told = Option<(Option<String>, Option<i32>)>;

    /// What a shell's writes tell, one after the other.
    fn told(writes: &[&str]) -> Result<Vec<Told>, libghostty_vt::Error> {
        let pending = PendingEffects::default();
        let mut terminal = GhosttyTerminal::new(30, 6)?;
        install(&mut terminal, &pending)?;
        let mut typed = Typed::default();
        let mut fold = |write: &&str| {
            terminal.vt_write(write.as_bytes());
            let ran = typed.observe(&terminal, &pending.take())?;
            Some((ran.command, ran.exit))
        };
        Ok(writes.iter().map(&mut fold).collect())
    }

    #[test]
    fn a_command_is_read_as_it_was_typed_and_ends_with_its_status()
    -> Result<(), libghostty_vt::Error> {
        let prompt = "\x1b]133;A\x07$ \x1b]133;B\x07";
        let ran = "\r\n\x1b]133;C\x07";
        let told = told(&[
            prompt,
            // A prompt at the right edge is not typed.
            "make  t\u{e9}st\x1b[25Gright\x1b[13G",
            // Its first output comes with the mark and scrolls the row away.
            &format!("{ran}1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n"),
            "\x1b]133;D;2\x07",
            prompt,
            // A bare Return is no command, and its end is none's.
            &format!("{ran}\x1b]133;D;0\x07{prompt}"),
            // Longer than a row.
            "echo one two three four five six",
            ran,
            &format!("\x1b]133;D\x07{prompt}"),
        ])?;
        let command = |text: &str, exit| Some((Some(text.to_owned()), exit));
        let long = "echo one two three four five six";
        assert_eq!(
            told,
            [
                None,
                None,
                command("make  t\u{e9}st", None),
                command("make  t\u{e9}st", Some(2)),
                None,
                None,
                None,
                command(long, None),
                command(long, None),
            ]
        );
        Ok(())
    }

    /// Typed while the last command still ran: the prompt, the line and its
    /// start are one write.
    #[test]
    fn a_command_typed_ahead_is_read_too() -> Result<(), libghostty_vt::Error> {
        let prompt = "\x1b]133;A\x07$ \x1b]133;B\x07";
        let ran = "\r\n\x1b]133;C\x07";
        let told = told(&[
            &format!("{prompt}make one{ran}"),
            // Drawn twice, and with its output.
            &format!("\x1b]133;D;0\x07{prompt}\r{prompt}make two{ran}1\r\n2\r\n"),
            // The next prompt is there as well.
            &format!("\x1b]133;D;0\x07{prompt}make three{ran}\x1b]133;D;3\x07{prompt}"),
            &format!("{ran}\x1b]133;D;0\x07{prompt}"),
            // A bare Return, typed ahead.
            &format!("{ran}\x1b]133;D;0\x07{prompt}{ran}\x1b]133;D;0\x07"),
        ])?;
        let command = |text: &str, exit| Some((Some(text.to_owned()), exit));
        assert_eq!(
            told,
            [
                command("make one", None),
                command("make two", None),
                command("make three", Some(3)),
                None,
                None,
            ]
        );
        Ok(())
    }

    /// A command from before never lends its name to one whose line is gone.
    #[test]
    fn a_command_that_wiped_its_line_has_no_name() -> Result<(), libghostty_vt::Error> {
        let prompt = "\x1b]133;A\x07$ \x1b]133;B\x07";
        let ran = "\r\n\x1b]133;C\x07";
        let wiped = "\x1b[H\x1b[2J";
        for next in ["", "\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07"] {
            let told = told(&[
                prompt,
                "make one",
                ran,
                "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n\x1b]133;D;0\x07",
                &format!("{prompt}cleaner{ran}{wiped}{next}"),
            ])?;
            let name = told.last().cloned().flatten().and_then(|(name, _)| name);
            assert_ne!(name.as_deref(), Some("make one"), "{next:?}");
        }
        // A bare Return that no shell marks as a command.
        let told = told(&[&format!(
            "{prompt}make two{ran}\x1b]133;D;0\x07{prompt}\r\n{prompt}"
        )])?;
        assert_eq!(told, [Some((Some("make two".to_owned()), Some(0)))]);
        Ok(())
    }

    /// dash marks its prompt and not that a command starts.
    #[test]
    fn a_line_that_was_entered_is_no_longer_at_the_prompt() -> Result<(), libghostty_vt::Error> {
        let mut terminal = GhosttyTerminal::new(30, 6)?;
        let pending = PendingEffects::default();
        install(&mut terminal, &pending)?;
        let mut typed = Typed::default();
        terminal.vt_write(b"\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07read x");
        assert_eq!(typed.observe(&terminal, &pending.take()), None);
        assert_eq!(typed.is_being_typed(&terminal), Some(true));
        terminal.vt_write(b" and so on, longer than one row is");
        assert_eq!(typed.is_being_typed(&terminal), Some(true));
        terminal.vt_write(b"\r\n");
        assert_eq!(typed.is_being_typed(&terminal), Some(false));
        Ok(())
    }

    /// A client that comes later learns where the line starts.
    #[test]
    fn a_snapshot_is_told_where_the_line_starts() -> Result<(), libghostty_vt::Error> {
        let mut terminal = GhosttyTerminal::new(10, 6)?;
        let pending = PendingEffects::default();
        install(&mut terminal, &pending)?;
        let mut typed = Typed::default();
        terminal.vt_write(b"out\r\n\x1b]133;A\x07$ \x1b]133;B\x07");
        assert_eq!(typed.observe(&terminal, &pending.take()), None);
        terminal.vt_write(b"echo one two\x1b[D");
        let mark = |line, from, to| {
            Some(format!(
                "\x1b[{line};{from}H\x1b]133;B\x1b\\\x1b[{};{}H",
                line + 1,
                to
            ))
        };
        assert_eq!(typed.start_mark(&terminal), mark(2, 3, 4));
        terminal.vt_write(b"\r\n\x1b]133;C\x07");
        let _ = typed.observe(&terminal, &pending.take());
        assert_eq!(typed.start_mark(&terminal), None);
        Ok(())
    }
}
