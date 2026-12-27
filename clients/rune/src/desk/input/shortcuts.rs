//! App commands from key chords and menu picks, including tab navigation.

use crate::num;
use phux_client_core::layout::{Direction, SplitDir};
use phux_client_runtime::engine::Scroll;
use rune::Tx;

use crate::desk::{Desk, NoticeKind};
use crate::keys::Shortcut;

/// How far a resize key moves a divider, as a share of its split: the
/// step an arrow on a focused divider takes.
const RESIZE_STEP: f32 = 0.05;

impl Desk {
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per command, exhaustive so a new command must say what it does"
    )]
    pub fn shortcut(&mut self, action: Shortcut, tx: &mut Tx) {
        // A chord or menu pick with right Command held is not the chief's tap.
        self.chief.disarm();
        if self.refuse_too_old(action) {
            return;
        }
        #[cfg(feature = "line2")]
        if self.command_on_two(action) {
            return;
        }
        let tab = self.shown_tab();
        let find_open = self.is_finding();
        match action {
            Shortcut::Copy => self.copy(tx),
            Shortcut::SelectAll => self.select_all(tx),
            Shortcut::Paste => self.paste_clipboard(tx),
            Shortcut::NewTerminal => self.new_tab(),
            Shortcut::Tab(index) => self.select_tab(usize::from(index)),
            Shortcut::RenameSession => self.rename_selected_session(),
            Shortcut::RenameTab => self.rename_active_tab(),
            Shortcut::LockTab => self.toggle_tab_lock(),
            Shortcut::CloseSession => self.close_session(),
            Shortcut::NewSession => self.new_session(),
            Shortcut::NewWindow => self.new_window(),
            Shortcut::NextTerminal => self.cycle(1),
            Shortcut::PreviousTerminal => self.cycle(-1),
            Shortcut::NextSplitTab => self.cycle_slot_tab(1),
            Shortcut::PreviousSplitTab => self.cycle_slot_tab(-1),
            Shortcut::NextTerminalInSession => self.cycle_in_session(1),
            Shortcut::PreviousTerminalInSession => self.cycle_in_session(-1),
            Shortcut::NextSession => self.step_session(1),
            Shortcut::PreviousSession => self.step_session(-1),
            Shortcut::ZoomIn => self.zoom(Some(self.settings.font_size + 1.0)),
            Shortcut::ZoomOut => self.zoom(Some(self.settings.font_size - 1.0)),
            Shortcut::ZoomReset => self.zoom(None),
            Shortcut::InterfaceBigger => self.step_interface_size(1),
            Shortcut::InterfaceSmaller => self.step_interface_size(-1),
            Shortcut::InterfaceReset => self.set_interface_size(None),
            Shortcut::ScrollToTop => self.scroll(Scroll::Top),
            Shortcut::ScrollToBottom => self.scroll(Scroll::Bottom),
            Shortcut::ScrollPageUp => self.page(-2, tx),
            Shortcut::ScrollPageDown => self.page(2, tx),
            Shortcut::ScrollHalfPageUp => self.page(-1, tx),
            Shortcut::ScrollHalfPageDown => self.page(1, tx),
            Shortcut::ClearSelection => _ = self.clear_copy_selection(),
            Shortcut::PromptUp => self.scroll(Scroll::Prompt(-1)),
            Shortcut::PromptDown => self.scroll(Scroll::Prompt(1)),
            Shortcut::Palette => self.toggle_palette(),
            Shortcut::ToggleSidebar => self.toggle_sidebar(),
            Shortcut::Inbox => self.toggle_inbox(),
            Shortcut::Changes => self.open_changes(),
            Shortcut::Popup => self.ask_popup(),
            Shortcut::Galaxy => self.toggle_galaxy(),
            Shortcut::Settings => self.toggle_settings(),
            Shortcut::ChangeTheme => self.open_themes(),
            Shortcut::SwitchSession => self.switch_sessions(),
            Shortcut::InsertPath => self.open_paths(),
            Shortcut::Screenshot => self.screenshot(),
            Shortcut::QuickLook => self.quick_look(),
            Shortcut::CheckForUpdates => self.updater.check_now(),
            Shortcut::InstallUpdate => self.install_update(tx),
            Shortcut::Machines => self.toggle_machines(),
            Shortcut::WhatWorksHere => self.what_works_here(),
            Shortcut::PairPhone => self.open_pairing(),
            Shortcut::RetryConnection => self.reconnect(),
            Shortcut::CopyDiagnostics => self.copy_diagnostics_saying(tx),
            Shortcut::ToggleFullScreen => tx.toggle_full_screen(),
            Shortcut::KeyboardShortcuts => self.show_shortcuts(),
            Shortcut::EssentialShortcuts => self.show_essentials(),
            Shortcut::GetStarted => self.open_onboarding(),
            Shortcut::ManagePermissions => self.manage_permissions(),
            Shortcut::JumpToAttention => self.jump_to_attention(),
            Shortcut::SplitRight => self.split(SplitDir::Horizontal),
            Shortcut::SplitDown => self.split(SplitDir::Vertical),
            Shortcut::SplitOnHost => self.open_split_hosts(),
            Shortcut::ZoomPane => self.toggle_zoom(),
            Shortcut::CloseTerminal => self.close_terminal(),
            Shortcut::CloseTab => self.close_active_tab(),
            Shortcut::CloseOtherTabs => self.close_other_tabs(None),
            Shortcut::CloseTabsToRight => self.close_tabs_to_right(None),
            Shortcut::BreakPaneToTab => self.break_pane_to_tab(),
            Shortcut::CloseOtherPanes => self.close_other_panes(),
            Shortcut::ReopenClosedTab => self.reopen_closed_tab(),
            Shortcut::NextTab => self.step_tab(1),
            Shortcut::PreviousTab => self.step_tab(-1),
            Shortcut::FocusLeft => self.focus_toward(Direction::Left),
            Shortcut::FocusRight => self.focus_toward(Direction::Right),
            Shortcut::FocusUp => self.focus_toward(Direction::Up),
            Shortcut::FocusDown => self.focus_toward(Direction::Down),
            Shortcut::ResizeLeft
            | Shortcut::ResizeRight
            | Shortcut::ResizeUp
            | Shortcut::ResizeDown => self.resize_pane(action),
            Shortcut::Find => self.open_find(),
            Shortcut::FindNext => self.step_find(-1),
            Shortcut::FindPrevious => self.step_find(1),
            Shortcut::FindSelection => self.find_selection(),
            Shortcut::CopyMode => self.toggle_copy_mode(),
            Shortcut::CopyConfig => self.copy_config(tx),
            Shortcut::RestoreSessions => self.restore_sessions(),
            Shortcut::ReviewRawRelaunch => self.review_raw_relaunch(),
            Shortcut::Bare => self.toggle_bare_at(tx.clock()),
            Shortcut::DisplayPanes => self.display_panes(),
            Shortcut::FocusSidebar => self.focus_sidebar(tx),
            Shortcut::SyncPanes => self.toggle_sync(),
            Shortcut::LastPane => self.last_pane(),
            Shortcut::LastTab => self.last_tab(),
            Shortcut::FocusNextRegion
            | Shortcut::FocusPreviousRegion
            | Shortcut::MoveTabLeft
            | Shortcut::MoveTabRight
            | Shortcut::MoveSessionUp
            | Shortcut::MoveSessionDown => self.step_shortcut(action, tx),
        }
        if find_open {
            self.blur_closed_find(tx);
        }
        self.land_tab_change(tab, tx);
    }

    /// A shortcut that moves the keyboard, a tab or a session a step along.
    fn step_shortcut(&mut self, action: Shortcut, tx: &mut Tx) {
        match action {
            Shortcut::FocusNextRegion => self.focus_region(1, tx),
            Shortcut::FocusPreviousRegion => self.focus_region(-1, tx),
            Shortcut::MoveTabLeft => self.move_active_tab(-1, tx),
            Shortcut::MoveTabRight => self.move_active_tab(1, tx),
            Shortcut::MoveSessionUp => self.move_shown_session(-1, tx),
            Shortcut::MoveSessionDown => self.move_shown_session(1, tx),
            _ => {}
        }
    }

    fn copy_diagnostics_saying(&mut self, tx: &mut Tx) {
        self.copy_diagnostics(tx);
        self.say(NoticeKind::Info, "Diagnostics copied.");
    }

    /// A resize key: the focused pane's nearest divider a step that way.
    fn resize_pane(&mut self, action: Shortcut) {
        let (across, step) = match action {
            Shortcut::ResizeLeft => (true, -RESIZE_STEP),
            Shortcut::ResizeRight => (true, RESIZE_STEP),
            Shortcut::ResizeUp => (false, -RESIZE_STEP),
            _ => (false, RESIZE_STEP),
        };
        self.nudge_divider(across, step);
    }

    fn active_tab(&self) -> Option<usize> {
        self.connection.tabs.list.iter().position(|tab| tab.active)
    }

    /// Close the tab on screen, or the pane when it is in none.
    fn close_active_tab(&mut self) {
        match self.active_tab() {
            Some(index) => self.close_tab(index),
            None => self.close_terminal(),
        }
    }

    /// The tab `step` along from the active one, wrapping; from a pane in no
    /// tab, the first or the last.
    fn step_tab(&mut self, step: isize) {
        let count = self.connection.tabs.list.len();
        let next = match self.active_tab() {
            Some(index) => num::stepped(index, step, count),
            None if step > 0 => 0,
            None => count.saturating_sub(1),
        };
        self.select_tab(next);
    }
}
