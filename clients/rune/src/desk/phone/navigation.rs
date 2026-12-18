//! Phone destinations are navigation, not aliases for command search.

use phux_client_runtime::control::SpawnRequest;
use phux_protocol::ids::ResourceId;
use rune::{Key, KeyEvent, Tx};

use super::Desk;
use super::haptics::Feedback;
use super::swipe::PICK_HOLD;
use crate::desk::Pending;
use crate::desk::native_input::Field;

mod admission;
pub(crate) mod native;
mod returns;
mod reveal;

pub(crate) use returns::Return;
pub(crate) use reveal::Reveal;

/// The Sessions page's Quiet band's fold path, kept in the sidebar view's
/// fold store beside its groups': the band starts folded.
pub(crate) const QUIET: &str = "phone:quiet";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Sessions,
    Actions,
    Switcher,
}

/// A list's scroll offset, reported by its scroller in every frame that
/// moves it: a live value, so scrolling runs no view.
#[derive(Clone)]
pub struct Offset(rune::Live<f32>);

impl Default for Offset {
    fn default() -> Self {
        Self(rune::Live::new(0.0))
    }
}

impl std::fmt::Debug for Offset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.get().fmt(f)
    }
}

impl Offset {
    pub fn get(&self) -> f32 {
        self.0.get()
    }

    /// The scroller's report: points down from the top.
    pub fn follow(&self) -> impl Fn(rune::ScrollPos) + 'static {
        let offset = self.0.clone();
        move |at: rune::ScrollPos| {
            offset.set(at.offset[1]);
        }
    }
}

/// What a long press on the Sessions page holds: a session or one pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// A session, by id.
    Session(u32),
    /// A pane and the session it belongs to, by name.
    Pane(ResourceId, String),
}

/// The long-press menu: what it is about, and where the finger was (window
/// points), so it opens beside the row instead of somewhere else.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub held: Held,
    /// The held row's element key: the menu opens clear of that row.
    pub row: String,
    pub at: [f32; 2],
    /// The source that owned the row when the hold opened it.
    pub source: Option<String>,
    /// The native host has been asked to open its own menu for it, which
    /// may take a pick after the menu has gone. Rune draws none there.
    pub asked: bool,
}

/// One verb of the long-press menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Open,
    NewPane,
    Rename,
    Fold,
    Close,
}

impl Verb {
    /// Ends something running: drawn last in the failure tone, and marked
    /// destructive in a native host's menu.
    pub const fn destructive(self) -> bool {
        matches!(self, Self::Close)
    }

    /// The name a native host's menu item answers with.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::NewPane => "new-pane",
            Self::Rename => "rename",
            Self::Fold => "fold",
            Self::Close => "close",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [
            Self::Open,
            Self::NewPane,
            Self::Rename,
            Self::Fold,
            Self::Close,
        ]
        .into_iter()
        .find(|verb| verb.id() == id)
    }
}

impl Desk {
    pub(in crate::desk) fn switch_sessions(&mut self) {
        if self.phone.is_none() {
            return self.open_palette(crate::palette::Mode::Sessions);
        }
        self.close_palette();
        self.close_inbox();
        self.close_settings();
        self.open_phone_sessions();
    }

    pub fn phone_page(&self) -> Option<Page> {
        self.phone.as_ref()?.page
    }

    pub(crate) fn phone_sessions_open(&self) -> bool {
        self.phone_page() == Some(Page::Sessions)
    }

    pub fn open_phone_sessions(&mut self) {
        self.open_phone_navigation(Page::Sessions);
    }

    pub fn open_phone_actions(&mut self) {
        self.open_phone_navigation(Page::Actions);
    }

    pub(super) fn open_phone_navigation(&mut self, page: Page) {
        if !self.admit_phone_navigation() {
            return;
        }
        self.close_phone_menu();
        let clock = self.clock;
        if let Some(phone) = &mut self.phone {
            phone.reset_navigation();
            phone.release();
            phone.swipe.arrival = None;
            phone.navigation_choice += 1;
            phone.page = Some(page);
            phone.switcher = None;
            phone.menu = None;
            phone.return_to = None;
            // The filter is the last visit's; its keyboard waits for a tap.
            phone.query.focused = false;
            if page == Page::Sessions {
                phone.reveal = Some(if phone.query.text.is_empty() {
                    Reveal::current(clock, phone.sessions_scroll.get())
                } else {
                    Reveal::Kept(phone.sessions_scroll.get())
                });
            }
        }
    }

    /// Close the page. Sessions keeps its filter and place for the next
    /// visit; only picking a row is done with them.
    pub fn close_phone_navigation(&mut self) {
        if let Some(phone) = &mut self.phone {
            phone.swipe.switch.picked = None;
            if phone.page.is_some() {
                phone.navigation_choice += 1;
                self.retire_phone_dismissal();
            }
        }
        self.close_phone_menu();
        if let Some(phone) = &mut self.phone {
            phone.page = None;
            phone.switcher = None;
            phone.menu = None;
            phone.query.focused = false;
            phone.query.cancel_composition();
            phone.release();
        }
    }

    /// A Sessions row was picked: its search is done with, and the page
    /// goes. The next visit opens around the pane it picked.
    pub fn close_phone_sessions_picked(&mut self) {
        self.close_phone_navigation();
        if let Some(phone) = &mut self.phone {
            phone.query.clear();
        }
    }

    /// Hiding search preserves the filter and the terminal's keyboard choice.
    pub fn blur_phone_search(&mut self, tx: &mut Tx) {
        if let Some(phone) = &mut self.phone {
            phone.query.focused = false;
            phone.query.cancel_composition();
            phone.release();
        }
        tx.blur();
        tx.instant();
    }

    /// Clear the filter in place, with the editor ready for its replacement.
    /// This changes no terminal keyboard preference or selected pane.
    pub fn clear_phone_search(&mut self, tx: &mut Tx) {
        let Some(phone) = &mut self.phone else { return };
        phone.query.clear();
        phone.query.focused = true;
        self.phone_search_edited(tx);
        tx.focus("phone-session-query", false);
    }

    /// A filter starts at its first result, not the old inventory's offset.
    /// Shared by drawn, hardware and `UIKit` editing.
    pub fn phone_search_edited(&mut self, tx: &mut Tx) {
        if let Some(phone) = &mut self.phone
            && phone.page == Some(Page::Sessions)
        {
            phone.navigation_choice += 1;
            tx.scroll_to_instant("phone-session-list", 0.0, 0.0);
            tx.instant();
        }
    }

    pub fn phone_navigation_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        // Escape closes a menu first, unless what it was about has gone and
        // nothing is drawn: then it closes the page, as it would have.
        let menu = self.phone.as_ref().and_then(|p| p.menu.as_ref());
        let drawn = |m: &&Menu| !self.native_chrome() && self.held_exists(&m.held);
        if event.key == Key::Escape && menu.is_some_and(|m| drawn(&m)) {
            self.close_phone_menu();
            return true;
        }
        if event.key == Key::Escape {
            self.close_phone_navigation();
            return true;
        }
        if self.phone_page() == Some(Page::Switcher) {
            return self.switcher_key(&event.key, tx);
        }
        false
    }

    pub(in crate::desk) fn phone_navigation_soft(&mut self, event: &KeyEvent, tx: &mut Tx) {
        if self.phone_navigation_key(event, tx)
            || !self.phone.as_ref().is_some_and(|p| p.query.focused)
        {
            return;
        }
        let outcome = Field::PhoneSessions.edit_key(self, event, tx);
        if outcome.submit || outcome.blur {
            self.blur_phone_search(tx);
        }
    }

    pub fn phone_session(&mut self, name: &str) {
        self.show_session(name);
        self.hold_page_for_switch();
    }

    /// A Sessions row was picked: its pane is asked for at once, and the
    /// page stays up over the old terminal until that pane can show
    /// ([`Desk::settle_pick`]), so Sessions never clears onto the old
    /// terminal under the new name.
    pub fn phone_pick_pane(&mut self, id: &ResourceId, session: &str) {
        self.show(id, session);
        self.hold_page_for_switch();
    }

    /// A terminal was just asked for from a page (a Sessions row, the
    /// switcher's Open): its size goes out behind it, and the page stays
    /// up a moment for it, then goes onto it or onto its stand-in.
    pub(super) fn hold_page_for_switch(&mut self) {
        // Its size goes out right behind its subscription.
        if let Some(client) = self.connection.client.clone() {
            self.fit_wanted_pane(&client);
        }
        if !self.switch_pending() {
            self.close_picked_page();
            return;
        }
        let clock = self.clock;
        if let Some(phone) = &mut self.phone {
            phone.swipe.switch.picked = Some(clock);
        }
    }

    /// The page a pick was made on goes: Sessions done with its search,
    /// any other as it would.
    fn close_picked_page(&mut self) {
        if self.phone_page() == Some(Page::Sessions) {
            self.close_phone_sessions_picked();
        } else {
            self.close_phone_navigation();
        }
    }

    /// The pane a picked Sessions row asked for and is waiting on, while
    /// the page stays up: its row stays pressed.
    pub fn phone_picking(&self) -> Option<&ResourceId> {
        let phone = self.phone.as_ref()?;
        phone.swipe.switch.picked?;
        self.connection.wanted.as_ref().map(|(id, _)| id)
    }

    /// Once a poll: a page held over a pick goes when its pane shows, or
    /// after [`PICK_HOLD`] onto where that pane is on its way to, never
    /// onto the old terminal. True when the page went.
    pub(super) fn settle_pick(&mut self, pending: bool, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let Some(since) = self.phone.as_ref().and_then(|p| p.swipe.switch.picked) else {
            return false;
        };
        if pending && clock - since < PICK_HOLD {
            tx.wake_after(std::time::Duration::from_secs_f64(
                PICK_HOLD - (clock - since),
            ));
            return false;
        }
        // A pane already there is shown as it is, held on its ground
        // until its size comes back: no stand-in flashes before it.
        let covered = if pending { self.covering(clock) } else { None };
        if let Some(phone) = &mut self.phone {
            phone.swipe.switch.picked = None;
            phone.swipe.switch.covered = covered;
        }
        if self.phone_page().is_some() {
            self.close_picked_page();
        }
        tx.animated();
        true
    }

    /// Let a held pick's moment pass now, as the poll would once it had.
    #[cfg(test)]
    pub(crate) fn pass_pick_hold(&mut self, tx: &mut Tx) {
        if let Some(since) = self
            .phone
            .as_mut()
            .and_then(|p| p.swipe.switch.picked.as_mut())
        {
            *since -= PICK_HOLD;
        }
        let pending = self.switch_pending();
        self.settle_pick(pending, tx);
    }

    pub fn phone_create_session(&mut self) {
        let name = self
            .phone
            .as_ref()
            .map(|phone| phone.query.text.trim().to_owned());
        self.close_phone_sessions_picked();
        match name.filter(|name| !name.is_empty()) {
            Some(name) => self.create_session(name),
            None => self.new_session(),
        }
    }
}

// Folding and the long-press menu: the Sessions page's organisation.
impl Desk {
    /// Fold local session `id` to its header, or unfold it, where the
    /// view nests by session: the sidebar folds it with it.
    pub fn toggle_session_fold(&mut self, id: u32) {
        if let Some((path, folded)) = crate::ui::sidebar_session_fold(self, id) {
            self.toggle_fold(&path, folded);
        }
    }

    /// A hold on a row: the menu opens where the finger is, with a tick.
    /// Search's keyboard goes, so the menu has the screen.
    pub fn open_phone_menu(&mut self, held: Held, row: String, at: [f32; 2], tx: &mut Tx) {
        if self.show_phone_menu(held, row, at, tx) {
            self.phone_feedback(Feedback::Hold, tx);
        }
    }

    /// A session header's ⋯: the menu a hold opens, for a thumb that never
    /// thought to hold. It hangs from the ⋯ at the page's trailing edge.
    pub fn open_phone_more(&mut self, held: Held, row: String, tx: &mut Tx) {
        let edge = self.phone.as_ref().map_or(0.0, |p| p.page_size[0]);
        self.show_phone_menu(held, row, [edge, 0.0], tx);
    }

    /// The menu for `held`, beside `row`; whether it opened.
    fn show_phone_menu(&mut self, held: Held, row: String, at: [f32; 2], tx: &mut Tx) -> bool {
        let source = native::source(self, &held);
        self.close_phone_menu();
        let Some(phone) = &mut self.phone else {
            return false;
        };
        if phone.page != Some(Page::Sessions) {
            return false;
        }
        // Search's keyboard goes; a keyboard focus elsewhere stays, so the
        // modal hands it back when the menu closes.
        if phone.query.focused {
            phone.query.focused = false;
            phone.query.cancel_composition();
            tx.blur();
        }
        phone.menu = Some(Menu {
            held,
            row,
            at,
            source,
            asked: false,
        });
        true
    }

    /// Whether what a menu was opened on is still listed.
    pub fn held_exists(&self, held: &Held) -> bool {
        match held {
            Held::Session(id) => self
                .connection
                .topology
                .as_ref()
                .is_some_and(|t| t.sessions.iter().any(|s| s.id == *id)),
            Held::Pane(id, _) => self.addressable_of(id).is_some(),
        }
    }

    pub fn close_phone_menu(&mut self) {
        if let Some(native) = &mut self.native {
            native.held_menu = None;
        }
        if let Some(phone) = &mut self.phone {
            phone.menu = None;
        }
    }

    /// Run a menu verb on what was held. A verb that leaves for the terminal
    /// or a sheet closes the page; a close that asks first shows its
    /// question over the terminal, where the confirm bar is.
    pub fn phone_menu_pick(&mut self, verb: Verb) {
        let Some(menu) = self.phone.as_mut().and_then(|phone| phone.menu.take()) else {
            return;
        };
        self.phone_held_pick(menu.held, verb);
    }

    pub(crate) fn phone_held_pick(&mut self, held: Held, verb: Verb) {
        // A question that arrived meanwhile is answered first, over the
        // terminal where its bar is; no verb replaces it.
        if self.pending.is_some() {
            return self.close_phone_navigation();
        }
        match held {
            Held::Session(id) => self.session_verb(id, verb),
            Held::Pane(id, session) => self.pane_verb(&id, &session, verb),
        }
    }

    fn session_verb(&mut self, id: u32, verb: Verb) {
        let Some(session) = self
            .connection
            .topology
            .as_ref()
            .and_then(|t| t.sessions.iter().find(|s| s.id == id))
            .map(|s| (s.name.clone(), s.key))
        else {
            return;
        };
        let (name, key) = session;
        match verb {
            Verb::Open => self.phone_session(&name),
            Verb::NewPane => self.phone_new_pane(id, None),
            Verb::Fold => self.toggle_session_fold(id),
            Verb::Rename => {
                if let Some(key) = key {
                    self.close_phone_navigation();
                    self.rename_session(key, &name);
                }
            }
            Verb::Close => {
                if let Some(key) = key {
                    self.close_phone_navigation();
                    self.close_session_key(key);
                }
            }
        }
    }

    fn pane_verb(&mut self, id: &ResourceId, session: &str, verb: Verb) {
        match verb {
            Verb::Open => {
                self.close_phone_sessions_picked();
                self.show(id, session);
            }
            Verb::NewPane => {
                let topology = self.connection.topology.as_ref();
                let pane = topology.and_then(|t| t.pane(id));
                let cwd = pane.and_then(|p| p.cwd.clone()).filter(|c| !c.is_empty());
                let owner = topology
                    .and_then(|t| t.sessions.iter().find(|s| s.name == session))
                    .map(|s| s.id);
                if let Some(owner) = owner {
                    self.phone_new_pane(owner, cwd);
                }
            }
            Verb::Close => {
                self.close_resource(id.clone());
                // A busy terminal asks first; the question is about the pane
                // on screen, so go to it.
                if matches!(&self.pending, Some(Pending::Close(asked)) if *asked == *id) {
                    self.close_phone_navigation();
                    self.show(id, session);
                }
            }
            Verb::Rename | Verb::Fold => {}
        }
    }

    /// A new terminal in `session`, in `cwd` or the session's first pane's
    /// folder. It opens in place of the page once the server makes it.
    fn phone_new_pane(&mut self, session: u32, cwd: Option<String>) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let cwd = cwd.or_else(|| {
            let topology = self.connection.topology.as_ref()?;
            self.addressable()
                .iter()
                .filter(|r| r.session_id == session)
                .find_map(|r| topology.pane(&r.id)?.cwd.clone())
                .filter(|c| !c.is_empty())
        });
        if let Some(name) = self
            .connection
            .topology
            .as_ref()
            .and_then(|t| t.sessions.iter().find(|s| s.id == session))
            .map(|s| s.name.clone())
        {
            // Not held for the session's pane: the one it lands on is the
            // pane about to be made.
            self.close_phone_sessions_picked();
            self.show_session(&name);
        }
        let initial_size = self.tab_spawn_size();
        if let Some(request) = self.spawn_request(
            &client,
            SpawnRequest {
                command: None,
                cwd,
                env: None,
                session_id: Some(session),
                initial_size,
            },
        ) {
            self.connection.pending_spawns.push(request);
        }
    }
}
