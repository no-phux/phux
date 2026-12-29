//! Finite app-owned editing targets. Unknown or inert fields fail closed.
use rune::edit::EditOutcome;
use rune::{Key, KeyEvent, Runtime, TextEdit, Tx};

use super::super::phone::composer;
use super::super::questions::Owner;
use super::super::{Desk, input::Modal};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desk) enum Field {
    Palette,
    Find,
    Settings,
    Rename,
    Inbox,
    Machine,
    PhoneSessions,
    Composer(composer::Owner),
    Question {
        owner: Owner,
        field: String,
        multiline: bool,
    },
    /// Part of an answer to a computer over protocol 2.
    #[cfg(feature = "line2")]
    Answer(Box<crate::server::inbox::writing::Writing>),
    Feature(crate::features::NativeField),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Field(Field, String),
    Terminal(String),
    Control(String),
}

impl Field {
    pub(super) fn resolve(d: &Desk, key: &str, connection: &str) -> Option<(Self, String)> {
        let found = match (key, d.modal()) {
            ("phone-session-query", Some(Modal::PhoneNavigation)) if d.phone_sessions_open() => {
                (Self::PhoneSessions, "phone-sessions".into())
            }
            (composer::FIELD, None) => {
                let owner = d.active_composer()?.clone();
                let identity = format!("{owner:?}");
                (Self::Composer(owner), identity)
            }
            ("palette-query", Some(Modal::Palette)) => {
                (Self::Palette, format!("{:?}", d.palette_mode))
            }
            ("find-query", Some(Modal::FindField)) => (
                Self::Find,
                format!(
                    "{:?}",
                    d.connection.shown.as_ref().map(|s| (&s.resource, s.view))
                ),
            ),
            ("settings-query", Some(Modal::Settings)) if d.settings_search_focused() => {
                (Self::Settings, "settings".into())
            }
            ("rename-field", Some(Modal::Rename)) => {
                (Self::Rename, format!("{:?}", d.connection.tabs.renaming))
            }
            ("inbox-reply", Some(Modal::Inbox)) => (Self::Inbox, inbox_owner(d)?),
            ("machine-field", Some(Modal::Machines)) => (Self::Machine, "machine".into()),
            (_, Some(Modal::FeatureField)) => {
                return Self::feature(d, key, connection).or_else(|| Self::question(d, key));
            }
            (_, None) => {
                return Self::question(d, key).or_else(|| Self::feature(d, key, connection));
            }
            #[cfg(feature = "line2")]
            (_, Some(Modal::Inbox)) if d.server().is_some() => {
                let server = d.server()?;
                let writing = server.answers.named(&server.computer, key)?;
                (Self::Answer(Box::new(writing)), key.to_owned())
            }
            (_, Some(Modal::Inbox)) => return Self::question(d, key),
            _ => return None,
        };
        Some(found)
    }

    fn feature(d: &Desk, key: &str, connection: &str) -> Option<(Self, String)> {
        if !super::feature_input_allowed(d) || !super::live_client_current(d) {
            return None;
        }
        let field = crate::features::native_field_resolve(d, key, connection)?;
        let identity = field.identity();
        Some((Self::Feature(field), identity))
    }

    pub(super) fn question(d: &Desk, key: &str) -> Option<(Self, String)> {
        let questions = &d.inbox.questions;
        let mut matching = questions.views.iter().flat_map(|(terminal, (_, view))| {
            view.questions.iter().filter_map(move |question| {
                let owner = questions.owner(terminal, &question.id)?;
                let draft = questions.enabled(owner)?;
                let field = draft
                    .texts
                    .keys()
                    .find(|field| key == owner.field_key(field))?;
                Some(Self::Question {
                    owner: owner.clone(),
                    field: field.clone(),
                    multiline: question.kind == "editor",
                })
            })
        });
        let field = matching.next()?;
        // If two published entries resolve to the same widget, don't guess.
        matching.next().is_none().then(|| (field, key.to_owned()))
    }

    pub(super) fn edit<'a>(&self, d: &'a Desk) -> Option<&'a TextEdit> {
        Some(match self {
            Self::Palette => &d.palette_query,
            Self::Find => &d.connection.find_query,
            Self::Settings => &d.settings_ui.query,
            Self::Rename => &d.connection.tabs.rename_field,
            Self::Inbox => &d.inbox.reply,
            Self::Machine => &d.machines.field,
            Self::PhoneSessions => &d.phone.query,
            Self::Composer(owner) => &d.composer_draft(owner)?.edit,
            Self::Question { owner, field, .. } => d.inbox.questions.field(owner, field)?,
            #[cfg(feature = "line2")]
            Self::Answer(writing) => d.server()?.answers.text(writing)?,
            Self::Feature(field) => field.edit(d)?,
        })
    }

    pub(super) fn edit_mut<'a>(&self, d: &'a mut Desk) -> Option<&'a mut TextEdit> {
        Some(match self {
            Self::Palette => &mut d.palette_query,
            Self::Find => &mut d.connection.find_query,
            Self::Settings => &mut d.settings_ui.query,
            Self::Rename => &mut d.connection.tabs.rename_field,
            Self::Inbox => &mut d.inbox.reply,
            Self::Machine => &mut d.machines.field,
            Self::PhoneSessions => &mut d.phone.query,
            Self::Composer(owner) => &mut d.phone.composer.draft_mut(owner)?.edit,
            Self::Question { owner, field, .. } => d.inbox.questions.field_mut(owner, field)?,
            #[cfg(feature = "line2")]
            Self::Answer(writing) => (d.phone.server_mut()?.server.answers).writes(writing)?,
            Self::Feature(field) => field.edit_mut(d)?,
        })
    }

    pub(super) fn cancel_composition(&self, d: &mut Desk) {
        match self {
            Self::Question { owner, field, .. } => {
                d.inbox.questions.cancel_field_composition(owner, field);
            }
            Self::Feature(field) => field.cancel_composition(d),
            _ => {
                if let Some(edit) = self.edit_mut(d) {
                    edit.cancel_composition();
                }
            }
        }
    }

    pub(super) fn changed(&self, d: &mut Desk, tx: &mut Tx) {
        match self {
            Self::Palette => d.palette_edited(),
            Self::Find => d.run_search(),
            Self::PhoneSessions => d.phone_search_edited(tx),
            Self::Settings => d.settings_search_edited(tx),
            Self::Feature(field) => field.changed(d, tx),
            _ => {}
        }
    }

    pub(super) fn label(&self) -> Option<&'static str> {
        match self {
            Self::Composer(_) => Some("Terminal message"),
            Self::Feature(field) => field.label(),
            _ => None,
        }
    }

    pub(super) fn multiline(&self) -> bool {
        match self {
            Self::Composer(_)
            | Self::Question {
                multiline: true, ..
            } => true,
            #[cfg(feature = "line2")]
            Self::Answer(writing) => writing.is_multiline(),
            Self::Feature(field) => field.multiline(),
            _ => false,
        }
    }

    pub(super) fn key(&self, d: &mut Desk, event: &KeyEvent, tx: &mut Tx) {
        if self.navigation_key(d, event, tx) {
            return;
        }
        if event.key == Key::Enter && !self.multiline() {
            return self.submit(d, tx);
        }
        if self.edit_key(d, event, tx).blur {
            if let Some(edit) = self.edit_mut(d) {
                edit.focused = false;
            }
            tx.blur();
        }
    }

    fn navigation_key(&self, d: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
        match self {
            Self::Palette => event.key != Key::Enter && d.palette_key(event, tx),
            Self::Find => d.find_key(event, tx),
            Self::Settings => d.settings_field_key(event, tx),
            Self::Rename => d.rename_key(event, tx),
            Self::Inbox => d.inbox_key(event, tx),
            #[cfg(feature = "line2")]
            Self::Answer(_) if event.key == Key::Escape => d.inbox_key(event, tx),
            #[cfg(feature = "line2")]
            Self::Answer(_) => false,
            Self::Machine if event.key == Key::Escape && d.dismiss_surface(Modal::Machines) => {
                tx.blur();
                true
            }
            Self::PhoneSessions => d.phone_navigation_key(event, tx),
            Self::Composer(_) if event.key == Key::Escape => {
                d.close_composer(tx);
                true
            }
            Self::Feature(field) => field.key(d, event, tx),
            Self::Machine | Self::Composer(_) | Self::Question { .. } => false,
        }
    }

    pub(in crate::desk) fn edit_key(
        &self,
        d: &mut Desk,
        event: &KeyEvent,
        tx: &mut Tx,
    ) -> EditOutcome {
        let Some(edit) = self.edit_mut(d) else {
            return EditOutcome::default();
        };
        let before = edit.text.clone();
        let outcome = edit.key(event, None);
        if outcome.submit && self.multiline() {
            edit.insert("\n");
        }
        if edit.text != before {
            self.changed(d, tx);
        }
        outcome
    }

    fn submit(&self, d: &mut Desk, tx: &mut Tx) {
        match self {
            Self::Palette => d.palette_run(None, tx),
            Self::Rename => d.submit_rename(tx),
            Self::Machine => d.add_typed_machine(),
            Self::PhoneSessions => d.blur_phone_search(tx),
            Self::Question { owner, .. } => d.answer_question(owner, None),
            #[cfg(feature = "line2")]
            Self::Answer(writing) if writing.is_whole() => {
                if let Some(on) = d.phone.server_mut() {
                    on.server.answer(writing.key.block, &writing.ask);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn resolve(rt: &Runtime<Desk>) -> Option<Target> {
    resolve_with(&rt.state, || rt.elements())
}

pub(super) fn resolve_with(
    d: &Desk,
    elements: impl FnOnce() -> Vec<rune::ElementInfo>,
) -> Option<Target> {
    if d.native.as_ref().is_some_and(|n| !n.active) {
        return None;
    }
    let connection = super::connection_key(d);
    if let Some(control) = control(d, &connection) {
        return Some(control);
    }
    if let Some(element) = elements()
        .into_iter()
        .find(|e| e.focused && !e.inert && !e.exiting)
    {
        return focused_field(d, &element, &connection)
            .or_else(|| keeps_terminal(d, &element).then(|| terminal(d, &connection))?);
    }
    match d.modal() {
        Some(_) => None,
        None => terminal(d, &connection),
    }
}

fn terminal(d: &Desk, connection: &str) -> Option<Target> {
    if d.native.is_some() && super::accessory::editing(d) {
        return None;
    }
    #[cfg(feature = "line2")]
    if let Some(server) = d.server() {
        let pane = server.pane.as_ref().filter(|pane| pane.takes_typing())?;
        let block = pane.block;
        return Some(Target::Terminal(format!("{connection}:two:{block}")));
    }
    let shown = d.connection.shown.as_ref()?;
    let id = &shown.resource;
    if d.is_document(id) {
        // A screen that takes input types as a terminal does.
        return (d.document_input_frame(id).is_some())
            .then(|| Target::Terminal(format!("{connection}:{id}")));
    }
    if crate::features::draws(d, id).is_some() {
        return None;
    }
    Some(Target::Terminal(format!(
        "{connection}:{}:{:?}",
        shown.resource, shown.view?
    )))
}

/// On a phone, a press on the terminal's own answer chips, or the focus its
/// pane takes back once a question card goes, types nothing: the keyboard
/// stays with the terminal instead of going down while the app still shows
/// its key bar.
fn keeps_terminal(d: &Desk, element: &rune::ElementInfo) -> bool {
    let (Some(shown), Some(key)) = (d.connection.shown.as_ref(), element.key.as_deref()) else {
        return false;
    };
    let id = &shown.resource;
    d.modal().is_none()
        && (key == format!("{}{id}", crate::ui::questions::PANE_HOST)
            || key.starts_with(&format!("chip-{id}-")))
}

fn focused_field(d: &Desk, element: &rune::ElementInfo, connection: &str) -> Option<Target> {
    if !super::editor_candidate(element) {
        return None;
    }
    let (field, owner) = Field::resolve(d, element.key.as_deref()?, connection)?;
    Some(Target::Field(
        field,
        format!("{connection}:{owner}:{}", element.path),
    ))
}

fn control(d: &Desk, connection: &str) -> Option<Target> {
    let owner = match d.modal()? {
        Modal::Confirm => format!("confirm:{:?}", d.pending),
        Modal::PhonePicker => "picker".into(),
        Modal::PhoneNavigation if !d.phone_sessions_open() => {
            format!("phone-navigation:{:?}", d.phone_page())
        }
        _ => return None,
    };
    Some(Target::Control(format!("{connection}:{owner}")))
}

fn inbox_owner(d: &Desk) -> Option<String> {
    let items = d.inbox_items();
    let crate::inbox::Item::Terminal(waiting) = items.get(d.picked_index(&items)?)? else {
        return None;
    };
    let ask = waiting.ask.as_ref()?;
    if !ask.answerable() {
        return None;
    }
    Some(format!("{}:{}:{ask:?}", waiting.terminal, waiting.session))
}
