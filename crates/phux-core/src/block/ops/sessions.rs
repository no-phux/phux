//! Requests about a session itself.

use std::collections::BTreeSet;

use super::answer::Refusal;
use super::work::Work;
use crate::activation::SessionLifetime;
use crate::actor::Verb;
use crate::block::check::is_name;
use crate::block::open::Extra;
use crate::block::request::{NewTab, Op};
use crate::block::rule::Record;
use crate::block::run::CloseTarget;
use crate::block::session::Session;
use crate::keys::{Revision, SessionKey};
use crate::session::Attrs;

/// Words that mean a block by where it is, or by who started what. A session
/// with one of these names could never be told from them.
pub const RESERVED: [&str; 6] = ["self", "right", "left", "above", "below", "starter"];

impl Work<'_> {
    pub(super) fn session_op(&mut self, op: &Op) -> Result<(), Refusal> {
        match op {
            Op::SessionCreate {
                name,
                lifetime,
                attrs,
                tabs,
            } => {
                self.may(Verb::Create, Record::Host)?;
                self.make_session(name, *lifetime, attrs, tabs)
            }
            Op::SessionEnsure {
                name,
                lifetime,
                attrs,
                tabs,
            } => {
                // Finding one changes nothing.
                if let Some(there) = self.named(name) {
                    self.not_closing(CloseTarget::Session(there))?;
                    self.reply.session = Some(there);
                    return Ok(());
                }
                self.may(Verb::Create, Record::Host)?;
                self.make_session(name, *lifetime, attrs, tabs)
            }
            Op::SessionRename { session, name } => {
                self.may_edit(Record::Session(*session))?;
                self.session(*session)?;
                self.check_name(name, Some(*session))?;
                name.clone_into(&mut self.session_mut(*session)?.name);
                Ok(())
            }
            Op::SessionSetLifetime { session, lifetime } => {
                self.may_edit(Record::Session(*session))?;
                if *session == self.model.intake && *lifetime == SessionLifetime::Ephemeral {
                    return Err(Refusal::Intake);
                }
                self.session_mut(*session)?.lifetime = *lifetime;
                Ok(())
            }
            Op::SessionSetProject { session, project } => {
                self.may_edit(Record::Session(*session))?;
                let sound = |link: &String| is_name(link) && link.trim() == link;
                if !project.as_ref().is_none_or(sound) {
                    return Err(Refusal::Invalid("not a project name"));
                }
                let mut session = self.session_mut(*session)?;
                session.attrs.project_link.clone_from(project);
                Ok(())
            }
            Op::SessionAccept { session, expected } => {
                self.may_edit(Record::Session(*session))?;
                let current = self.session(*session)?.revision;
                if current != *expected {
                    return Err(Refusal::Conflict { current });
                }
                self.session_mut(*session)?.awaiting = false;
                Ok(())
            }
            Op::SessionAwait { session } => {
                if !self.given.line1 {
                    return Err(Refusal::Invalid("only for clients older than 2.0"));
                }
                self.may_edit(Record::Session(*session))?;
                self.session_mut(*session)?.awaiting = true;
                Ok(())
            }
            Op::SessionArrange {
                session,
                seen,
                tabs,
                remote,
            } => self.arrange(*session, seen, tabs, remote),
            _ => Ok(()),
        }
    }

    fn named(&self, name: &str) -> Option<SessionKey> {
        self.model.sessions_named(name).next()
    }

    fn check_name(&self, name: &str, own: Option<SessionKey>) -> Result<(), Refusal> {
        if own.is_some_and(|own| self.named(name) == Some(own)) {
            return Ok(());
        }
        if RESERVED.contains(&name) && !self.given.line1 {
            return Err(Refusal::NameReserved(name.to_owned()));
        }
        let taken = self.named(name);
        taken.map_or(Ok(()), |other| Err(Refusal::NameTaken(other)))
    }

    fn make_session(
        &mut self,
        name: &str,
        lifetime: SessionLifetime,
        attrs: &Attrs,
        tabs: &[NewTab],
    ) -> Result<(), Refusal> {
        self.check_name(name, None)?;
        let key = SessionKey::from_bytes(self.fresh_key()?);
        let session = Session {
            key,
            name: name.to_owned(),
            lifetime,
            awaiting: false,
            tabs: Vec::new(),
            view: 0,
            attrs: attrs.clone().into(),
            created: self.now,
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        };
        self.write(session);
        self.reply.session = Some(key);
        self.reply.made = true;
        for tab in tabs {
            self.open_tab(key, None, tab)?;
        }
        Ok(())
    }
}
