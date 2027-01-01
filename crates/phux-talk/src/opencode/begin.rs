//! A session that the first message begins.
//!
//! `OpenCode` has none before somebody says something. Its terminal program
//! names the next one, and goes there once it is made, so what is said here
//! begins the very session that is on its screen then.

use std::cell::Cell;

use phux_protocol::v2::agent::Fresh;
use serde::Serialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use super::Shared;
use super::http::{Failed, segment};
use super::read::Data;
use super::works::Tries;

/// How it begins, and how far that is.
#[derive(Debug)]
pub(super) struct Begins {
    pub(super) with: Fresh,
    /// `OpenCode` had it. If it has it no more, somebody deleted it.
    was_there: Cell<bool>,
    /// It was made here, and nothing that was said here is in it yet.
    is_bare: Cell<bool>,
    /// It was removed again here, as nothing could be said in it.
    is_undone: Cell<bool>,
}

impl Begins {
    pub(super) const fn new(with: Fresh) -> Self {
        Self {
            with,
            was_there: Cell::new(false),
            is_bare: Cell::new(false),
            is_undone: Cell::new(false),
        }
    }

    pub(super) fn is_there(&self) {
        self.was_there.set(true);
    }

    /// Whether it is no surprise that `OpenCode` does not have it.
    pub(super) const fn may_be_missing(&self) -> bool {
        !self.was_there.get() || self.is_undone.get()
    }

    /// No other field of a session is set here: `OpenCode` takes rules of what
    /// it may do without a yes there too.
    fn body(&self) -> Value {
        let Fresh {
            id,
            directory,
            agent,
            model,
        } = &self.with;
        let model = Asked {
            provider: &model.provider,
            id: &model.id,
            variant: model.variant.as_deref(),
        };
        json!({ "id": id, "location": { "directory": directory }, "agent": agent, "model": model })
    }
}

/// A model as `OpenCode` names it.
#[derive(Serialize)]
struct Asked<'a> {
    #[serde(rename = "providerID")]
    provider: &'a str,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    variant: Option<&'a str>,
}

impl Shared {
    /// Make the session if nobody did. The same one again changes nothing, so
    /// an answer that is lost is no reason to stop.
    pub(super) async fn begin(&self, tries: &mut Tries) -> Result<(), Failed> {
        let Some(begins) = self.begins.as_ref().filter(|one| one.may_be_missing()) else {
            return Ok(());
        };
        let made = tries.post(&self.http, "/session", &begins.body()).await;
        // Where the answer was lost, it may be there.
        begins
            .is_bare
            .set(!made.as_ref().is_err_and(Failed::is_final));
        made?;
        begins.is_undone.set(false);
        Ok(())
    }

    /// Something that was said here is in it.
    pub(super) fn has_begun(&self) {
        if let Some(begins) = &self.begins {
            begins.is_bare.set(false);
        }
    }

    /// Remove the session again when it was made for a message that `OpenCode`
    /// then refused, unless somebody else has said something in it meanwhile.
    pub(super) async fn undo(&self) -> Result<(), Failed> {
        let Some(begins) = self.begins.as_ref().filter(|one| one.is_bare.get()) else {
            return Ok(());
        };
        let session = format!("/session/{}", segment(&self.root));
        for what in ["message?limit=1", "inbox"] {
            let path = format!("{session}/{what}");
            let found = self.http.get::<Data<Vec<IgnoredAny>>>(&path).await?;
            if !found.data.is_empty() {
                begins.is_bare.set(false);
                return Ok(());
            }
        }
        begins.is_undone.set(true);
        self.http.delete(&session).await?;
        begins.is_bare.set(false);
        Ok(())
    }
}
