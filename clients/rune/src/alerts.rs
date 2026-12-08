//! System notifications for what needs you while you are looking elsewhere,
//! and the Dock's count.
//!
//! macOS posts through `rune_notify`, Linux through `notify-send`;
//! where neither can, Settings says so. An alert is posted once, when its item first appears out of sight, and
//! taken back when it is answered or comes into view. Clicks arrive on a
//! system thread, so they queue here for the next poll.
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
use rune_notify::{self as notify, Notification};

use crate::activity::Mark;
use crate::inbox::{self, Item};

#[cfg(target_os = "linux")]
mod linux;

/// Whether this build can post at all.
pub(crate) fn available() -> bool {
    #[cfg(target_os = "linux")]
    return linux::available();
    #[cfg(not(target_os = "linux"))]
    notify::available()
}

/// Raise the window for a clicked alert, where the platform lets an app.
pub(crate) fn bring_to_front() {
    #[cfg(target_os = "linux")]
    linux::bring_to_front();
    #[cfg(not(target_os = "linux"))]
    notify::bring_to_front();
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
    /// It blocks work (a question, a failure, a held action): a screen
    /// reader says it at once instead of after what it is saying.
    pub urgent: bool,
}

/// The alert an item raises. Bells stay in the app.
pub(crate) fn alert(item: &Item) -> Option<Alert> {
    match item {
        Item::Approval(approval) => Some(Alert {
            id: format!("approval:{}", approval.id),
            title: "Approval needed".to_owned(),
            body: format!(
                "{} wants: {}",
                inbox::approval_requester(approval),
                inbox::approval_title(approval)
            ),
            target: Target::Inbox,
            urgent: true,
        }),
        Item::Terminal(waiting) => {
            let who = waiting.agent.as_deref().unwrap_or(&waiting.label);
            // Who, then the status vocabulary's word: the same words the
            // sidebar and every other client say.
            let said = format!("{who} {}", waiting.mark.word());
            let (key, title, body) = match (waiting.mark, &waiting.ask) {
                (Mark::Blocked, Some(ask)) => (format!("ask:{}", ask.id), said, ask.text.clone()),
                (Mark::Blocked, None) => ("blocked".to_owned(), said, waiting.label.clone()),
                (Mark::Done, _) => ("done".to_owned(), said, waiting.label.clone()),
                (Mark::Failed, _) => ("failed".to_owned(), said, waiting.label.clone()),
                _ => return None,
            };
            Some(Alert {
                id: format!("{}:{key}", waiting.terminal),
                title,
                body,
                target: Target::Terminal {
                    id: waiting.terminal.clone(),
                    session: waiting.session.clone(),
                },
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
        (false, false) if cfg!(target_os = "ios") => {
            "This app doesn't post notifications yet. Sessions and Inbox show what needs you."
        }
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

/// Which alerts exist and which are in Notification Center.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    known: HashSet<String>,
    delivered: HashSet<String>,
    targets: HashMap<String, Target>,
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
            self.targets.insert(alert.id.clone(), alert.target.clone());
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

    pub(crate) fn target(&self, id: &str) -> Option<Target> {
        self.targets.get(id).cloned()
    }
}

/// The system side: posting, clicks, and the Dock.
#[derive(Debug)]
pub struct Alerts {
    tracker: Tracker,
    /// Where each alert posted outside the list leads, by id.
    posted: HashMap<String, Target>,
    clicks: Arc<Mutex<Vec<String>>>,
    quiet_until: Option<Instant>,
    badge: usize,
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
            fresh: Vec::new(),
        }
    }
}

impl Alerts {
    /// Hear clicks, waking the app's loop for each.
    pub fn listen(&self, waker: Waker) {
        let clicks = self.clicks.clone();
        let click = move |id: String| {
            clicks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(id);
            waker();
        };
        #[cfg(target_os = "linux")]
        linux::on_click(click);
        #[cfg(not(target_os = "linux"))]
        notify::on_click(move |c| click(c.id));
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
        let replaying = self.quiet_until.is_some_and(|t| Instant::now() < t);
        let changes = self.tracker.sync(alerts, visible, !enabled || replaying);
        if !replaying {
            self.fresh.extend(changes.fresh);
        }
        for alert in changes.post {
            #[cfg(target_os = "linux")]
            linux::post(&alert.id, &alert.title, &alert.body);
            #[cfg(not(target_os = "linux"))]
            notify::post(&Notification::new(alert.id, alert.title).body(alert.body));
        }
        let gone: Vec<&str> = changes.remove.iter().map(String::as_str).collect();
        #[cfg(target_os = "linux")]
        linux::remove(&gone);
        #[cfg(not(target_os = "linux"))]
        notify::remove(&gone);
        let counted = items
            .iter()
            .filter(|item| mode_of(item) != PaneNotify::Off)
            .count();
        if counted != self.badge {
            self.badge = counted;
            crate::dock::badge(self.badge);
        }
    }

    /// Post one alert now, outside the list: an edge, such as a program's
    /// note, with nothing to take back. Posting the same id replaces it.
    pub fn post_now(&mut self, alert: Alert) {
        self.posted.insert(alert.id.clone(), alert.target);
        #[cfg(target_os = "linux")]
        linux::post(&alert.id, &alert.title, &alert.body);
        #[cfg(not(target_os = "linux"))]
        notify::post(&Notification::new(alert.id, alert.title).body(alert.body));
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

    /// Where the clicks since the last call lead.
    pub fn take_clicks(&self) -> Vec<Target> {
        let clicks = std::mem::take(
            &mut *self
                .clicks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        clicks
            .iter()
            .filter_map(|id| {
                self.tracker
                    .target(id)
                    .or_else(|| self.posted.get(id).cloned())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal(n: u32) -> Target {
        Target::Terminal {
            id: ResourceId::local(n),
            session: "s".to_owned(),
        }
    }

    fn raised(id: &str, target: Target) -> Alert {
        Alert {
            id: id.to_owned(),
            title: String::new(),
            body: String::new(),
            target,
            urgent: true,
        }
    }

    #[test]
    fn posts_once_and_takes_it_back_when_gone() {
        let mut t = Tracker::default();
        let a = raised("a", terminal(1));
        let first = t.sync(vec![a.clone()], |_| false, false);
        assert_eq!(first.post, vec![a.clone()]);
        assert!(t.sync(vec![a], |_| false, false).post.is_empty());
        assert_eq!(t.target("a"), Some(terminal(1)));
        let gone = t.sync(Vec::new(), |_| false, false);
        assert_eq!(gone.remove, vec!["a".to_owned()]);
        assert!(t.target("a").is_none());
    }

    #[test]
    fn nothing_posts_for_what_you_can_see() {
        let mut t = Tracker::default();
        let a = raised("a", terminal(1));
        assert!(t.sync(vec![a.clone()], |_| true, false).post.is_empty());
        // Looking away from something already known does not raise it.
        assert!(t.sync(vec![a], |_| false, false).post.is_empty());
    }

    #[test]
    fn looking_at_a_delivered_alert_takes_it_back() {
        let mut t = Tracker::default();
        let a = raised("a", terminal(1));
        t.sync(vec![a.clone()], |_| false, false);
        let seen = t.sync(vec![a], |_| true, false);
        assert_eq!(seen.remove, vec!["a".to_owned()]);
    }

    #[test]
    fn a_replay_while_quiet_stays_quiet_afterwards() {
        let mut t = Tracker::default();
        let a = raised("a", terminal(1));
        assert!(t.sync(vec![a.clone()], |_| false, true).post.is_empty());
        assert!(t.sync(vec![a], |_| false, false).post.is_empty());
    }

    #[test]
    fn a_reader_hears_each_new_alert_once_wherever_it_is() {
        let mut alerts = Alerts::default();
        let item = |n: u32| {
            Item::Terminal(inbox::Waiting {
                terminal: ResourceId::local(n),
                session: "s".to_owned(),
                label: format!("agent {n}"),
                agent: None,
                kind: None,
                mark: Mark::Blocked,
                ask: None,
                host: None,
                background: false,
            })
        };
        let on = |_: &ResourceId| PaneNotify::On;
        alerts.connected();
        alerts.sync(&[item(1)], |_| false, on, true);
        assert!(alerts.take_fresh().is_empty(), "a replay is old news");
        alerts.quiet_until = None;
        // On screen and with notifications off, the reader still hears it.
        alerts.sync(&[item(1), item(2)], |_| true, on, false);
        let fresh = alerts.take_fresh();
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].id, format!("{}:blocked", ResourceId::local(2)));
        assert!(fresh[0].urgent);
        alerts.sync(&[item(1), item(2)], |_| true, on, false);
        assert!(
            alerts.take_fresh().is_empty(),
            "the same item twice is said once"
        );
    }

    #[test]
    fn a_new_question_is_a_new_alert() {
        let mut t = Tracker::default();
        t.sync(vec![raised("a", terminal(1))], |_| false, false);
        let next = t.sync(vec![raised("b", terminal(1))], |_| false, false);
        assert_eq!(next.post.len(), 1);
        assert_eq!(next.remove, vec!["a".to_owned()]);
    }
}
