//! The window's composition root and its persistent UI/platform state.
//!
//! The runtime does the terminal (replica, reconnect, acknowledged input,
//! history, selection). `connection` owns one client's workspace and request
//! namespace; replacing it leaves window preferences and platform services alone.

use std::cell::Cell;
use std::path::PathBuf;
use std::time::Duration;

use phux_client_core::layout::SplitDir;
use phux_client_runtime::ViewId;
use phux_client_runtime::runtime::PresentationEvidence;
use phux_protocol::ids::ResourceId;
use rune::{Tx, Waker};

use crate::grid::Metrics;
use crate::launch::Resolved;

pub(crate) mod accessibility;
mod agent_forward;
mod arrivals;
mod attach;
pub(crate) mod bare;
mod changes;
pub(crate) use changes::DIFF_SELECTION;
pub(crate) mod chief;
mod clipboard_read;
mod clipboard_write;
mod compat;
pub(crate) mod connection;
mod copy_mode;
mod events;
mod find;
mod fleet;
mod frame;
pub(crate) mod galaxy;
mod home;
mod inbox;
mod input;
pub(crate) mod keep_awake;
mod layout;
pub(crate) mod link;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod link_handlers;
mod links;
pub(crate) mod local_forward;
pub(crate) mod machines;
pub(crate) mod mouse;
pub(crate) mod native_input;
pub(crate) mod news;
pub(crate) mod notice;
pub(crate) mod onboarding;
pub(crate) mod open_url;
mod palette;
mod pending;
mod picks;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod plugin_actions;
pub(crate) use pending::Pending;
mod archived_relaunch;
pub(crate) mod phone;
pub(crate) mod popup;
pub(crate) mod presence;
pub(crate) mod questions;
pub(crate) mod quick;
mod quick_look;
mod reorder;
pub(crate) mod resources;
pub(crate) mod reveal;
mod screenshot;
mod seen;
mod sessions;
mod settings;
mod shown;
mod size_lock;
mod splits;
pub(crate) mod surfaces;
mod tabs;
pub(crate) mod updates;
mod view_intent;
pub(crate) mod views;
pub(crate) mod window_frame;
mod worker;
mod worktree;

pub(crate) use layout::SplitPath;
pub(crate) use notice::{Notice, NoticeKind};
pub(crate) use palette::{CONTEXT_MENU, TAB_MENU, with_menus};
pub(crate) use reorder::{Grab, Lift, Stance};
pub(crate) use settings::Category as SettingsCategory;
pub(crate) use settings::INTERFACE_SIZES;
pub(crate) use tabs::{Renaming, Tab};

/// How long a requested terminal may stay missing from the server's list
/// before the window gives up on it (a spawn's id lands before its listing).
const WANTED_GRACE: Duration = Duration::from_secs(5);

/// Where Rune keeps this app's settings; the bundle identifier.
const PREFS_ID: &str = "sh.phux.rune";

/// The exact frame a view build painted, and the unknown-delivery fence it
/// may clear once Rune reports it drawn.
#[derive(Debug)]
pub struct Painted {
    pub evidence: PresentationEvidence,
}

/// A size this window asked for: a terminal's cells and the cell's device
/// pixels.
type Fitted = ((u16, u16), (u16, u16));

/// Where a spawned terminal goes in the arrangement.
type Placement = Option<(ResourceId, SplitDir)>;

/// Focused resource identity, with a view only for a terminal replica.
#[derive(Debug)]
pub struct Shown {
    pub resource: ResourceId,
    pub view: Option<ViewId>,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent window flags (palette, sidebar, settings, blink, focus), not one state"
)]
pub struct Desk {
    pub connection: connection::Connection,
    /// An action waiting for the user's confirmation.
    pub pending: Option<Pending>,
    pub raw_relaunch: archived_relaunch::Review,
    /// The front toast: what the user was last told, until it expires or
    /// they dismiss it. A terminal opening takes down only what was in
    /// passing. A copy of `toasts`' front for one-line readers; change it
    /// through `say`, `dismiss_notice` and the rest, never directly.
    pub notice: Option<Notice>,
    /// Every toast, newest in front, and the kit stack's state.
    toasts: notice::Toasts,
    /// Typed input the shown terminal turned away, for qualification evidence.
    pub(crate) input_refusals: u64,
    /// State the rune-kit components keep between runs: the open menu and
    /// select.
    /// The system's reduce-transparency and text-size reads.
    pub(crate) accessibility: accessibility::Accessibility,
    /// The command palette, while open, and its field and highlighted row.
    pub palette_open: bool,
    pub palette_query: rune::TextEdit,
    pub palette_picked: usize,
    /// Whether the keyboard has moved the palette's highlight since it
    /// opened: a phone's touch list shows its picked row only then.
    pub palette_keyed: bool,
    /// What the palette lists.
    pub palette_mode: crate::palette::Mode,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) plugins: crate::features::plugins::Plugins,
    /// The theme a live preview stands in for, restored unless one is chosen.
    #[expect(
        clippy::option_option,
        reason = "`None` is no preview; `Some(None)` previews over no theme"
    )]
    theme_before: Option<Option<&'static crate::theme::Theme>>,
    /// The theme last installed on the terminal: a viewed machine's theme
    /// differing from it means the window moved to a host with its own.
    worn: Cell<Option<&'static crate::theme::Theme>>,
    pub sidebar_open: bool,
    /// The sidebar's view, and the groups folded in it.
    pub views: views::Views,
    /// The window's width in points, from the root's last layout; 0 until then.
    pub window_w: f32,
    window_h: f32,
    /// The sidebar shown over the preference in a window too narrow for it.
    pub sidebar_peek: bool,
    /// `display-panes`: the numbered panes, until the next key.
    pub pane_numbers: Vec<ResourceId>,
    /// The tab whose terminals all get what is typed (`sync-panes`).
    pub sync_tab: Option<[u8; 16]>,
    /// The link under the pointer while ⌘ is held.
    pub pointer: links::Pointer,
    /// Everything waiting on you, and the system's view of it.
    pub inbox: inbox::Inbox,
    /// The chief of staff's composer.
    pub chief: chief::Chief,
    /// The fleet as a galaxy, while open.
    pub galaxy: galaxy::Galaxy,
    /// The other machines, watched while the galaxy is open.
    pub(crate) fleet: fleet::Fleet,
    pub settings: settings::Settings,
    /// `config.toml`'s `[rune]` keys, which win over saved choices.
    pub file: phux_config_core::RuneCfg,
    /// `[labs] predictive-echo` (or the `[experimental]` key it replaced):
    /// unset draws typing ahead of the echo on another machine's terminals
    /// only.
    pub(crate) predictive_echo: Option<bool>,
    /// `[developer] mode`: Settings shows Labs.
    pub(crate) developer_mode: bool,
    /// `[labs]` as config.toml holds it; Settings writes it back there.
    pub(crate) labs: phux_config_core::LabsCfg,
    pub settings_open: bool,
    /// First-run onboarding, while open, and what it has learned.
    pub onboarding: onboarding::Onboarding,
    /// What's new, and whether its bell is lit.
    pub news: news::News,
    /// Navigation and search belong to this window, never to stored preferences.
    pub settings_ui: settings::SettingsUi,
    pub updater: updates::Updater,
    pub machines: machines::Machines,
    pub link: link::Link,
    /// How this run started, for moving between machines.
    launch: Resolved,
    waker: Option<Waker>,
    /// Settings that outlive the window: text size, the sidebar.
    prefs: rune::prefs::Prefs,
    /// Directory of the shared first-run step. Tests leave this empty until
    /// they pass a temp directory; production is the server state directory.
    onboarding_dir: Option<PathBuf>,
    /// What every terminal is doing, for the sidebar's marks.
    pub activities: crate::activity::Activities,
    /// The blink phase a blinking cursor shows now, and its fade.
    pub blink_on: bool,
    pub(crate) blink: frame::Blink,
    /// The shown terminal's grid size as last seen, until when (app clock)
    /// the title bar shows it after a window resize, and whether it did.
    size_seen: Option<(u16, u16)>,
    size_until: f64,
    size_was_shown: bool,
    clock: f64,
    /// Bumped by every frame change of the shown terminal, so the view runs.
    pub generation: u64,
    /// Which control has the keyboard instead of the terminal.
    focus: input::focus::Focus,
    /// Putting the chosen family behind Rune's mono slot and refitting.
    font: settings::FontFit,
    /// Window-scoped feature state, one field for every feature
    /// (`src/features/`).
    pub(crate) features: crate::features::Features,
    /// The window's device pixels per point, as the last view build saw it.
    pub scale: Cell<f32>,
    /// The system appearance as the last view build saw it; `None` before.
    pub system_dark: Cell<Option<bool>>,
    /// The window title last set.
    window_title: String,
    pub focused: bool,
    /// The phone form's state, when this window is one.
    pub phone: Option<phone::Phone>,
    /// The bare window: one pane, the terminal UI in it, no chrome.
    pub bare: Option<bare::Bare>,
    /// The quick terminal's own part, when this window is it.
    pub quick: Option<quick::Panel>,
    /// The quick terminal's chord, which the main window registers.
    pub quick_chord: quick::Chord,
    pub native: Option<crate::mobile::Platform>,
}

/// `defaults.attach-session` opens this computer's server unless a flag or
/// link named a session.
fn launch_with_defaults(resolved: &Resolved, remote: bool, attach: Option<String>) -> Resolved {
    let mut launch = resolved.clone();
    if !remote && launch.session.is_none() {
        launch.session = attach.filter(|s| !s.trim().is_empty());
    }
    launch
}

/// Bind `[rune.keys]` and the session order; what was wrong with the keys.
fn apply_file_keys(file: &phux_config_core::RuneCfg) -> Option<String> {
    let key_problems = crate::keys::bind(&file.keys, file.key_defaults != Some(false));
    phux_client_runtime::session_order::set_recent_first(file.recent_first.unwrap_or(false));
    (!key_problems.is_empty()).then(|| format!("[rune.keys] {}", key_problems.join("; ")))
}

impl std::fmt::Debug for Desk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desk")
            .field("shown", &self.shown_resource())
            .finish_non_exhaustive()
    }
}

impl Desk {
    /// The resource the window shows, if any.
    pub fn shown_resource(&self) -> Option<&ResourceId> {
        self.connection.shown.as_ref().map(|shown| &shown.resource)
    }

    #[must_use]
    pub fn new(resolved: &Resolved) -> Self {
        let remembered = (!resolved.aimed)
            .then(|| rune::prefs::Prefs::open(PREFS_ID).get::<String>("machine"))
            .flatten()
            .filter(|machine| !machine.is_empty());
        Self::open(resolved, remembered)
    }

    /// A window with no connection yet; `dial` makes one. `machine` is a
    /// registered remote; `None` is this computer's server.
    fn open(resolved: &Resolved, machine: Option<String>) -> Self {
        // `RUNE_PREFS_DIR` keeps headless runs off the real settings.
        let prefs = rune::prefs::Prefs::open(PREFS_ID);
        Self::with_preferences(resolved, machine, prefs)
    }

    pub(crate) fn with_preferences(
        resolved: &Resolved,
        machine: Option<String>,
        prefs: rune::prefs::Prefs,
    ) -> Self {
        let (config, file_error) = settings::load_file();
        // A config that didn't load is not consent to draw guesses.
        let predictive_echo = match file_error {
            Some(_) => Some(false),
            None => config.predictive_echo(),
        };
        let developer_mode = config.developer.mode;
        crate::perf::show_hud(developer_mode);
        let labs = config.labs.clone();
        let sidebar_views = config.sidebar.clone();
        let launch =
            launch_with_defaults(resolved, machine.is_some(), config.defaults.attach_session);
        let file = config.rune;
        let key_error = apply_file_keys(&file);
        let file_error = file_error.or(key_error);
        let sidebar_open = prefs.get("sidebar_open").unwrap_or(true);
        let views = views::Views::new(sidebar_views, &prefs);
        let settings = settings::Settings::load(&prefs).over(&file);
        let font_due = !settings.font_family.is_empty();
        let mut desk = Self {
            connection: connection::Connection::default(),
            pending: None,
            raw_relaunch: archived_relaunch::Review::default(),
            notice: None,
            toasts: notice::Toasts::default(),
            input_refusals: 0,
            accessibility: accessibility::Accessibility::load(&prefs),
            palette_open: false,
            palette_query: rune::TextEdit::new(""),
            palette_picked: 0,
            palette_keyed: false,
            palette_mode: crate::palette::Mode::All,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            plugins: crate::features::plugins::Plugins::default(),
            theme_before: None,
            worn: Cell::new(None),
            sidebar_open,
            views,
            window_w: 0.0,
            window_h: 0.0,
            sidebar_peek: false,
            pane_numbers: Vec::new(),
            sync_tab: None,
            pointer: links::Pointer::default(),
            inbox: inbox::Inbox::default(),
            chief: chief::Chief::default(),
            galaxy: galaxy::Galaxy::default(),
            fleet: fleet::Fleet::default(),
            settings,
            settings_open: false,
            onboarding: onboarding::Onboarding::default(),
            news: news::News::load(&prefs),
            settings_ui: settings::SettingsUi::default(),
            updater: updates::Updater::new(&prefs, resolved),
            machines: machines::Machines::new(machine, resolved.phux.clone()),
            link: link::Link::default(),
            launch,
            waker: None,
            prefs,
            onboarding_dir: onboarding::default_state_dir(),
            activities: crate::activity::Activities::default(),
            blink_on: true,
            blink: frame::Blink::default(),
            size_seen: None,
            size_until: 0.0,
            size_was_shown: false,
            clock: 0.0,
            generation: 0,
            focus: input::focus::Focus::default(),
            font: settings::FontFit::new(font_due),
            features: crate::features::Features::with_keys(&file),
            scale: Cell::new(2.0),
            system_dark: Cell::new(None),
            window_title: String::new(),
            focused: true,
            phone: None,
            bare: None,
            quick: None,
            quick_chord: quick::Chord::default(),
            native: None,
            predictive_echo,
            developer_mode,
            labs,
            file,
        };
        if let Some(error) = file_error {
            desk.say(NoticeKind::Error, error);
        }
        desk
    }

    /// The view's zoom: the interface size, except on a phone.
    pub fn ui_zoom(&self) -> f32 {
        if self.phone.is_some() {
            return 1.0;
        }
        f32::from(self.settings.interface_size) / 100.0
    }

    /// The terminal's cells. `scale` is the zoomed view's, so the cells are
    /// measured at the window's and carried into the zoom unchanged.
    pub fn metrics(&self) -> Metrics {
        let k = self.ui_zoom();
        Metrics::new(self.settings.font_size, self.scale.get() / k)
            .zoomed(k)
            .features(self.settings.font_features)
    }

    /// Drain the runtime once. True when anything on screen may have changed.
    pub fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        self.clock = clock;
        self.follow_font(tx);
        self.machines.tick_glances(clock, tx);
        self.follow_path(tx);
        let updated = self.tick_views(tx)
            | self.return_keyboard(tx)
            | self.pump_updates(tx)
            | self.finish_document_images()
            | self.finish_document_viewers(tx)
            | self.pump_machines()
            | self.pump_checklist()
            | self.tick_fleet()
            | self.pump_link()
            | self.pump_links()
            | self.pump_forwards()
            | self.finish_screenshot()
            | self.pump_raw_relaunch()
            | self.pump_settings(tx)
            | self.follow_host_theme()
            | self.pump_onboarding(tx)
            | self.follow_accessibility()
            | self.phone_return(tx)
            | self.settle_switcher();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let updated = updated | self.pump_plugins(tx);
        let updated = updated | crate::features::before_poll(self);
        let mut arrived = self.expire_notice(tx);
        let updated = updated | arrived;
        let Some(client) = self.connection.client.clone() else {
            self.animate_arrivals(arrived, false, tx);
            return updated | self.tend_link(tx);
        };
        let epoch = self.connection.view_epoch;
        let keyboard = self.shown_resource().cloned();
        let (news, moved, reshaped) = self.observe(&client, client.take_activity(), tx);
        let mut changed = updated | news | self.take_globals(&client);
        let held = self.connection.reveal.is_some();
        if self.follow_reveal() {
            tx.wake_after(Duration::from_millis(250));
        } else {
            changed |= held && self.connection.reveal.is_none();
        }
        let dictating = self.phone.as_ref().is_some_and(|p| p.dictation.is_some());
        if self.follow_dictation() {
            tx.wake_after(Duration::from_millis(250));
        } else {
            changed |= dictating;
        }
        let rearrange = updated || moved;
        changed |= self.drop_dead_views(&client) | self.tend_popup(&client, tx);
        let opened = self.settle_home(&client) | self.open_wanted(&client);
        changed |= opened;
        let unfocused = self.sync_focus(&client);
        self.title(tx);
        self.handoff();
        if rearrange || opened || self.layout_is_stale() {
            let laid_out = self.refresh_layout(&client);
            changed |= laid_out;
            arrived |= laid_out;
        }
        arrived |= reshaped || self.shown_resource() != keyboard.as_ref();
        self.remember_place(&client);
        self.report_in_view(&client);
        changed |= self.tend_opening(&client, tx);
        self.reveal_active_tab(tx);
        // The replica's news may never come, and a split only waits so long.
        if unfocused || self.splits_waiting() {
            tx.wake_after(Duration::from_millis(250));
        }
        changed |= self.finish_uploads(&client);
        changed |= self.pump_agent(&client);
        changed |= self.take_paths(&client) | self.take_screens();
        changed |= self.take_changes(&client);
        let alerts = self.sync_alerts();
        changed |= alerts | self.tick_inbox(tx);
        arrived |= alerts;
        self.animate_arrivals(arrived, self.connection.view_epoch != epoch, tx);
        changed |= self.tick_open_url(tx);
        changed |= self.tick_galaxy(tx);
        self.expire_closed_tabs(tx);
        // After `open_wanted`, so a pane just shown is followed this poll.
        changed |= crate::features::poll(self, clock, tx);
        self.settle_pointer();
        changed |= self.autoscroll(tx);
        changed |= self.phone_touch_tick(tx);
        self.keep_find();
        self.keep_copy_mode();
        // Also re-snaps cells after a display-scale change.
        self.fit();
        self.wake_phone_fit(tx);
        changed | self.blink(&client, tx) | self.glance_size(&client, tx) | self.tend_link(tx)
    }
}

#[cfg(test)]
mod preferences_tests;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
pub(crate) use fixtures::topology;
