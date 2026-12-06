//! Sidebar/status presentation from the admitted shared catalog generation.
//! Each exec widget runs off-thread on its declared interval; dropping its
//! runner retires only the processes that runner started.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use phux_config::plugin::PluginWidgetSlot;
use phux_plugin::sidebar::SectionSpec;
use phux_plugin::widgets::{ConfiguredSurfaces, ConfiguredWidget, Runner, WidgetKind, plain_text};

/// One widget as the title bar draws it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Widget {
    /// Manifest id of the plugin that declared it.
    pub(crate) plugin: String,
    /// Plugin-local widget id.
    pub(crate) id: String,
    /// What it shows now: plain text, empty until an `exec` run prints.
    pub(crate) text: String,
}

#[derive(Default)]
pub(crate) struct Surfaces {
    /// The sections to draw, at most `phux_plugin::sidebar::MAX_SECTIONS`.
    pub(crate) sections: Vec<SectionSpec>,
    /// The widgets to draw, left slot first, each in declaration order.
    pub(crate) widgets: Vec<Widget>,
    /// `(index into widgets, line)` from the running commands.
    lines: Option<Receiver<(usize, String)>>,
    /// Dropping it stops every `exec` command and kills its child.
    runner: Option<Runner>,
    /// Actual worker-thread start failure, not inferred child health.
    pub(crate) runner_error: Option<String>,
    /// `Activities::exits` when the sections last asked for a frame.
    exits: u64,
}

/// Left, then centre, then right: the order the bar reads in.
const fn order(slot: PluginWidgetSlot) -> u8 {
    match slot {
        PluginWidgetSlot::Left => 0,
        PluginWidgetSlot::Center => 1,
        PluginWidgetSlot::Right => 2,
    }
}

impl Surfaces {
    /// Whether a terminal's last exit code moved since the last look, with
    /// a section declared to show it: no core row draws an exit code, so
    /// nothing else asks for that frame.
    pub(crate) const fn exits_moved(&mut self, exits: u64) -> bool {
        let moved = exits != self.exits;
        self.exits = exits;
        moved && !self.sections.is_empty()
    }

    /// Fold worker output into this catalog generation.
    pub(crate) fn pump(&mut self) -> bool {
        self.take_lines()
    }

    /// Draw `surfaces` from now on: the old commands stop, and each `exec`
    /// widget starts empty until its first run prints. True when what is
    /// drawn changed.
    pub(crate) fn install(
        &mut self,
        surfaces: ConfiguredSurfaces,
        waker: Option<rune::Waker>,
    ) -> bool {
        self.runner = None;
        self.lines = None;
        let mut declared = surfaces.widgets;
        declared.sort_by_key(|widget| order(widget.slot));
        let mut widgets = Vec::new();
        let mut commands = Vec::new();
        let mut owners = Vec::new();
        for ConfiguredWidget {
            plugin, id, kind, ..
        } in declared
        {
            let text = match kind {
                WidgetKind::Exec { command, .. } => {
                    owners.push(widgets.len());
                    commands.push(command);
                    String::new()
                }
                WidgetKind::Text(value) => plain_text(&value),
                // The other kinds read a terminal client's own bar state
                // (its clock, tabs, prefix): Rune has its own for each.
                WidgetKind::Other(_) => continue,
            };
            widgets.push(Widget { plugin, id, text });
        }
        let before = (
            std::mem::replace(&mut self.sections, surfaces.sidebar),
            std::mem::replace(&mut self.widgets, widgets),
        );
        self.run(commands, owners, waker);
        before != (self.sections.clone(), self.widgets.clone())
    }

    /// Start `commands`, the `exec` widgets at `owners` in `widgets`.
    fn run(
        &mut self,
        commands: Vec<phux_plugin::widgets::ExecCommand>,
        owners: Vec<usize>,
        waker: Option<rune::Waker>,
    ) {
        self.runner_error = None;
        if commands.is_empty() {
            return;
        }
        let (send, receive) = channel();
        let runner = Runner::spawn(commands, move |index, line| {
            if send.send((owners[index], line)).is_ok()
                && let Some(wake) = &waker
            {
                wake();
            }
        });
        match runner {
            Ok(runner) => {
                self.runner = Some(runner);
                self.lines = Some(receive);
            }
            Err(error) => self.runner_error = Some(error.to_string()),
        }
    }

    /// Fold in every line printed since the last look.
    fn take_lines(&mut self) -> bool {
        let Some(lines) = &self.lines else {
            return false;
        };
        let mut changed = false;
        loop {
            match lines.try_recv() {
                Ok((at, line)) => {
                    let text = plain_text(&line);
                    if let Some(widget) = self.widgets.get_mut(at)
                        && widget.text != text
                    {
                        widget.text = text;
                        changed = true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.lines = None;
                    break;
                }
            }
        }
        changed
    }
}
