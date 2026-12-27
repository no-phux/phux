//! The newest picture, when the server is ready for it.

use bytes::Bytes;
use phux_resource::creator::{Body, NewSnapshot, Size, Tag};

use crate::tile::{Order, Said, Voice};

/// The largest picture that phux takes, 4 MiB.
pub const LARGEST: usize = 4 * 1024 * 1024;

/// One of the forms that the pictures of a tile come in.
#[derive(Debug)]
pub struct Outlet {
    output: Tag,
    format: Tag,
    is_watched: bool,
    /// The server has not taken the last one yet.
    is_busy: bool,
    newest: Option<Bytes>,
    /// What the server has, which need not come to it again.
    given: Bytes,
}

impl Outlet {
    /// `None`: those are no names.
    #[must_use]
    pub fn new(output: &str, format: &str) -> Option<Self> {
        Some(Self {
            output: Tag::new(output).ok()?,
            format: Tag::new(format).ok()?,
            is_watched: false,
            is_busy: false,
            newest: None,
            given: Bytes::new(),
        })
    }

    /// Its name.
    #[must_use]
    pub const fn output(&self) -> &Tag {
        &self.output
    }

    /// What its pictures are.
    #[must_use]
    pub fn format(&self) -> &str {
        self.format.as_str()
    }

    /// Whether anybody looks.
    #[must_use]
    pub const fn is_watched(&self) -> bool {
        self.is_watched
    }

    /// Whether the server still has to take the last one, so that a new one
    /// would wait.
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.is_busy
    }

    /// Learn from an order. `true`: who looks may have changed, so a picture is
    /// needed, whether or not anything changed in it.
    pub fn hears(&mut self, order: &Order) -> bool {
        match order {
            Order::Watched(output, watched) if *output == self.output => {
                self.is_watched = *watched;
                self.given.clear();
            }
            Order::Again => {
                self.is_busy = false;
                self.is_watched = false;
                self.given.clear();
            }
            Order::Taken(output) if *output == self.output => {
                self.is_busy = false;
                return false;
            }
            _ => return false,
        }
        true
    }

    /// This is what it shows now.
    pub fn draw(&mut self, picture: Bytes) {
        self.newest = Some(picture);
    }

    /// Give the server the newest, if it is ready and has another.
    pub fn show(&mut self, size: Size, voice: &Voice) {
        if self.is_busy || !self.is_watched {
            return;
        }
        let Some(body) = self.newest.take().filter(|body| *body != self.given) else {
            return;
        };
        self.given.clone_from(&body);
        self.is_busy = true;
        let picture = NewSnapshot {
            format: self.format.clone(),
            size: Some(size),
            body: Body(body),
        };
        voice.say(Said::Picture(self.output.clone(), picture));
    }
}
