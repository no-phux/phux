//! The phone form (`--phone`): the same runtime in a phone-sized window,
//! with an accessory bar and a drawn keyboard standing in for the system's
//! until Rune has one on a phone (clients/rune/MOBILE.md).

use rune::{Key, Mods, Tx};

use super::Desk;
use super::input::Modal;
use crate::keys::{self, Typed};

pub(crate) mod attach;
mod coast;
pub(crate) mod composer;
pub(crate) mod dictation;
pub(crate) mod dismiss;
mod ended;
pub(crate) mod follow;
pub(crate) mod haptics;
pub(crate) mod lessons;
pub(crate) mod navigation;
mod overscroll;
mod pad;
pub(crate) mod pinch;
pub(crate) mod previews;
mod refit;
pub(crate) mod ride;
pub(crate) mod spatial;
pub(crate) mod stamps;
pub(crate) mod swipe;
mod switcher;
pub(crate) mod talk;
pub(crate) mod touch;
#[cfg(feature = "line2")]
pub(crate) mod two;

/// The phone's line pitch at its default: 13 pt text on 15 pt lines.
pub(crate) const LINE_HEIGHT: f32 = 1.15;

/// A modifier the accessory bar holds for the next key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Latch {
    Ctrl,
    Alt,
    Shift,
}

/// A key pressed on the drawn keyboard or the accessory bar.
#[derive(Debug, Clone, PartialEq)]
pub enum Soft {
    Char(char),
    Key(Key),
}

#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the phone form, not states of one machine"
)]
pub struct Phone {
    /// The pruned active group, not the phone's single visible leaf.
    pub tree: Option<phux_client_core::layout::LayoutNode>,
    context: Option<(phux_protocol::ids::SessionKey, [u8; 16])>,
    pub stage: [f32; 2],
    /// Where the spatial stage lies: what the pane
    /// picker covers, from its own frame over the whole phone.
    pub shell: [f32; 4],
    pub travel: [f32; 2],
    pub picker: bool,
    pub page: Option<navigation::Page>,
    /// A page visit or search edit can change intent without changing panes.
    pub(super) navigation_choice: u64,
    pub(crate) switcher: Option<switcher::Switcher>,
    /// Each session's last picture, kept while the switcher is closed.
    pub(crate) previews: previews::Previews,
    pub query: rune::TextEdit,
    pub composer: composer::Composer,
    /// Words heard for a session, waiting for it to show.
    pub dictation: Option<dictation::Dictation>,
    /// A task heard for a new agent, waiting for the computer.
    pub agent: Option<talk::Agent>,
    /// The long-press menu over a Sessions row.
    pub menu: Option<navigation::Menu>,
    /// The navigation page's laid-out size, so a menu opens on screen.
    pub page_size: [f32; 2],
    /// The top bar's laid-out height: what covers its slot (Settings)
    /// takes as much, so the stage under it stands still.
    pub top_bar_h: f32,
    navigation: Option<spatial::Axis>,
    /// The finger on the terminal, and the coast it left behind.
    touch: Option<touch::Touch>,
    fling: Option<coast::Fling>,
    /// When the host saw its latest touches, to time a lift's speed by.
    pub(crate) stamps: stamps::Stamps,
    /// The changed grid waiting for the keyboard or sheet layout to settle.
    refit: Option<refit::Refit>,
    /// The pane a just-opened fit was proposed for, and the grid it waits on.
    open: refit::Open,
    /// A sideways drag between sessions, or the edge-pulled drawer.
    pub swipe: swipe::Swipe,
    /// Where a finger has the page, the drawer and the canvas, as live values.
    pub follow: follow::Follow,
    /// A page a finger is swiping away, and the live values it binds.
    pub dismiss: dismiss::Dismiss,
    /// The navigation page a child it opened goes back to on closing.
    pub return_to: Option<navigation::Return>,
    /// How far the Sessions list was scrolled, kept while it is closed.
    pub sessions_scroll: navigation::Offset,
    /// Where the Sessions list opens: the kept offset or the current pane.
    pub reveal: Option<navigation::Reveal>,
    pub ctrl: bool,
    pub alt: bool,
    /// Shift held for the next key, or to keep a terminal hold's selection
    /// local while a program tracks the mouse.
    pub shift: bool,
    /// The keyboard's own shift: the next letter is a capital.
    pub capital: bool,
    pub keyboard: bool,
    /// The keyboard shows digits and symbols instead of letters.
    pub symbols: bool,
    /// The arrow pad's drag, while a finger is on it.
    pad: Option<pad::Pad>,
    /// The accessory bar's first-use lessons.
    pub lessons: lessons::Lessons,
    /// Text size by pinch, and the canvas's live scale under it.
    pub pinch: pinch::Pinch,
    /// The system keyboard's edge, as the native host reports it.
    pub ride: ride::Ride,
    /// The session whose pane last left the screen, and whether its end
    /// parked the phone on Sessions ([`ended`]).
    pub(crate) ended: ended::Ended,
}

impl Default for Phone {
    fn default() -> Self {
        Self {
            tree: None,
            context: None,
            stage: [0.0; 2],
            shell: [0.0; 4],
            travel: [0.0; 2],
            picker: false,
            page: None,
            navigation_choice: 0,
            switcher: None,
            previews: previews::Previews::default(),
            query: rune::TextEdit::new(""),
            composer: composer::Composer::default(),
            dictation: None,
            agent: None,
            menu: None,
            page_size: [0.0; 2],
            top_bar_h: 0.0,
            navigation: None,
            touch: None,
            fling: None,
            stamps: stamps::Stamps::default(),
            refit: None,
            open: refit::Open::default(),
            swipe: swipe::Swipe::default(),
            follow: follow::Follow::default(),
            dismiss: dismiss::Dismiss::default(),
            return_to: None,
            sessions_scroll: navigation::Offset::default(),
            reveal: None,
            ctrl: false,
            alt: false,
            shift: false,
            capital: false,
            keyboard: true,
            symbols: false,
            pad: None,
            lessons: lessons::Lessons::default(),
            pinch: pinch::Pinch::default(),
            ride: ride::Ride::default(),
            ended: ended::Ended::default(),
        }
    }
}

impl Phone {
    pub const fn navigating(&self) -> bool {
        self.navigation.is_some()
    }

    pub(super) fn reconcile(
        &mut self,
        tree: Option<phux_client_core::layout::LayoutNode>,
        context: Option<(phux_protocol::ids::SessionKey, [u8; 16])>,
    ) {
        if self.tree != tree || self.context != context {
            self.reset_navigation();
            self.picker = false;
            self.tree = tree;
            self.context = context;
        }
    }

    /// Drop a gesture in flight; whether there was one. Its target was read
    /// from the previous connection's screen. The caller also retires the
    /// terminal touch through Desk's selection/capture cleanup.
    pub(super) fn forget_gesture(&mut self) -> bool {
        let dismissing = self.dismiss.interrupt();
        let moving = dismissing
            || self.navigation.is_some()
            || self.touch.is_some()
            || self.fling.is_some()
            || self.refit.is_some()
            || self.travelling()
            || self.swipe != swipe::Swipe::default();
        self.reset_navigation();
        self.swipe = swipe::Swipe::default();
        self.follow.rest();
        moving
    }

    /// Whether a spatial travel offset is still applied; rest resets it to exactly zero.
    #[expect(clippy::float_cmp, reason = "rest stores an exact zero")]
    fn travelling(&self) -> bool {
        self.travel != [0.0; 2]
    }

    /// Drop a swipe toward a split. A canvas a finger has let go of keeps
    /// springing home at the speed it was handed: a committed swipe's own
    /// focus change lands here, and re-setting its travel would start it
    /// again from rest.
    pub(super) fn reset_navigation(&mut self) {
        if self.navigation.take().is_some() || self.travelling() {
            self.follow.travel_home([0.0; 2]);
        }
        self.travel = [0.0; 2];
        self.fling = None;
        self.refit = None;
    }

    pub const fn latched(&self, latch: Latch) -> bool {
        match latch {
            Latch::Ctrl => self.ctrl,
            Latch::Alt => self.alt,
            Latch::Shift => self.shift,
        }
    }

    /// Let go of every latch: each holds for one key, as a phone's shift does.
    pub(super) const fn release(&mut self) {
        self.ctrl = false;
        self.alt = false;
        self.shift = false;
        self.capital = false;
    }

    /// `soft` as a field types it: a letter takes either shift.
    pub(super) fn for_field(&mut self, soft: Soft) -> Key {
        let key = match soft {
            Soft::Char(c) if self.capital || self.shift => {
                Key::Text(c.to_ascii_uppercase().to_string())
            }
            Soft::Char(c) => Key::Text(c.to_string()),
            Soft::Key(key) => key,
        };
        self.release();
        key
    }

    /// The terminal input for `soft` with what is latched, and the latches
    /// released. A chord with no terminal meaning (⌃ on a symbol) sends
    /// nothing and keeps them, so the lit latch says it is still waiting.
    fn take(&mut self, soft: &Soft) -> Option<Typed> {
        let mods = Mods {
            shift: self.shift,
            ctrl: self.ctrl,
            alt: self.alt,
            ..Mods::default()
        };
        let (key, base) = match soft {
            Soft::Char(c) => {
                let upper = self.capital || (self.shift && !self.ctrl && !self.alt);
                let typed = if upper { c.to_ascii_uppercase() } else { *c };
                (Key::Text(typed.to_string()), Some(c.to_ascii_lowercase()))
            }
            Soft::Key(key) => (key.clone(), None),
        };
        // Alt is Meta here: a phone has no layout characters behind Option.
        let typed = keys::typed(&key, mods, base, None, true)?;
        self.release();
        Some(typed)
    }
}

impl Desk {
    /// Whether a computer over protocol 2 is on the phone.
    pub(crate) fn shows_two(&self) -> bool {
        #[cfg(feature = "line2")]
        let shows = self.on_two().is_some();
        #[cfg(not(feature = "line2"))]
        let shows = false;
        shows
    }

    #[must_use]
    pub fn with_phone(mut self, phone: bool) -> Self {
        self.phone = phone.then(|| Phone {
            keyboard: false,
            ..Phone::default()
        });
        // Rows matter more on a phone: tighter lines unless chosen otherwise.
        let chosen =
            self.prefs.get::<f32>("line_height").is_some() || self.file.line_height.is_some();
        if phone && !chosen {
            self.settings.terminal.line_height = LINE_HEIGHT;
        }
        self
    }

    /// A key from the drawn keyboard or the accessory bar, for whatever has
    /// the keyboard: a field or modal first, else the terminal. Delivery is
    /// synchronous, so closing a field cannot redirect a queued key behind it.
    pub fn soft(&mut self, soft: &Soft, tx: &mut Tx) {
        self.stop_coast();
        if super::native_input::accessory(self, soft, tx) {
            return;
        }
        // Chrome owns drawn keys too, as it owns physical/native keys.
        // Consume one-shot latches; never defer a blocked chord to the PTY.
        if tx.focused().is_some() {
            if let Some(phone) = &mut self.phone {
                phone.release();
            }
            return;
        }
        self.soft_to_terminal(soft);
    }

    fn soft_to_terminal(&mut self, soft: &Soft) {
        let Some(typed) = self.phone.as_mut().and_then(|phone| phone.take(soft)) else {
            return;
        };
        self.restart_blink();
        self.send_typed(&typed);
    }

    /// One tap for a control chord worth its own key (⌃C), terminal only.
    pub fn soft_chord(&mut self, key: char, tx: &mut Tx) {
        if self.modal().is_some() {
            return;
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.release();
            phone.ctrl = true;
        }
        self.soft(&Soft::Char(key), tx);
    }

    /// Hold or let go of `latch`, with a tick as a segment changes.
    pub fn toggle_latch(&mut self, latch: Latch, tx: &mut Tx) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let held = match latch {
            Latch::Ctrl => &mut phone.ctrl,
            Latch::Alt => &mut phone.alt,
            Latch::Shift => &mut phone.shift,
        };
        *held = !*held;
        self.phone_feedback(haptics::Feedback::Step, tx);
    }

    pub const fn toggle_capital(&mut self) {
        if let Some(phone) = self.phone.as_mut() {
            phone.capital = !phone.capital;
        }
    }

    pub const fn toggle_symbols(&mut self) {
        if let Some(phone) = self.phone.as_mut() {
            phone.symbols = !phone.symbols;
        }
    }

    /// A focused app editor can want the keyboard independently of the
    /// terminal's remembered keyboard choice.
    pub fn phone_keyboard_visible(&self) -> bool {
        if self.modal() == Some(Modal::PhoneNavigation) {
            return self.phone.as_ref().is_some_and(|phone| phone.query.focused);
        }
        if self.settings_open {
            self.settings_search_focused()
        } else {
            super::native_input::feature_field_focused(self) || self.terminal_keyboard_requested()
        }
    }

    /// Keep the terminal's keyboard preference when visiting a viewless
    /// resource, but don't mount its keyboard over that resource.
    fn terminal_keyboard_requested(&self) -> bool {
        self.phone.as_ref().is_some_and(|phone| phone.keyboard)
            && !self.shown_resource().is_some_and(|id| self.is_document(id))
    }

    /// Whether a keyboard or the composer has the phone's attention: the
    /// tab strip steps aside for the terminal.
    pub fn phone_typing(&self) -> bool {
        let terminal_keyboard = self.terminal_keyboard_requested()
            && (self.native.is_none()
                || self.shows_two()
                || self.keyboard().is_some_and(|(_, view)| view.is_some()));
        terminal_keyboard
            || self.active_composer().is_some()
            || super::native_input::feature_field_focused(self)
    }

    /// Whether the tab chips step aside while typing. A session's several
    /// tabs keep theirs beside a hardware keyboard, which takes no rows; a
    /// lone tab's New pane still gives its row to the terminal.
    pub fn phone_tabs_tucked(&self) -> bool {
        let several = self.connection.tabs.list.len() > 1;
        self.phone_typing() && !(several && self.hardware_keys_only())
    }

    /// Whether a split tab's pane chips step aside while typing. A
    /// hardware keyboard takes no rows, so they stay, in every tab.
    pub fn phone_panes_tucked(&self) -> bool {
        self.phone_typing() && !self.hardware_keys_only()
    }

    /// A hardware keyboard types with no on-screen keyboard up: at most
    /// iOS's short shortcuts strip sits at the bottom.
    pub(crate) fn hardware_keys_only(&self) -> bool {
        let on_screen = crate::ui::tokens::phone::on_screen_keyboard();
        self.native
            .as_ref()
            .is_some_and(|native| native.hardware_keyboard)
            && self
                .phone
                .as_ref()
                .is_some_and(|phone| phone.ride.inset() < on_screen)
    }

    pub fn toggle_keyboard(&mut self, tx: &mut Tx) {
        if self.modal() == Some(Modal::PhoneNavigation) {
            self.blur_phone_search(tx);
            return;
        }
        if self.settings_open {
            self.blur_settings_search(tx);
            return;
        }
        if super::native_input::feature_field_focused(self) {
            super::native_input::blur_feature_field(self, tx);
            return;
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.keyboard = !phone.keyboard;
            if !phone.keyboard {
                phone.release();
            }
        }
    }

    /// Rune's host: the system lowered the keyboard the terminal asked for
    /// (its own hide key, or Back, which the keyboard takes first). The
    /// terminal's wish follows, so the next tap raises it again rather than
    /// toggling a keyboard nobody sees. True when anything changed.
    pub(crate) const fn phone_keyboard_dismissed(&mut self) -> bool {
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        if !phone.ride.take_dismissed() || !phone.keyboard {
            return false;
        }
        phone.keyboard = false;
        phone.release();
        true
    }

    /// Android's font size, as the phone's view last read it from Rune:
    /// Rune's host has no category to report (`mobile::rune_host`). True
    /// when the chrome's text size changed.
    pub(crate) fn follow_observed_text_scale(&mut self) -> bool {
        crate::ui::tokens::phone::observed_text_scale()
            .is_some_and(|scale| self.follow_text_scale(scale))
    }

    /// Whether the terminal's caret holds the system input method: always
    /// but under Rune's host, where holding it is what raises the soft
    /// keyboard, so it holds it only while the terminal asks for one.
    pub(crate) fn terminal_holds_ime(&self) -> bool {
        !self.rune_hosted() || self.terminal_keyboard_requested()
    }

    /// Whether what has focus takes the input method from the terminal.
    /// Under Rune's host the sheets' idle focus is no field: composition for
    /// the terminal's caret still reaches the terminal.
    pub(crate) fn focus_takes_ime(&self, tx: &Tx) -> bool {
        let idle =
            self.rune_hosted() && tx.focused() == Some(super::native_input::IDLE_FIELD_FOCUS);
        tx.focused().is_some() && !idle
    }

    /// Accessory commands follow the same modal policy as native key chords.
    pub fn phone_commands(&mut self, tx: &mut Tx) {
        if self.modal() == Some(Modal::PhoneNavigation) {
            self.close_phone_navigation();
            self.toggle_palette();
            return;
        }
        if self.settings_open {
            self.blur_settings_search(tx);
        } else if let Some(modal) = self.modal() {
            self.modal_command(modal, crate::keys::Shortcut::Palette, tx);
        } else {
            self.shortcut(crate::keys::Shortcut::Palette, tx);
        }
    }
}

#[cfg(test)]
mod runtime;

#[cfg(test)]
mod tests {
    use phux_protocol::input::key::{ModSet, PhysicalKey};

    use super::*;

    fn atom(typed: Option<Typed>) -> (PhysicalKey, ModSet) {
        match typed {
            Some(Typed::Key(event)) => (event.key, event.mods),
            other => panic!("expected a key atom, got {other:?}"),
        }
    }

    #[test]
    fn a_letter_types_and_the_keyboard_shift_capitalizes_once() {
        let mut phone = Phone::default();
        assert_eq!(phone.take(&Soft::Char('a')), Some(Typed::Text("a".into())));
        phone.capital = true;
        assert_eq!(phone.take(&Soft::Char('a')), Some(Typed::Text("A".into())));
        assert_eq!(phone.take(&Soft::Char('a')), Some(Typed::Text("a".into())));
    }

    #[test]
    fn a_latched_ctrl_makes_a_chord_and_lets_go() {
        let mut phone = Phone {
            ctrl: true,
            ..Phone::default()
        };
        let (key, mods) = atom(phone.take(&Soft::Char('c')));
        assert_eq!(key, PhysicalKey::C);
        assert_eq!(mods, ModSet::CTRL);
        assert!(!phone.ctrl);
        assert_eq!(phone.take(&Soft::Char('c')), Some(Typed::Text("c".into())));
    }

    #[test]
    fn alt_is_meta_and_shift_reaches_named_keys() {
        let mut phone = Phone {
            alt: true,
            ..Phone::default()
        };
        assert_eq!(atom(phone.take(&Soft::Char('b'))).1, ModSet::ALT);
        phone.shift = true;
        let (key, mods) = atom(phone.take(&Soft::Key(Key::Tab)));
        assert_eq!((key, mods), (PhysicalKey::Tab, ModSet::SHIFT));
    }
}
