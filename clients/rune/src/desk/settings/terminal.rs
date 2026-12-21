//! How the terminal's cells look: the contrast text keeps, the padding's
//! colour, the extended palette, the cursor's shape and blink, the line
//! height and weight, and Display P3. Each is a saved choice with
//! `[rune]`'s key laid over it, like every other setting.

use phux_client_runtime::publication::CursorStyle;
use phux_config_core::RuneCfg;
use phux_config_core::rune::{BlinkSpeed, CursorBlink, CursorShape, PaddingColor};
use rune::prefs::Prefs;

use crate::desk::Desk;
use crate::grid::{self, Typography};
use crate::prefs_value;

/// The contrast Settings' switch turns on: ANSI bright black on Solarized
/// Light reads, and well-chosen colours stay exactly as they are.
pub(crate) const CONTRAST_ON: f32 = 3.0;

/// The line heights Settings steps by.
const LINE_STEP: f32 = 0.05;

/// The bar and underline thicknesses Settings' Cursor thickness row steps
/// through, in points; `None` is two of the display's pixels.
pub(crate) const CURSOR_THICKNESSES: [(Option<f32>, &str); 3] =
    [(None, "Thin"), (Some(2.0), "Medium"), (Some(3.0), "Thick")];

/// The weights Settings' Font weight row steps through.
pub(crate) const FONT_WEIGHTS: [(u16, &str); 5] = [
    (300, "Light"),
    (400, "Regular"),
    (500, "Medium"),
    (600, "Semibold"),
    (700, "Bold"),
];

/// The terminal's look, as stored.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches in Settings, not states of one machine"
)]
pub struct Terminal {
    /// Text's least contrast on its background; 1 is off.
    pub min_contrast: f32,
    pub padding: PaddingColor,
    pub extended_palette: bool,
    pub cursor_style: CursorShape,
    pub cursor_blink: CursorBlink,
    /// A bar or underline's points, 0.5 to 4; `None` is two pixels.
    pub cursor_thickness: Option<f32>,
    pub cursor_rounded: bool,
    /// The cursor glides where it moves (never under Reduce Motion).
    pub cursor_smooth: bool,
    /// Line height and cell width; the features are `Settings`' own.
    pub line_height: f32,
    pub cell_width: f32,
    pub font_weight: u16,
    /// Read colours as Display P3, from the next launch.
    pub display_p3: bool,
}

impl Terminal {
    pub(super) fn load(prefs: &Prefs) -> Self {
        Self {
            min_contrast: contrast(prefs.get("minimum_contrast")),
            padding: prefs_value::get::<PaddingColor>(prefs, "padding_color").unwrap_or_default(),
            extended_palette: prefs.get("extended_palette").unwrap_or(true),
            cursor_style: prefs_value::get::<CursorShape>(prefs, "cursor_style")
                .unwrap_or_default(),
            cursor_blink: prefs_value::get::<CursorBlink>(prefs, "cursor_blink")
                .unwrap_or(CursorBlink::Speed(BlinkSpeed::Program)),
            cursor_thickness: prefs.get("cursor_thickness"),
            cursor_rounded: prefs.get("cursor_rounded").unwrap_or(false),
            cursor_smooth: prefs.get("cursor_smooth").unwrap_or(false),
            line_height: prefs
                .get("line_height")
                .unwrap_or(grid::DEFAULT_LINE_HEIGHT),
            cell_width: 0.0,
            font_weight: prefs.get("font_weight").unwrap_or(400),
            display_p3: prefs.get("display_p3").unwrap_or(false),
        }
        .held()
    }

    /// These choices with `file`'s keys laid over them.
    pub(super) fn over(self, file: &RuneCfg) -> Self {
        Self {
            min_contrast: file
                .minimum_contrast
                .map_or(self.min_contrast, |c| contrast(Some(c))),
            padding: file.padding_color.unwrap_or(self.padding),
            extended_palette: file.extended_palette.unwrap_or(self.extended_palette),
            cursor_style: file.cursor_style.unwrap_or(self.cursor_style),
            cursor_blink: file.cursor_blink.unwrap_or(self.cursor_blink),
            cursor_thickness: file.cursor_thickness.or(self.cursor_thickness),
            cursor_rounded: file.cursor_rounded.unwrap_or(self.cursor_rounded),
            cursor_smooth: file.cursor_smooth.unwrap_or(self.cursor_smooth),
            line_height: file.line_height.unwrap_or(self.line_height),
            cell_width: file.cell_width.unwrap_or(self.cell_width),
            font_weight: file.font_weight.unwrap_or(self.font_weight),
            display_p3: file.display_p3.unwrap_or(self.display_p3),
        }
        .held()
    }

    /// Held to the ranges a setting may take.
    fn held(self) -> Self {
        let typography = self.typography("").held();
        Self {
            line_height: typography.line_height,
            cell_width: typography.cell_width,
            font_weight: typography.weight,
            cursor_thickness: (self.cursor_thickness)
                .filter(|points| points.is_finite())
                .map(|points| points.clamp(0.5, 4.0)),
            ..self
        }
    }

    /// The cells' typography, shaped with `features`.
    pub(crate) const fn typography(&self, features: &'static str) -> Typography {
        Typography {
            line_height: self.line_height,
            cell_width: self.cell_width,
            weight: self.font_weight,
            features,
        }
    }

    /// The shape a focused cursor takes over the program's, if any.
    pub(crate) const fn forced_cursor(&self) -> Option<CursorStyle> {
        match self.cursor_style {
            CursorShape::Program => None,
            CursorShape::Block => Some(CursorStyle::Block),
            CursorShape::Bar => Some(CursorStyle::Bar),
            CursorShape::Underline => Some(CursorStyle::Underline),
        }
    }

    /// Each blink phase in milliseconds, a configured one held to 100 to
    /// 2000; `None` never blinks. What the cursor does and Settings says.
    pub(crate) fn blink_millis(&self) -> Option<u16> {
        Some(match self.cursor_blink {
            CursorBlink::Speed(BlinkSpeed::Off) => return None,
            CursorBlink::Speed(BlinkSpeed::Slow) => 900,
            CursorBlink::Speed(BlinkSpeed::Program | BlinkSpeed::Normal) => 600,
            CursorBlink::Speed(BlinkSpeed::Fast) => 350,
            CursorBlink::Millis(ms) => ms.clamp(100, 2000),
        })
    }

    /// Each blink phase in seconds; `None` never blinks.
    pub(crate) fn blink_phase(&self) -> Option<f64> {
        self.blink_millis().map(|ms| f64::from(ms) / 1000.0)
    }

    /// The `[rune]` keys these choices differ from the defaults in, laid
    /// into `table`, so a copied table still loads in an older phux.
    pub(super) fn table(&self, table: &mut RuneCfg) {
        let default = Self::default();
        let changed = |differs: bool| differs.then_some(());
        table.minimum_contrast = changed(self.min_contrast > 1.0).map(|()| self.min_contrast);
        table.padding_color = changed(self.padding != default.padding).map(|()| self.padding);
        table.extended_palette = changed(!self.extended_palette).map(|()| false);
        table.cursor_style =
            changed(self.cursor_style != default.cursor_style).map(|()| self.cursor_style);
        table.cursor_blink =
            changed(self.cursor_blink != default.cursor_blink).map(|()| self.cursor_blink);
        table.cursor_thickness = self.cursor_thickness;
        table.cursor_rounded = changed(self.cursor_rounded).map(|()| true);
        table.cursor_smooth = changed(self.cursor_smooth).map(|()| true);
        table.line_height = changed((self.line_height - default.line_height).abs() > 1e-4)
            .map(|()| self.line_height);
        table.cell_width = changed(self.cell_width.abs() > 1e-4).map(|()| self.cell_width);
        table.font_weight =
            changed(self.font_weight != default.font_weight).map(|()| self.font_weight);
        table.display_p3 = changed(self.display_p3).map(|()| true);
    }
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            min_contrast: 1.0,
            padding: PaddingColor::Auto,
            extended_palette: true,
            cursor_style: CursorShape::Program,
            cursor_blink: CursorBlink::Speed(BlinkSpeed::Program),
            cursor_thickness: None,
            cursor_rounded: false,
            cursor_smooth: false,
            line_height: grid::DEFAULT_LINE_HEIGHT,
            cell_width: 0.0,
            font_weight: 400,
            display_p3: false,
        }
    }
}

/// Whether this launch reads colours as Display P3: macOS only, where the
/// window can open wide-colour; `[rune] display-p3`, else the saved choice.
pub(crate) fn display_p3_at_launch(file: Option<&RuneCfg>) -> bool {
    cfg!(target_os = "macos")
        && file.and_then(|file| file.display_p3).unwrap_or_else(|| {
            Prefs::open(crate::desk::PREFS_ID)
                .get("display_p3")
                .unwrap_or(false)
        })
}

/// A saved or configured minimum contrast, 1 (off) to 21.
fn contrast(ratio: Option<f32>) -> f32 {
    ratio
        .filter(|r| r.is_finite())
        .map_or(1.0, |r| r.clamp(1.0, 21.0))
}

impl Desk {
    /// How this window's grids are coloured: the solved selection (or the
    /// theme's own pair, when it names selected text), bold, the contrast
    /// text keeps, and the cursor's text colour and shape.
    pub(crate) fn grid_ink(&self, t: &crate::ui::Tokens) -> grid::Ink {
        let theme = self.theme();
        let mut selection = t.selection();
        if let Some(fg) = theme
            .and_then(|theme| theme.selection_fg)
            .filter(|_| !t.forced)
        {
            selection.foreground = crate::theme::color(fg);
            if let Some(bg) = theme.and_then(|theme| theme.selection) {
                selection.background = crate::theme::color(bg);
            }
        }
        grid::Ink {
            selection,
            bold: grid::Bold {
                bright: self.file.bold_is_bright == Some(true),
                color: theme.and_then(|theme| theme.bold),
            },
            min_contrast: self.min_contrast(t.increased_contrast),
            cursor_text: theme.and_then(|theme| theme.cursor_text),
            cursor_style: self.settings.terminal.forced_cursor(),
            cursor_thickness: self.settings.terminal.cursor_thickness,
            cursor_rounded: self.settings.terminal.cursor_rounded,
        }
    }

    /// The minimum contrast on screen: the chosen one, raised to WCAG AA
    /// while the system asks for more contrast.
    pub(crate) const fn min_contrast(&self, increased: bool) -> f32 {
        let chosen = self.settings.terminal.min_contrast;
        if increased {
            chosen.max(grid::INCREASED_CONTRAST)
        } else {
            chosen
        }
    }

    pub fn toggle_min_contrast(&mut self) {
        if self.file_managed(self.file.minimum_contrast.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        terminal.min_contrast = if terminal.min_contrast > 1.0 {
            1.0
        } else {
            CONTRAST_ON
        };
        let _ = self.prefs.set("minimum_contrast", &terminal.min_contrast);
        self.generation += 1;
    }

    pub fn next_padding_color(&mut self) {
        if self.file_managed(self.file.padding_color.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        terminal.padding = match terminal.padding {
            PaddingColor::Auto => PaddingColor::Always,
            PaddingColor::Always => PaddingColor::Off,
            PaddingColor::Off => PaddingColor::Auto,
        };
        let _ = self.prefs.set("padding_color", &terminal.padding);
        self.generation += 1;
    }

    /// The extended palette on or off: the runtime's theme is reinstalled,
    /// so every pane repaints.
    pub fn toggle_extended_palette(&mut self) {
        if self.file_managed(self.file.extended_palette.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        terminal.extended_palette = !terminal.extended_palette;
        let _ = self
            .prefs
            .set("extended_palette", &terminal.extended_palette);
        self.apply_theme();
    }

    pub fn next_cursor_style(&mut self) {
        if self.file_managed(self.file.cursor_style.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        terminal.cursor_style = match terminal.cursor_style {
            CursorShape::Program => CursorShape::Block,
            CursorShape::Block => CursorShape::Bar,
            CursorShape::Bar => CursorShape::Underline,
            CursorShape::Underline => CursorShape::Program,
        };
        let _ = self.prefs.set("cursor_style", &terminal.cursor_style);
    }

    pub fn next_cursor_blink(&mut self) {
        if self.file_managed(self.file.cursor_blink.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        let next = match terminal.cursor_blink {
            CursorBlink::Speed(BlinkSpeed::Program) => BlinkSpeed::Off,
            CursorBlink::Speed(BlinkSpeed::Off) => BlinkSpeed::Slow,
            CursorBlink::Speed(BlinkSpeed::Slow) => BlinkSpeed::Normal,
            CursorBlink::Speed(BlinkSpeed::Normal) => BlinkSpeed::Fast,
            CursorBlink::Speed(BlinkSpeed::Fast) | CursorBlink::Millis(_) => BlinkSpeed::Program,
        };
        terminal.cursor_blink = CursorBlink::Speed(next);
        let _ = self.prefs.set("cursor_blink", &terminal.cursor_blink);
        self.restart_blink();
    }

    pub fn next_cursor_thickness(&mut self) {
        if self.file_managed(self.file.cursor_thickness.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        let at = (CURSOR_THICKNESSES.iter()).position(|(t, _)| *t == terminal.cursor_thickness);
        let next = at.map_or(0, |i| (i + 1) % CURSOR_THICKNESSES.len());
        terminal.cursor_thickness = CURSOR_THICKNESSES[next].0;
        let _ = self
            .prefs
            .set("cursor_thickness", &terminal.cursor_thickness);
    }

    pub fn toggle_cursor_rounded(&mut self) {
        if self.file_managed(self.file.cursor_rounded.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        terminal.cursor_rounded = !terminal.cursor_rounded;
        let _ = self.prefs.set("cursor_rounded", &terminal.cursor_rounded);
    }

    pub fn toggle_cursor_smooth(&mut self) {
        if self.file_managed(self.file.cursor_smooth.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        terminal.cursor_smooth = !terminal.cursor_smooth;
        let _ = self.prefs.set("cursor_smooth", &terminal.cursor_smooth);
    }

    /// Step the line height by `steps` of 0.05; the panes refit.
    pub fn step_line_height(&mut self, steps: i32) {
        let now = self.settings.terminal.line_height;
        #[expect(clippy::cast_precision_loss, reason = "a few steps")]
        self.set_line_height(LINE_STEP.mul_add(steps as f32, now));
    }

    pub fn set_line_height(&mut self, height: f32) {
        if self.file_managed(self.file.line_height.is_some()) {
            return;
        }
        // Whole steps, so repeated presses never drift.
        let height = (height / LINE_STEP).round() * LINE_STEP;
        let (low, high) = grid::LINE_HEIGHTS;
        self.settings.terminal.line_height = height.clamp(low, high);
        let _ = (self.prefs).set("line_height", &self.settings.terminal.line_height);
        self.refit();
    }

    pub fn next_font_weight(&mut self) {
        if self.file_managed(self.file.font_weight.is_some()) {
            return;
        }
        let now = self.settings.terminal.font_weight;
        let at = FONT_WEIGHTS.iter().position(|(w, _)| *w == now);
        let next = at.map_or(1, |i| (i + 1) % FONT_WEIGHTS.len());
        self.settings.terminal.font_weight = FONT_WEIGHTS[next].0;
        let _ = (self.prefs).set("font_weight", &self.settings.terminal.font_weight);
        self.refit();
    }

    /// Display P3 is read at launch, with the window's colour space.
    pub fn toggle_display_p3(&mut self) {
        if self.file_managed(self.file.display_p3.is_some()) {
            return;
        }
        let terminal = &mut self.settings.terminal;
        terminal.display_p3 = !terminal.display_p3;
        let _ = self.prefs.set("display_p3", &terminal.display_p3);
        self.say(
            crate::desk::NoticeKind::Info,
            "Display P3 applies the next time Phux opens.",
        );
    }

    /// The cells changed size: every pane refits and repaints.
    fn refit(&mut self) {
        self.connection.fitted.clear();
        self.fit();
        self.generation += 1;
    }
}

#[cfg(test)]
mod tests;
