//! System notifications for what needs you while you are looking elsewhere,
//! and the Dock's count, bounce and sounds ([`policy`]).
//!
//! macOS posts through `rune_notify`, Linux through `notify-send`;
//! where neither can, Settings says so. An alert is raised once, when its
//! item first appears out of sight, and taken back when it is answered or
//! comes into view. A held action's notification approves or denies it, and
//! an agent's question takes an answer, where the system offers buttons
//! ([`actions`]). Clicks arrive on a system thread, so they queue here for
//! the next poll.
//!
//! Every alert also queues once, wherever it is, for a screen reader to say
//! (`Alerts::take_fresh`): someone typing in one pane hears that another
//! agent asked, finished or failed, as the badge shows it to everyone else.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::PaneNotify;
use rune::Waker;
#[cfg(not(target_os = "linux"))]
use rune_notify as notify;
use rune_notify::Click;

use crate::activity::Mark;
use crate::inbox::{self, Item};

mod actions;
pub(crate) mod bell;
#[cfg(target_os = "linux")]
mod linux;
mod policy;

pub(crate) use actions::{Actions, Picked};
pub(crate) use policy::{Policy, Sound, Status};

/// Whether this build can post at all.
pub(crate) fn available() -> bool {
    #[cfg(target_os = "linux")]
    return linux::available();
    #[cfg(not(target_os = "linux"))]
    notify::available()
}

/// Raise the window for a clicked alert, where the platform lets an app.
#[cfg(not(test))]
pub(crate) fn bring_to_front() {
    #[cfg(target_os = "linux")]
    linux::bring_to_front();
    #[cfg(not(target_os = "linux"))]
    notify::bring_to_front();
}

/// Ask the system for leave to post now, while the person is here, not at
/// the first alert, which often comes while Rune is hidden. Once decided,
/// nothing shows. The same silent options [`post`] asks with.
#[cfg(all(not(test), target_os = "macos"))]
pub(crate) fn ask_permission() {
    if notify::available() {
        notify::request_permission(|_| {});
    }
}

/// No system question elsewhere: posting needs no leave.
#[cfg(all(not(test), not(target_os = "macos")))]
pub(crate) const fn ask_permission() {}

/// Tests count the asking instead.
#[cfg(test)]
pub(crate) fn ask_permission() {
    ASKED.set(ASKED.get() + 1);
}

#[cfg(test)]
thread_local! {
    /// How often a test's window would have asked to post.
    pub(crate) static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How often a test's window would have come forward.
    pub(crate) static BROUGHT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Alerts posted since the last [`take_posted`] call in tests.
    static POSTED: std::cell::RefCell<Vec<Alert>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Alerts posted since the last call, in tests.
#[cfg(test)]
pub(crate) fn take_posted() -> Vec<Alert> {
    POSTED.take()
}

/// Tests count the window coming forward instead.
#[cfg(test)]
pub(crate) fn bring_to_front() {
    BROUGHT.set(BROUGHT.get() + 1);
}

/// How long after a connection opens items count as old news: the server
/// replays what was already waiting.
const SETTLE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Terminal { id: ResourceId, session: String },
    Inbox,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub id: String,
    pub title: String,
    pub body: String,
    pub target: Target,
    /// The status it reports, which [`Policy`] reads; `None` for a
    /// program's own note.
    pub status: Option<Status>,
    pub actions: Actions,
    /// It blocks work (a question, a failure, a held action): a screen
    /// reader says it at once instead of after what it is saying.
    pub urgent: bool,
}

/// The alert an item raises.
pub(crate) fn alert(item: &Item) -> Option<Alert> {
    match item {
        Item::Approval(approval) => Some(Alert {
            id: format!("approval:{}", approval.id),
            title: "Approval needed".to_owned(),
            body: format!(
                "{}, asked by {}",
                inbox::approval_title(approval),
                inbox::approval_requester(approval)
            ),
            target: Target::Inbox,
            status: Some(Status::Blocked),
            actions: Actions::Decide {
                approval: approval.id.clone(),
            },
            urgent: true,
        }),
        Item::Terminal(waiting) => {
            // Who, then the status vocabulary's word: the same words the
            // sidebar and every other client say. A plain pane's tab name
            // is where, not who, so it goes in the body.
            let who = waiting.agent.as_deref().unwrap_or("A terminal");
            let said = format!("{who} {}", waiting.mark.word());
            let question = |ask: &crate::activity::Ask| match waiting.agent {
                Some(_) => ask.text.clone(),
                None => format!("{}: {}", waiting.label, ask.text),
            };
            let (key, title, body) = match (waiting.mark, &waiting.ask) {
                (Mark::Blocked, Some(ask)) => (format!("ask:{}", ask.id), said, question(ask)),
                (Mark::Blocked, None) => ("blocked".to_owned(), said, waiting.label.clone()),
                (Mark::Done, _) => ("done".to_owned(), said, waiting.label.clone()),
                (Mark::Failed, _) => ("failed".to_owned(), said, waiting.label.clone()),
                (Mark::Bell, _) => ("bell".to_owned(), said, waiting.label.clone()),
                _ => return None,
            };
            // Typing answers a question the terminal asks; the agent
            // protocol's own questions are answered where they're asked.
            let actions = match &waiting.ask {
                Some(ask) if waiting.mark == Mark::Blocked && ask.answerable() => Actions::Reply {
                    terminal: waiting.terminal.clone(),
                    question: ask.id.clone(),
                },
                _ => Actions::None,
            };
            Some(Alert {
                id: format!("{}:{key}", waiting.terminal),
                title,
                body,
                target: Target::Terminal {
                    id: waiting.terminal.clone(),
                    session: waiting.session.clone(),
                },
                status: Status::of(waiting.mark),
                actions,
                urgent: waiting.mark != Mark::Done,
            })
        }
    }
}

/// What Settings can truthfully promise.
pub(crate) const fn notifications_detail(available: bool, macos: bool) -> &'static str {
    match (available, macos) {
        (true, _) => "When an agent asks, finishes, or an action is held, and you're elsewhere.",
        (false, true) => "Needs the installed app; this build can't post.",
        (false, false) => {
            "Needs notify-send (libnotify). The sidebar and inbox show what needs you."
        }
    }
}

/// What one sync asks of the system.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    pub post: Vec<Alert>,
    pub remove: Vec<String>,
    /// Alerts first seen this sync, posted or not: on screen, quiet or with
    /// notifications off, a screen reader still hears them once.
    pub fresh: Vec<Alert>,
}

/// Which alerts exist and which were raised.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    known: HashSet<String>,
    delivered: HashSet<String>,
    targets: HashMap<String, (Target, Actions)>,
}

impl Tracker {
    /// Fold the current list in. `visible` says the person can see an alert's
    /// subject now; `quiet` records without posting.
    pub(crate) fn sync(
        &mut self,
        alerts: Vec<Alert>,
        visible: impl Fn(&Target) -> bool,
        quiet: bool,
    ) -> Changes {
        let mut changes = Changes::default();
        let present: HashSet<String> = alerts.iter().map(|a| a.id.clone()).collect();
        self.known.retain(|id| present.contains(id));
        self.targets.retain(|id, _| present.contains(id));
        let gone: Vec<String> = self
            .delivered
            .iter()
            .filter(|id| !present.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            self.delivered.remove(&id);
            changes.remove.push(id);
        }
        for alert in alerts {
            let seen = visible(&alert.target);
            let new = self.known.insert(alert.id.clone());
            let led = (alert.target.clone(), alert.actions.clone());
            self.targets.insert(alert.id.clone(), led);
            if new {
                changes.fresh.push(alert.clone());
            }
            if seen {
                if self.delivered.remove(&alert.id) {
                    changes.remove.push(alert.id);
                }
            } else if new && !quiet {
                self.delivered.insert(alert.id.clone());
                changes.post.push(alert);
            }
        }
        changes
    }

    #[cfg(test)]
    pub(crate) fn target(&self, id: &str) -> Option<Target> {
        self.targets.get(id).map(|(target, _)| target.clone())
    }

    fn led(&self, id: &str) -> Option<&(Target, Actions)> {
        self.targets.get(id)
    }
}

/// The system side: posting, clicks, and the Dock.
#[derive(Debug)]
pub struct Alerts {
    tracker: Tracker,
    /// Where each alert posted outside the list leads, by id.
    posted: HashMap<String, Target>,
    clicks: Arc<Mutex<Vec<Click>>>,
    quiet_until: Option<Instant>,
    badge: usize,
    /// What each status does (`[rune.activity]`).
    pub(crate) policy: Policy,
    /// The Dock's bounce for each raised alert, until it's seen.
    bouncing: HashMap<String, isize>,
    /// The pane a bell lit where you can see it.
    pub(crate) bell: bell::Bell,
    /// New since a screen reader was last told, past the replay.
    fresh: Vec<Alert>,
}

impl Default for Alerts {
    fn default() -> Self {
        Self {
            tracker: Tracker::default(),
            posted: HashMap::new(),
            clicks: Arc::new(Mutex::new(Vec::new())),
            quiet_until: None,
            badge: 0,
            policy: Policy::default(),
            bouncing: HashMap::new(),
            bell: bell::Bell::default(),
            fresh: Vec::new(),
        }
    }
}

/// Post `alert`, with `sound` where the system plays it with the
/// notification (Linux); elsewhere the sound plays on its own.
fn post(alert: &Alert, sound: &Sound) {
    #[cfg(test)]
    POSTED.with_borrow_mut(|posted| posted.push(alert.clone()));
    #[cfg(target_os = "linux")]
    linux::post(&alert.id, &alert.title, &alert.body, sound);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = sound;
        notify::post(&actions::notification(alert));
    }
}

fn take_back(ids: &[String]) {
    let gone: Vec<&str> = ids.iter().map(String::as_str).collect();
    #[cfg(target_os = "linux")]
    linux::remove(&gone);
    #[cfg(not(target_os = "linux"))]
    notify::remove(&gone);
}

impl Alerts {
    /// Hear clicks, waking the app's loop for each.
    pub fn listen(&self, waker: Waker) {
        let clicks = self.clicks.clone();
        let click = move |click: Click| {
            clicks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(click);
            waker();
        };
        #[cfg(target_os = "linux")]
        linux::on_click(move |id| {
            click(Click {
                id,
                info: Vec::new(),
            });
        });
        #[cfg(not(target_os = "linux"))]
        notify::on_click(click);
    }

    /// A connection opened: what it replays is not news.
    pub fn connected(&mut self) {
        self.quiet_until = Some(Instant::now() + SETTLE);
    }

    /// Fold the inbox in. A pane whose `mode` is not `on` raises no alert,
    /// and one that is `off` leaves the Dock's count too.
    pub fn sync(
        &mut self,
        items: &[Item],
        visible: impl Fn(&Target) -> bool,
        mode: impl Fn(&ResourceId) -> PaneNotify,
        enabled: bool,
    ) {
        let mode_of = |item: &Item| match item {
            Item::Terminal(waiting) => mode(&waiting.terminal),
            Item::Approval(_) => PaneNotify::On,
        };
        let alerts = items
            .iter()
            .filter(|item| mode_of(item).alerts())
            .filter_map(alert)
            .collect();
        let replaying = self.replaying();
        let changes = self.tracker.sync(alerts, visible, !enabled || replaying);
        if !replaying {
            self.fresh.extend(changes.fresh);
        }
        for alert in changes.post {
            self.raise(alert, true);
        }
        for id in &changes.remove {
            if let Some(request) = self.bouncing.remove(id) {
                crate::dock::stop_attention(request);
            }
        }
        take_back(&changes.remove);
        let counted = items
            .iter()
            .filter(|item| mode_of(item) != PaneNotify::Off && self.counts(item))
            .count();
        if counted != self.badge {
            self.badge = counted;
            crate::dock::badge(self.badge);
        }
    }

    fn replaying(&self) -> bool {
        self.quiet_until.is_some_and(|t| Instant::now() < t)
    }

    /// What one newly raised alert does: a notification, a bounce, a
    /// sound, as its status's channels say.
    fn raise(&mut self, alert: Alert, track_bounce: bool) {
        let Some(status) = alert.status else {
            return post(&alert, &Sound::Off);
        };
        let channels = self.policy.of(status);
        if channels.notify {
            post(&alert, &channels.sound);
        }
        // Linux plays a notification's sound with it.
        if !(cfg!(target_os = "linux") && channels.notify) {
            crate::dock::play(&channels.sound);
        }
        if channels.bounce
            && let Some(request) = crate::dock::attention(status == Status::Blocked)
            && track_bounce
        {
            self.bouncing.insert(alert.id, request);
        }
    }

    /// Raise one alert now, outside the list: an edge (such as an agent
    /// finishing in a focused pane), following its status's channels without
    /// adding a persistent inbox or Dock badge.
    pub fn raise_edge(&mut self, alert: Alert) {
        if self.replaying() {
            return;
        }
        self.posted.insert(alert.id.clone(), alert.target.clone());
        self.raise(alert, false);
    }

    /// Whether `item` counts on the Dock's badge.
    fn counts(&self, item: &Item) -> bool {
        let status = match item {
            Item::Approval(_) => Some(Status::Blocked),
            Item::Terminal(waiting) => Status::of(waiting.mark),
        };
        status.is_some_and(|status| self.policy.of(status).badge)
    }

    /// Post one alert now, outside the list: an edge, such as a program's
    /// note, with nothing to take back. Posting the same id replaces it.
    pub fn post_now(&mut self, alert: &Alert) {
        self.posted.insert(alert.id.clone(), alert.target.clone());
        post(alert, &Sound::Off);
    }

    /// A click as the system would deliver it.
    #[cfg(test)]
    pub(crate) fn deliver(&self, click: Click) {
        self.clicks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(click);
    }

    /// The alerts new since the last call, past a connection's replay and
    /// each once, for a screen reader to say.
    pub fn take_fresh(&mut self) -> Vec<Alert> {
        std::mem::take(&mut self.fresh)
    }

    /// Whether a click is waiting for `take_clicks`.
    pub fn clicked(&self) -> bool {
        !self
            .clicks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    }

    /// What the clicks since the last call ask for.
    pub fn take_clicks(&self) -> Vec<Picked> {
        let clicks = std::mem::take(
            &mut *self
                .clicks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        clicks
            .iter()
            .filter_map(|click| {
                if let Some((target, actions)) = self.tracker.led(&click.id) {
                    return Some(actions::picked(click, target, actions));
                }
                let target = self.posted.get(&click.id)?;
                Some(Picked::Open(target.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
