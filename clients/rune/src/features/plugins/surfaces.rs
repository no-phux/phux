//! Plugin sidebar sections and status widgets: loading them off the window's
//! thread when config.toml changes, running each `exec` widget as a
//! separate process on its interval, and the words each widget shows now.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

use phux_config::plugin::PluginWidgetSlot;
use phux_plugin::sidebar::SectionSpec;
use phux_plugin::widgets::{ConfiguredSurfaces, ConfiguredWidget, Runner, WidgetKind, plain_text};

use super::actions::{receive, worker};

/// The least time between looks at config.toml's stamp, in seconds, as the
/// sidebar's views look.
const RECHECK: f64 = 1.5;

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

type Loaded = Result<ConfiguredSurfaces, String>;

pub(crate) struct Surfaces {
    config: PathBuf,
    /// config.toml's stamp at the last load; `None` before the first.
    #[expect(
        clippy::option_option,
        reason = "`None` is never loaded; `Some(None)` loaded with no config.toml"
    )]
    stamp: Option<Option<SystemTime>>,
    /// The app clock at the last look at the stamp.
    checked: f64,
    loading: Option<Receiver<Loaded>>,
    /// The sections to draw, at most `phux_plugin::sidebar::MAX_SECTIONS`.
    pub(crate) sections: Vec<SectionSpec>,
    /// The widgets to draw, left slot first, each in declaration order.
    pub(crate) widgets: Vec<Widget>,
    /// `(index into widgets, line)` from the running commands.
    lines: Option<Receiver<(usize, String)>>,
    /// Dropping it stops every `exec` command and kills its child.
    runner: Option<Runner>,
    /// `Activities::exits` when the sections last asked for a frame.
    exits: u64,
}

impl Default for Surfaces {
    fn default() -> Self {
        Self::at(phux_config_core::loader::config_path())
    }
}

fn stamp(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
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
    /// Surfaces read from the config at `config`.
    pub(crate) const fn at(config: PathBuf) -> Self {
        Self {
            config,
            stamp: None,
            checked: 0.0,
            loading: None,
            sections: Vec::new(),
            widgets: Vec::new(),
            lines: None,
            runner: None,
            exits: 0,
        }
    }

    /// Whether a terminal's last exit code moved since the last look, with
    /// a section declared to show it: no core row draws an exit code, so
    /// nothing else asks for that frame.
    pub(crate) const fn exits_moved(&mut self, exits: u64) -> bool {
        let moved = exits != self.exits;
        self.exits = exits;
        moved && !self.sections.is_empty()
    }

    /// Whether config.toml changed since the last load, or none has run;
    /// the stamp is looked at no more than every [`RECHECK`] seconds.
    pub(crate) fn due(&mut self, clock: f64) -> bool {
        if self.loading.is_some() {
            return false;
        }
        if self.stamp.is_some() && clock - self.checked < RECHECK {
            return false;
        }
        self.checked = clock;
        let now = stamp(&self.config);
        if self.stamp == Some(now) {
            return false;
        }
        self.stamp = Some(now);
        true
    }

    /// Read the configured surfaces on a worker.
    pub(crate) fn load(&mut self, waker: Option<rune::Waker>) -> Result<(), String> {
        let path = self.config.clone();
        let receiver = worker(waker, move || {
            phux_plugin::widgets::configured_surfaces(&path).map_err(|error| error.to_string())
        })?;
        self.loading = Some(receiver);
        Ok(())
    }

    /// Take a finished load and what the widgets printed. True when what is
    /// drawn changed. A config that fails to load keeps what is drawn; the
    /// next save reads again.
    pub(crate) fn pump(&mut self, waker: Option<&rune::Waker>) -> bool {
        let loaded = match receive(&mut self.loading) {
            Some(Ok(surfaces)) => self.install(surfaces, waker.cloned()),
            Some(Err(_)) | None => false,
        };
        loaded | self.take_lines()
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
        // A runner that cannot start leaves its widgets empty, as a
        // command that never ran would.
        if let Ok(runner) = runner {
            self.runner = Some(runner);
            self.lines = Some(receive);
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
