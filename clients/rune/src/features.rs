//! Feature-owned state, presentation, and views, and the registry the shell
//! reaches them through.
//!
//! Each feature under `src/features/` implements [`Feature`] for the seams
//! it uses and is listed once in [`ALL`]. The shell asks the free functions
//! here at each seam and never names a feature (DEVELOP.md, "Shape").

use std::collections::HashSet;

use phux_client_runtime::Client;
use phux_client_runtime::control::{AgentSessionDescriptor, Event};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::CommandResult;
use rune::{Cx, El, KeyEvent, TextEdit, Tx, Waker};

use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::Item;
use crate::ui::tokens::Tokens;

pub(crate) mod changes;
pub(crate) mod chat;
pub(crate) mod lua;
pub(crate) mod opencode;
pub(crate) mod opened;
pub(crate) mod plugins;
mod runtime;
pub(crate) mod scenes;
pub(crate) mod secure_input;
pub(crate) mod status_item;

pub(crate) use runtime::{on_rest, root, set_display_hz, sync_view_env};

/// Every feature, in the order each seam asks them: where one answer is
/// wanted (a pane, the keyboard, a sheet) the first feature to give one
/// wins.
const ALL: &[&dyn Feature] = &[
    &opencode::Hooks,
    &plugins::Hooks,
    &plugins::ui::Hooks,
    &changes::Hooks,
    &opened::Hooks,
    &status_item::Hooks,
    &lua::Hooks,
    &secure_input::Hooks,
    &scenes::Hooks,
    &chat::Hooks,
];

/// One feature's hooks into the window. Every method answers as the window
/// does without the feature, so a feature implements only the seams it
/// uses, and keeps its own `cfg` gates behind them.
pub(crate) trait Feature {
    /// Window-local admission/retirement before a client is required. This also
    /// runs disconnected, so an old presentation cannot borrow a successor.
    fn before_poll(&self, _desk: &mut Desk) -> bool {
        false
    }

    /// Window teardown: retire feature-owned work before ordinary view release.
    /// A feature may hand its existing owner to non-UI cleanup; never close
    /// unrelated durable resources as a generic window-exit policy.
    fn shutdown(&self, _desk: &mut Desk) {}

    /// The desktop app is made and its loop is about to run: `window` is
    /// the main window, for handlers the system calls from outside it.
    fn launch(&self, _window: &rune::AppHandle<Desk>) {}

    /// The window is about to open and has a waker for workers.
    fn listen(&self, _desk: &mut Desk, _waker: &Waker) {}

    /// Once a poll while connected, after the shown resource is settled.
    /// True when anything drawn may have changed.
    fn poll(&self, _desk: &mut Desk, _clock: f64, _tx: &mut Tx) -> bool {
        false
    }

    /// One event from the client, as the window applies it. True when
    /// anything drawn may have changed.
    fn event(&self, _desk: &mut Desk, _event: &Event) -> bool {
        false
    }

    /// Whether this feature draws the terminal `id` as a conversation,
    /// which reads down to the pane's question: the phone puts the
    /// question's card under it rather than above.
    fn conversation(&self, _desk: &Desk, _id: &ResourceId) -> bool {
        false
    }

    /// Whether `agent` is an agent session this feature might draw: such a
    /// session is a candidate place to go, kept while [`Self::draws`] says so.
    fn lists(&self, _agent: &AgentSessionDescriptor) -> bool {
        false
    }

    /// What lists call the resource `id` while this window draws it in
    /// place of a terminal, or `None` when the feature does not draw it.
    fn draws(&self, _desk: &Desk, _id: &ResourceId) -> Option<&'static str> {
        None
    }

    /// The pane's content for the resource `id`, when the feature draws it.
    fn pane(&self, _desk: &Desk, _id: &ResourceId, _t: &Tokens) -> Option<El> {
        None
    }

    /// Overlays above the whole window.
    fn overlays(&self, _desk: &Desk, _t: &Tokens, _cx: &mut Cx<Desk>) {}

    /// The window's whole view, to lay something over all of it.
    fn root(&self, _desk: &Desk, root: El, _cx: &Cx<Desk>) -> El {
        root
    }
    fn display_hz(&self, _hz: f64) {}
    fn sync_view_env(&self, _desk: &Desk, _reduced_motion: bool, _cx: &Cx<Desk>) {}
    fn on_rest(&self, _desk: &mut Desk) -> bool {
        false
    }

    /// Whether a field of the feature's own, inside its pane, has the
    /// keyboard (`Modal::FeatureField`).
    fn owns_keys(&self, _desk: &Desk) -> bool {
        false
    }

    /// The shown editor provides its own Done action instead of a key strip.
    fn inline_phone_keyboard_controls(&self, _desk: &Desk) -> bool {
        false
    }

    /// A key while [`Self::owns_keys`]; true when taken.
    fn key(&self, _desk: &mut Desk, _event: &KeyEvent, _tx: &mut Tx) -> bool {
        false
    }

    /// Whether the feature's sheet is open (`Surface::FeatureSheet`).
    fn sheet_open(&self, _desk: &Desk) -> bool {
        false
    }

    /// The open sheet.
    fn sheet(&self, _desk: &Desk, _t: &Tokens) -> Option<El> {
        None
    }

    /// A key while the sheet has the keyboard.
    fn sheet_key(
        &self,
        _desk: &mut Desk,
        _event: &KeyEvent,
        _action: Option<Shortcut>,
        _tx: &mut Tx,
    ) {
    }

    /// A command, by chord or menu pick, while the sheet has the keyboard.
    fn sheet_command(&self, _desk: &mut Desk, _action: Shortcut, _tx: &mut Tx) {}

    /// A shortcut shared by desktop's sidebar and the phone's Sessions list.
    fn session_action(&self, _desk: &Desk, _t: &Tokens) -> Option<El> {
        None
    }

    /// A section in the sidebar's band between the list and its footer.
    fn sidebar(&self, _desk: &Desk, _t: &Tokens) -> Option<El> {
        None
    }

    /// An item in the title bar's trailing group, before the window's own.
    fn titlebar(&self, _desk: &Desk, _t: &Tokens) -> Option<El> {
        None
    }

    /// A desktop pane's top-right view switch, independent of window chrome.
    fn pane_control(&self, _desk: &Desk, _id: &ResourceId, _t: &Tokens) -> Option<El> {
        None
    }

    /// A correlated command result this feature asked for; true when it was
    /// this feature's, so a launch receipt is never mistaken for a document's.
    fn command_result(
        &self,
        _desk: &mut Desk,
        _client: &Client,
        _request_id: u32,
        _result: &CommandResult,
    ) -> bool {
        false
    }

    /// Rows for the palette's full list, each a `Target::Feature` id.
    fn palette(&self, _desk: &Desk) -> Vec<Item> {
        Vec::new()
    }

    /// Run the palette row `id` picked; true when it was this feature's.
    fn palette_run(&self, _desk: &mut Desk, _id: &str, _tx: &mut Tx) -> bool {
        false
    }

    /// Add the feature's chords to the window's keymap as it is rebuilt.
    fn keys(&self, _desk: &Desk, _keys: &mut crate::keys::Keymap) {}

    /// The keymap matched a chord bound to the plugin `plugin`'s action
    /// `id`: true when the feature ran it.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn bound(&self, _desk: &mut Desk, _plugin: &str, _id: &str) -> bool {
        false
    }

    /// Resolve a focused textbox `key` to a feature-owned native input field
    /// bound to `connection`.
    fn native_field_resolve(
        &self,
        _desk: &Desk,
        _key: &str,
        _connection: &str,
    ) -> Option<NativeFieldOwner> {
        None
    }

    /// The currently focused feature-owned native text field (for accessory
    /// soft-key routing), bound to `connection`.
    fn native_field_active(&self, _desk: &Desk, _connection: &str) -> Option<NativeFieldOwner> {
        None
    }

    /// Whether a feature-owned text field (not a permission-only dock)
    /// currently holds editing focus.
    fn native_field_focused(&self, _desk: &Desk) -> bool {
        false
    }

    /// Yield a focused feature field to phone navigation, cancelling only its
    /// transient composition. False leaves the field and its owner untouched.
    /// The shell calls this only while `Modal::FeatureField` is foreground.
    fn admit_phone_navigation(&self, _desk: &mut Desk) -> bool {
        false
    }

    fn native_field_identity(&self, _owner: &NativeFieldOwner) -> String {
        String::new()
    }

    fn native_field_label(&self, _owner: &NativeFieldOwner) -> Option<&'static str> {
        None
    }

    fn native_field_multiline(&self, _owner: &NativeFieldOwner) -> bool {
        false
    }

    fn native_field_edit<'a>(
        &self,
        _desk: &'a Desk,
        _owner: &NativeFieldOwner,
    ) -> Option<&'a TextEdit> {
        None
    }

    fn native_field_edit_mut<'a>(
        &self,
        _desk: &'a mut Desk,
        _owner: &NativeFieldOwner,
    ) -> Option<&'a mut TextEdit> {
        None
    }

    fn native_field_cancel_composition(&self, _desk: &mut Desk, _owner: &NativeFieldOwner) {}

    fn native_field_changed(&self, _desk: &mut Desk, _owner: &NativeFieldOwner, _tx: &mut Tx) {}

    fn native_field_key(
        &self,
        _desk: &mut Desk,
        _owner: &NativeFieldOwner,
        _event: &KeyEvent,
        _tx: &mut Tx,
    ) -> bool {
        false
    }

    fn native_field_blur(&self, _desk: &mut Desk) {}

    fn native_field_needs_retire_unmounted(
        &self,
        _desk: &Desk,
        _mounted: &HashSet<String>,
    ) -> bool {
        false
    }

    fn native_field_retire_unmounted(&self, _desk: &mut Desk, _mounted: &HashSet<String>) -> bool {
        false
    }

    /// If a feature's custom-answer entry control
    /// enabled editing while Rune runtime focus still rests on that control,
    /// return the mounted textbox key focus should move to.
    fn native_field_focus_target(
        &self,
        _desk: &Desk,
        _mounted: &HashSet<String>,
        _focused: Option<&str>,
    ) -> Option<&'static str> {
        None
    }

    /// If a feature draws phux's own ACP question panel on `shown` right now,
    /// returns the exact `(parent_terminal, agent_session)` that panel owns.
    fn acp_question_host(
        &self,
        _desk: &Desk,
        _shown: &ResourceId,
    ) -> Option<(ResourceId, ResourceId)> {
        None
    }
}

/// A feature-owned text field bound to a native `UITextInput` target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeField {
    feature: usize,
    owner: NativeFieldOwner,
}

/// Typed owner payload for a feature-bound native text field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NativeFieldOwner {
    #[cfg_attr(
        not(feature = "opencode-view"),
        expect(dead_code, reason = "uninhabited without opencode-view")
    )]
    OpenCode(opencode::NativeField),
}

impl NativeField {
    pub(crate) fn identity(&self) -> String {
        ALL[self.feature].native_field_identity(&self.owner)
    }

    pub(crate) fn label(&self) -> Option<&'static str> {
        ALL[self.feature].native_field_label(&self.owner)
    }

    pub(crate) fn multiline(&self) -> bool {
        ALL[self.feature].native_field_multiline(&self.owner)
    }

    pub(crate) fn edit<'a>(&self, desk: &'a Desk) -> Option<&'a TextEdit> {
        ALL[self.feature].native_field_edit(desk, &self.owner)
    }

    pub(crate) fn edit_mut<'a>(&self, desk: &'a mut Desk) -> Option<&'a mut TextEdit> {
        ALL[self.feature].native_field_edit_mut(desk, &self.owner)
    }

    pub(crate) fn cancel_composition(&self, desk: &mut Desk) {
        ALL[self.feature].native_field_cancel_composition(desk, &self.owner);
    }

    pub(crate) fn changed(&self, desk: &mut Desk, tx: &mut Tx) {
        ALL[self.feature].native_field_changed(desk, &self.owner, tx);
    }

    pub(crate) fn key(&self, desk: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
        ALL[self.feature].native_field_key(desk, &self.owner, event, tx)
    }
}

pub(crate) fn native_field_resolve(
    desk: &Desk,
    key: &str,
    connection: &str,
) -> Option<NativeField> {
    ALL.iter().enumerate().find_map(|(feature, item)| {
        item.native_field_resolve(desk, key, connection)
            .map(|owner| NativeField { feature, owner })
    })
}

pub(crate) fn native_field_active(desk: &Desk, connection: &str) -> Option<NativeField> {
    ALL.iter().enumerate().find_map(|(feature, item)| {
        item.native_field_active(desk, connection)
            .map(|owner| NativeField { feature, owner })
    })
}

pub(crate) fn native_field_focused(desk: &Desk) -> bool {
    ALL.iter().any(|feature| feature.native_field_focused(desk))
}

pub(crate) fn admit_phone_navigation(desk: &mut Desk) -> bool {
    ALL.iter()
        .any(|feature| feature.admit_phone_navigation(desk))
}

pub(crate) fn native_field_blur(desk: &mut Desk) {
    for feature in ALL {
        feature.native_field_blur(desk);
    }
}

pub(crate) fn native_field_needs_retire_unmounted(desk: &Desk, mounted: &HashSet<String>) -> bool {
    ALL.iter()
        .any(|feature| feature.native_field_needs_retire_unmounted(desk, mounted))
}

pub(crate) fn native_field_retire_unmounted(desk: &mut Desk, mounted: &HashSet<String>) -> bool {
    ALL.iter().fold(false, |retired, feature| {
        feature.native_field_retire_unmounted(desk, mounted) | retired
    })
}

pub(crate) fn native_field_focus_target(
    desk: &Desk,
    mounted: &HashSet<String>,
    focused: Option<&str>,
) -> Option<&'static str> {
    ALL.iter()
        .find_map(|feature| feature.native_field_focus_target(desk, mounted, focused))
}

pub(crate) fn acp_question_host(
    desk: &Desk,
    shown: &ResourceId,
) -> Option<(ResourceId, ResourceId)> {
    ALL.iter()
        .find_map(|feature| feature.acp_question_host(desk, shown))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) type CallerFence = Box<dyn Fn(&Desk) -> bool>;
#[cfg(all(feature = "plugin-ui", any(target_os = "linux", target_os = "macos")))]
pub(crate) type PresentationFence = CallerFence;

pub(crate) fn before_poll(desk: &mut Desk) -> bool {
    ALL.iter().fold(false, |changed, feature| {
        feature.before_poll(desk) | changed
    })
}

pub(crate) fn shutdown(desk: &mut Desk) {
    for feature in ALL {
        feature.shutdown(desk);
    }
}

pub(crate) fn launch(window: &rune::AppHandle<Desk>) {
    for feature in ALL {
        feature.launch(window);
    }
}

pub(crate) fn listen(desk: &mut Desk, waker: &Waker) {
    for feature in ALL {
        feature.listen(desk, waker);
    }
}

/// Every feature polls, whatever an earlier one answered.
pub(crate) fn poll(desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
    ALL.iter().fold(false, |changed, feature| {
        feature.poll(desk, clock, tx) | changed
    })
}

/// Every feature sees every event, whatever an earlier one answered.
pub(crate) fn event(desk: &mut Desk, event: &Event) -> bool {
    ALL.iter().fold(false, |changed, feature| {
        feature.event(desk, event) | changed
    })
}

pub(crate) fn conversation(desk: &Desk, id: &ResourceId) -> bool {
    ALL.iter().any(|feature| feature.conversation(desk, id))
}

pub(crate) fn lists(agent: &AgentSessionDescriptor) -> bool {
    ALL.iter().any(|feature| feature.lists(agent))
}

pub(crate) fn draws(desk: &Desk, id: &ResourceId) -> Option<&'static str> {
    ALL.iter().find_map(|feature| feature.draws(desk, id))
}

pub(crate) fn pane(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    ALL.iter().find_map(|feature| feature.pane(desk, id, t))
}

pub(crate) fn overlays(desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) {
    for feature in ALL {
        feature.overlays(desk, t, cx);
    }
}

/// The feature whose field has the keyboard.
fn keyboard(desk: &Desk) -> Option<&'static dyn Feature> {
    ALL.iter().copied().find(|feature| feature.owns_keys(desk))
}

pub(crate) fn owns_keys(desk: &Desk) -> bool {
    keyboard(desk).is_some()
}

pub(crate) fn inline_phone_keyboard_controls(desk: &Desk) -> bool {
    ALL.iter()
        .any(|feature| feature.inline_phone_keyboard_controls(desk))
}

pub(crate) fn key(desk: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
    keyboard(desk).is_some_and(|feature| feature.key(desk, event, tx))
}

mod sheets;
pub(crate) use opencode::{Starter, agent_title, launch_items, starter};
pub(crate) use sheets::{sheet, sheet_command, sheet_key, sheet_open};

pub(crate) fn session_actions(desk: &Desk, t: &Tokens) -> impl Iterator<Item = El> {
    ALL.iter()
        .filter_map(move |feature| feature.session_action(desk, t))
}

pub(crate) fn sidebar(desk: &Desk, t: &Tokens) -> Vec<El> {
    ALL.iter()
        .filter_map(|feature| feature.sidebar(desk, t))
        .collect()
}

/// Where the tabs are (the title bar's lane, or the tab row), taking
/// folders dropped from Finder as new tabs there (`opened::drop`).
pub(crate) fn tab_strip_drop(e: El, desk: &Desk, t: &Tokens) -> El {
    opened::drop::target(e, desk, opened::At::Tab, t)
}

/// The sidebar's sessions, taking folders dropped from Finder as new
/// sessions there.
pub(crate) fn sessions_drop(e: El, desk: &Desk, t: &Tokens) -> El {
    opened::drop::target(e, desk, opened::At::Session, t)
}

pub(crate) fn pane_control(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    ALL.iter()
        .find_map(|feature| feature.pane_control(desk, id, t))
}

pub(crate) fn titlebar(desk: &Desk, t: &Tokens) -> impl Iterator<Item = El> {
    ALL.iter()
        .filter_map(move |feature| feature.titlebar(desk, t))
}

/// Every feature's palette rows, in the registry's order.
pub(crate) fn palette(desk: &Desk) -> Vec<Item> {
    ALL.iter()
        .flat_map(|feature| feature.palette(desk))
        .collect()
}

/// Run the palette row `id` with the feature it belongs to.
pub(crate) fn palette_run(desk: &mut Desk, id: &str, tx: &mut Tx) {
    for feature in ALL {
        if feature.palette_run(desk, id, tx) {
            return;
        }
    }
}

/// A correlated command result this window asked for: true when a feature
/// owned and consumed it. Later handlers only see results no feature took.
pub(crate) fn command_result(
    desk: &mut Desk,
    client: &Client,
    request_id: u32,
    result: &CommandResult,
) -> bool {
    ALL.iter()
        .any(|feature| feature.command_result(desk, client, request_id, result))
}

/// A chord the keymap gave to `plugin`'s `id`: true when a feature ran it.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn bound(desk: &mut Desk, plugin: &str, id: &str) -> bool {
    ALL.iter().any(|feature| feature.bound(desk, plugin, id))
}

/// The window's feature state: the one `Desk` field a feature under
/// `src/features/` keeps window-scoped state in. A feature with state of its
/// own adds a field here, never to `Desk` (DEVELOP.md, "Shape").
impl Features {
    pub(crate) fn with_keys(file: &phux_config_core::RuneCfg) -> Self {
        Self {
            keys: crate::keys::Keymap::from_file(file),
            ..Default::default()
        }
    }
}

impl Desk {
    /// The window's keys from `[rune]` as it now stands, plugins' own
    /// shortcuts kept where they still fit, and the features' keys.
    pub(crate) fn reload_keys(&mut self) {
        let mut keys = crate::keys::Keymap::from_file(&self.file);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(snapshot) = &self.plugins.actions.snapshot {
            plugins::catalog::plugin_defaults(&mut keys, snapshot);
        }
        for feature in ALL {
            feature.keys(self, &mut keys);
        }
        self.features.keys = keys;
    }
}

#[derive(Debug, Default)]
pub(crate) struct Features {
    pub(crate) keys: crate::keys::Keymap,
    /// Where a `[rune.keys]` sequence has got to, and the key mode on.
    pub(crate) typing: crate::keys::sequence::Typing,
    // Keep the timeline, pickers and editor state off the window's stack
    // when constructing or moving a runtime on a small thread.
    pub(crate) opencode: Box<opencode::OpenCode>,
    #[cfg_attr(
        not(all(feature = "plugin-ui", any(target_os = "linux", target_os = "macos"))),
        expect(dead_code, reason = "empty without plugin-ui on the desktop")
    )]
    pub(crate) plugin_ui: plugins::ui::PluginUi,
    /// Folders the system opened the app with, and the Dock menu.
    pub(crate) opened: opened::Opened,
    /// The macOS menu bar as last handed to Rune: the window's commands
    /// under the keymap above.
    pub(crate) menu_bar: crate::desk::MenuBar,
    /// The menu bar icon and the picks from its menu.
    pub(crate) status_item: status_item::StatusItem,
    /// `[lua] init`'s worker and what the file declared.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) lua: lua::Lua,
    /// This window's hold on secure keyboard entry at a password prompt.
    pub(crate) secure_input: secure_input::SecureInput,
    pub(crate) scenes: scenes::Scenes,
    /// Agent transcripts the phone can read as a conversation.
    pub(crate) chat: chat::Chat,
}
