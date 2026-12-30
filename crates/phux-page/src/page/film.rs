//! The pictures of a page: when the browser draws one, and when the server gets
//! it.

use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use phux_resource::creator::Tag;
use phux_tile::{LARGEST, Outlet};

use super::{Film, Page};
use crate::methods;

/// Two pictures are this far apart at least: 30 a second.
const APART: Duration = Duration::from_millis(33);
/// A page that is between two addresses cannot be filmed.
const FILMS_AGAIN: Duration = Duration::from_millis(50);
/// A page that has shown nothing new for so long stands still.
const STILL: Duration = Duration::from_millis(100);
/// The browser's word for a format.
fn kind(one: &Outlet) -> &str {
    let format = one.format();
    format.strip_prefix("image/").unwrap_or(format)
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
    /// The same after the browser refused. A late picture of the film before
    /// changes nothing about that.
    retry: Option<Instant>,
}

impl Pace {
    pub(super) const fn new(now: Instant) -> Self {
        Self {
            unanswered: Vec::new(),
            answered: now,
            pictures: 0,
            again: None,
            retry: None,
        }
    }

    fn begins(&mut self) {
        self.unanswered.clear();
        self.pictures = 0;
        self.again = None;
        self.retry = None;
    }

    /// The browser would not begin, as a page between two addresses cannot be
    /// filmed.
    fn refused(&mut self, now: Instant) {
        self.retry = Some(now + FILMS_AGAIN);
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
        [answers, self.again, self.retry]
            .into_iter()
            .flatten()
            .min()
    }

    fn is_to_begin(&self, now: Instant) -> bool {
        let mut due = [self.again, self.retry].into_iter().flatten();
        due.any(|at| at <= now)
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
        self.outlets.iter().all(|one| !one.is_busy())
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

    pub(super) fn drawn(&mut self, output: &Tag, body: Vec<u8>) {
        let mut all = self.outlets.iter_mut();
        if let Some(one) = all.find(|one| one.output() == output) {
            one.draw(body.into());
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
        let (tools, film) = (self.tools.clone(), self.film.clone());
        // A page that is busy answers late, and may be stopped meanwhile.
        tokio::task::spawn_local(async move {
            if tools.ask("Page.startScreencast", films).await.is_err() {
                let _ = film.send(Film::Fails);
            }
        });
    }

    pub(super) fn film_soon(&mut self) {
        self.pace.refused(Instant::now());
    }

    /// The form it is filmed in. When both are wanted, the other one is drawn
    /// beside each picture of the film.
    fn films(&self) -> Option<&str> {
        let watched = self.outlets.iter().find(|one| one.is_watched());
        watched.map(kind)
    }

    /// Give the server what it is ready for.
    pub(super) fn shows(&mut self) {
        for one in &mut self.outlets {
            one.show(self.size, &self.voice);
        }
    }

    pub(super) fn filmed(&mut self, about: &Value) {
        self.pace.came(about["sessionId"].clone());
        let Some(filmed) = self.films().map(str::to_owned) else {
            return;
        };
        let Some(body) = about["data"]
            .as_str()
            .and_then(|data| STANDARD.decode(data).ok())
            .map(bytes::Bytes::from)
        else {
            return;
        };
        if body.len() > LARGEST {
            self.shrunk *= 2;
            return self.film();
        }
        let mut beside = None;
        for one in &mut self.outlets {
            if kind(one) == filmed {
                one.draw(body.clone());
            } else if one.is_watched() {
                beside = Some((one.output().clone(), kind(one).to_owned()));
            }
        }
        if let Some((output, kind)) = beside {
            self.draw(output, kind);
        }
    }

    fn draw(&self, output: Tag, kind: String) {
        let (tools, film) = (self.tools.clone(), self.film.clone());
        tokio::task::spawn_local(async move {
            let drawn = methods::draw(&tools, &kind).await;
            if let Ok(body) = drawn {
                // It may be over by now.
                let _ = film.send(Film::Drawn(output, body));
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

    /// The browser refuses to film a page that is between two addresses, and may
    /// still send a picture of the film before.
    #[test]
    fn a_refused_film_begins_again_once_whatever_comes_late() {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        pace.begins();
        pace.refused(start);
        pace.came(json!(1));
        assert_eq!(pace.answers(start + APART), [json!(1)]);
        // Also while the server takes no more.
        assert_eq!(pace.due(false), Some(start + FILMS_AGAIN));
        assert!(pace.is_to_begin(start + FILMS_AGAIN));
        pace.begins();
        pace.came(json!(2));
        assert_eq!(pace.answers(start + APART * 3), [json!(2)]);
        assert_eq!(pace.due(true), None);
    }
}
