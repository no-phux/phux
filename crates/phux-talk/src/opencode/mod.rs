//! `OpenCode` 2, through the API of its background service.
//!
//! Its terminal program asks the same service, so both show one session, and
//! what is said here is there too. The service says what happens in a stream
//! that forgets: whoever was not connected has missed it. So a talk listens
//! first and reads everything after that ([`follow`]).
//!
//! An agent may start others, each in a session of its own. What those ask and
//! whether they work belongs to the talk; what they say does not.

mod asks;
mod begin;
mod event;
mod follow;
mod http;
mod message;
mod parts;
mod permission;
mod read;
#[cfg(test)]
mod tests;
mod works;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use hyper::StatusCode;
use phux_protocol::v2::agent::Fresh;
use tokio::sync::{Mutex, Notify};

use self::asks::Asks;
use self::begin::Begins;
use self::http::{Failed, Http, segment};
use crate::Far;
use crate::service::Service;

/// Most sessions whose parents are remembered.
const MAX_KNOWN: usize = 4096;
/// Most parents that a session is looked for under.
const MAX_DEPTH: usize = 16;

/// Follow `session` until nobody asks for it any more. It is not there yet when
/// it is `fresh`.
pub(crate) async fn talk(service: Service, session: String, fresh: Option<Fresh>, far: Far) {
    let Far { works, news } = far;
    let shared = Rc::new(Shared::new(service, session, fresh));
    tokio::select! {
        () = works::serve(works, &news, &shared) => {}
        () = follow::run(Rc::clone(&shared), news.clone()) => {}
    }
}

/// What following a session and doing something in it have in common.
#[derive(Debug)]
struct Shared {
    http: Http,
    /// The session that the talk is with.
    root: String,
    /// Which sessions belong to it, as far as somebody asked.
    ours: RefCell<HashMap<String, bool>>,
    asks: RefCell<Asks>,
    /// An answer changed what is asked.
    answered: Notify,
    /// Whoever says something has it.
    speaks: Mutex<()>,
    /// Why nothing goes any more.
    refused: RefCell<Option<String>>,
    /// Messages that are asked for at a time, fewer once that was too large.
    page: Cell<usize>,
    /// How the session begins, when it was not there at first.
    begins: Option<Begins>,
}

impl Shared {
    fn new(service: Service, root: String, fresh: Option<Fresh>) -> Self {
        Self {
            http: Http::new(service),
            root,
            ours: RefCell::default(),
            asks: RefCell::default(),
            answered: Notify::new(),
            speaks: Mutex::default(),
            refused: RefCell::default(),
            page: Cell::new(read::PAGE),
            begins: fresh.map(Begins::new),
        }
    }

    fn known(&self, session: &str) -> Option<bool> {
        if session == self.root {
            return Some(true);
        }
        self.ours.borrow().get(session).copied()
    }

    fn know(&self, session: String, is_ours: bool) {
        let mut ours = self.ours.borrow_mut();
        if ours.len() >= MAX_KNOWN {
            ours.clear();
        }
        ours.insert(session, is_ours);
    }

    /// Whether `session` is the one of this talk, or one that it started.
    async fn is_ours(&self, session: &str) -> Result<bool, Failed> {
        let mut path = Vec::new();
        let mut next = Some(session.to_owned());
        let mut is_ours = false;
        while let Some(session) = next.take_if(|_| path.len() < MAX_DEPTH) {
            if let Some(known) = self.known(&session) {
                is_ours = known;
                break;
            }
            next = self.parent(&session).await?;
            path.push(session);
        }
        for session in path {
            self.know(session, is_ours);
        }
        Ok(is_ours)
    }

    async fn parent(&self, session: &str) -> Result<Option<String>, Failed> {
        let path = format!("/session/{}", segment(session));
        match self.http.get::<read::Data<read::Session>>(&path).await {
            Ok(found) => Ok(found.data.parent),
            Err(Failed::Refused { status, .. }) if status == StatusCode::NOT_FOUND => Ok(None),
            Err(failed) => Err(failed),
        }
    }

    /// Those of its sessions whose agent works now, itself last.
    async fn active(&self) -> Result<Vec<String>, Failed> {
        let active = self.http.get::<read::Active>("/session/active").await?;
        let mut ours = Vec::new();
        for session in active.data.into_keys() {
            if self.is_ours(&session).await? {
                ours.push(session);
            }
        }
        ours.sort_by_key(|session| *session == self.root);
        Ok(ours)
    }
}
