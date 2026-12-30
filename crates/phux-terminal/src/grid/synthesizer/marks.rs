//! Where a shell marked its prompts, and what was typed at them (OSC 133), as a
//! replay writes it: without the marks nobody can go to an earlier prompt in it.

use super::{
    CellSemanticContent, GhosttyTerminal, Point, PointCoordinate, RowSemanticPrompt, SynthesisError,
};

/// The shell draws its prompt again only if it said so to the terminal itself.
const PROMPT: &str = "\x1b]133;A;redraw=0\x07";
const INPUT: &str = "\x1b]133;B\x07";
const OUTPUT: &str = "\x1b]133;C\x07";

/// A mark and the cell it goes before.
pub(super) struct Mark {
    pub(super) x: u16,
    pub(super) y: usize,
    pub(super) bytes: &'static str,
}

/// What the cells after the last mark are.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Output,
    Prompt,
    Input,
}

impl Part {
    /// What ends it above the screen, whose first row would go on with it.
    pub(super) const fn at_end(self) -> &'static str {
        match self {
            Self::Output => "",
            Self::Prompt | Self::Input => "\x1b[H\x1b]133;C\x07",
        }
    }

    /// The mark that has what a program prints at the cursor be what it is there.
    pub(super) fn at_cursor(
        self,
        terminal: &GhosttyTerminal<'_>,
    ) -> Result<&'static str, SynthesisError> {
        if self == Self::Output {
            return Ok("");
        }
        let y = u32::from(terminal.cursor_y()?);
        let at = terminal.grid_ref(Point::Active(PointCoordinate { x: 0, y }))?;
        Ok(match (at.row()?.semantic_prompt()?, self) {
            (RowSemanticPrompt::None, _) => OUTPUT,
            (_, Self::Prompt) => INPUT,
            _ => "",
        })
    }
}

/// The marks of the rows from `start` up to `end`, in order. There are none
/// before the first prompt there.
pub(super) fn marks(
    terminal: &GhosttyTerminal<'_>,
    space: fn(PointCoordinate) -> Point,
    (start, end): (usize, usize),
) -> Result<(Vec<Mark>, Part), SynthesisError> {
    let cols = terminal.cols()?;
    let at = |x, y| {
        let y = u32::try_from(y).unwrap_or(u32::MAX);
        terminal.grid_ref(space(PointCoordinate { x, y }))
    };
    let mut all = Vec::new();
    let mut part = Part::Output;
    let mut runs_on = false;
    for y in start..end {
        let row = at(0, y)?.row()?;
        let kind = row.semantic_prompt()?;
        let below_wrap = std::mem::replace(&mut runs_on, row.is_wrapped()?);
        // A mark goes to a line of its own.
        if kind == RowSemanticPrompt::Prompt && !below_wrap {
            part = Part::Prompt;
            all.push(Mark {
                x: 0,
                y,
                bytes: PROMPT,
            });
        }
        let next = match (part, kind) {
            (Part::Prompt | Part::Input, RowSemanticPrompt::None) if !below_wrap => Part::Output,
            (Part::Prompt, _) => Part::Input,
            _ => continue,
        };
        for x in 0..cols {
            let cell = at(x, y)?.cell()?;
            let typed = cell.semantic_content()? == CellSemanticContent::Input;
            if !cell.has_text()? || next == Part::Input && !typed {
                continue;
            }
            let (x, bytes) = if next == Part::Input {
                (x, INPUT)
            } else {
                (0, OUTPUT)
            };
            all.push(Mark { x, y, bytes });
            part = next;
            break;
        }
    }
    Ok((all, part))
}
