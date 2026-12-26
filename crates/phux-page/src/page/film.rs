//! The pictures of a page: when the browser draws one, and when the server gets
//! it.

use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use serde_json::{Value, json};

use phux_resource::creator::{Body, NewSnapshot, Tag};

use super::{Order, Page, Said};
use crate::methods;

/// Two pictures are this far apart at least: 30 a second.
const APART: Duration = Duration::from_millis(33);
/// A page that is between two addresses cannot be filmed.
const FILMS_AGAIN: Duration = Duration::from_millis(50);
/// A page that has shown nothing new for so long stands still.
const STILL: Duration = Duration::from_millis(100);
/// The largest picture that phux takes, 4 MiB.
const LARGEST: usize = 4 * 1024 * 1024;

/// One of the two forms that pictures come in.
#[derive(Debug)]
pub(super) struct Outlet {
    pub(super) output: Tag,
    pub(super) format: Tag,
    /// The browser's word for the format.
    pub(super) kind: &'static str,
    pub(super) is_watched: bool,
    /// The server has not taken the last one yet.
    pub(super) is_busy: bool,
    pub(super) newest: Option<Bytes>,
    /// What the server has, which need not come to it again.
    pub(super) given: Bytes,
}

impl Outlet {
    pub(super) fn new(output: &str, format: &str, kind: &'static str) -> Option<Self> {
        Some(Self {
            output: Tag::new(output).ok()?,
            format: Tag::new(format).ok()?,
            kind,
            is_watched: false,
            is_busy: false,
            newest: None,
            given: Bytes::new(),
        })
    }
}

/// When the browser is told to go on, and when to begin again.
///
/// Three pictures may be on their way. What the page shows meanwhile the browser
/// leaves out and never sends, so the last picture of something that moved may be
/// old. It does not say so. Beginning again gives the picture that is there now.
#[derive(Debug)]
pub(super) struct Pace {
    /// Pictures that the browser wants to hear about before it draws the next.
    unanswered: Vec<Value>,
    answered: Instant,
    /// Since it began.
    pictures: u32,
    again: Option<Instant>,
}

impl Pace {
    pub(super) const fn new(now: Instant) -> Self {
        Self {
            unanswered: Vec::new(),
            answered: now,
            pictures: 0,
            again: None,
        }
    }

    fn begins(&mut self) {
        self.unanswered.clear();
        self.pictures = 0;
        self.again = None;
    }

    fn came(&mut self, picture: Value) {
        self.pictures = self.pictures.saturating_add(1);
        self.again = None;
        self.unanswered.push(picture);
    }

    /// When there is something to do though nothing happens.
    fn due(&self, takes_more: bool) -> Option<Instant> {
        let waits = takes_more && !self.unanswered.is_empty();
        let answers = waits.then_some(self.answered + APART);
        [answers, self.again].into_iter().flatten().min()
    }

    fn is_to_begin(&self, now: Instant) -> bool {
        self.again.is_some_and(|at| at <= now)
    }

    /// The pictures to answer now.
    fn answers(&mut self, now: Instant) -> Vec<Value> {
        if self.unanswered.is_empty() || self.answered + APART > now {
            return Vec::new();
        }
        self.answered = now;
        self.again = (self.pictures > 1).then_some(now + STILL);
        std::mem::take(&mut self.unanswered)
    }
}

impl Page {
    fn takes_more(&self) -> bool {
        self.outlets.iter().all(|one| !one.is_busy)
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.pace.due(self.takes_more())
    }

    pub(super) fn film_if_due(&mut self) {
        let now = Instant::now();
        if self.pace.is_to_begin(now) {
            self.film();
        }
        if !self.takes_more() {
            return;
        }
        for picture in self.pace.answers(now) {
            let taken = json!({"sessionId": picture});
            self.tools.say("Page.screencastFrameAck", &taken);
        }
    }

    pub(super) fn outlet(&mut self, output: &Tag) -> &mut Outlet {
        let [picture, sharp] = &mut self.outlets;
        if sharp.output == *output {
            sharp
        } else {
            picture
        }
    }

    /// Have the browser draw for whoever looks, or for nobody.
    pub(super) fn film(&mut self) {
        self.pace.begins();
        self.tools.say("Page.stopScreencast", &json!({}));
        let Some(kind) = self.films() else {
            return;
        };
        let films = json!({
            "format": kind, "quality": 80,
            "maxWidth": self.size.width / self.shrunk,
            "maxHeight": self.size.height / self.shrunk,
        });
        let (tools, orders) = (self.tools.clone(), self.orders.clone());
        // A page that is busy answers late, and may be stopped meanwhile.
        tokio::task::spawn_local(async move {
            if tools.ask("Page.startScreencast", films).await.is_err() {
                let _ = orders.send(Order::NotFilmed);
            }
        });
    }

    pub(super) fn film_soon(&mut self) {
        self.pace.again = Some(Instant::now() + FILMS_AGAIN);
    }

    /// The form it is filmed in. When both are wanted, the other one is drawn
    /// beside each picture of the film.
    fn films(&self) -> Option<&'static str> {
        let watched = self.outlets.iter().find(|one| one.is_watched);
        watched.map(|one| one.kind)
    }

    /// Give the server what it is ready for.
    pub(super) fn shows(&mut self) {
        for one in &mut self.outlets {
            if one.is_busy || !one.is_watched {
                continue;
            }
            let Some(body) = one.newest.take() else {
                continue;
            };
            if one.given == body {
                continue;
            }
            one.given.clone_from(&body);
            one.is_busy = true;
            let picture = NewSnapshot {
                format: one.format.clone(),
                size: Some(self.size),
                body: Body(body),
            };
            self.voice.say(Said::Picture(one.output.clone(), picture));
        }
    }

    pub(super) fn filmed(&mut self, about: &Value) {
        self.pace.came(about["sessionId"].clone());
        let Some(kind) = self.films() else {
            return;
        };
        let Some(body) = about["data"]
            .as_str()
            .and_then(|data| STANDARD.decode(data).ok())
            .map(Bytes::from)
        else {
            return;
        };
        if body.len() > LARGEST {
            self.shrunk *= 2;
            return self.film();
        }
        let mut beside = None;
        for one in &mut self.outlets {
            if one.kind == kind {
                one.newest = Some(body.clone());
            } else if one.is_watched {
                beside = Some((one.output.clone(), one.kind));
            }
        }
        if let Some((output, kind)) = beside {
            self.draw(output, kind);
        }
    }

    fn draw(&self, output: Tag, kind: &'static str) {
        let (tools, orders) = (self.tools.clone(), self.orders.clone());
        tokio::task::spawn_local(async move {
            let drawn = methods::draw(&tools, kind).await;
            if let Ok(body) = drawn {
                // It may be over by now.
                let _ = orders.send(Order::Drawn(output, body));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_alone_is_answered_and_nothing_begins_again() {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        pace.came(json!(1));
        assert!(pace.answers(start).is_empty(), "30 a second");
        let now = start + APART;
        assert_eq!(pace.due(true), Some(now));
        assert_eq!(pace.due(false), None);
        assert_eq!(pace.answers(now), [json!(1)]);
        assert_eq!(pace.due(true), None);
    }

    #[test]
    fn what_moved_and_stands_still_is_begun_again_once() {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        pace.came(json!(1));
        pace.came(json!(2));
        let answered = start + APART;
        assert_eq!(pace.answers(answered).len(), 2);
        // It still moves.
        pace.came(json!(3));
        assert!(!pace.is_to_begin(answered + STILL));
        let answered = answered + APART;
        assert_eq!(pace.answers(answered).len(), 1);
        assert_eq!(pace.due(true), Some(answered + STILL));
        assert!(pace.is_to_begin(answered + STILL));
        pace.begins();
        pace.came(json!(4));
        assert_eq!(pace.answers(answered + STILL + APART).len(), 1);
        assert_eq!(pace.due(true), None);
    }
}
