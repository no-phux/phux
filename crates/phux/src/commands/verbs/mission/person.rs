//! What a person is called who does something in no block.

use phux_client::blocks::Asker;
use phux_core::PrincipalId;
use phux_core::block::Open;

use super::super::Server;
use super::record::Person;
use crate::commands::attach::far;

const OWNER: &str = "owner";

/// What the person is called who runs this.
pub(super) fn owner() -> String {
    let user = std::env::var("USER").unwrap_or_default();
    if user.is_empty() {
        return OWNER.to_owned();
    }
    phux_chat::plain(&user)
}

/// By the name that the server has for them, else `owner` for its owner.
pub(super) fn called(principal: Open<PrincipalId>, label: Option<&str>, owner: &str) -> Person {
    let name = match (label, &principal) {
        (Some(label), _) => phux_chat::plain(label).replace('\n', " "),
        (None, Open::Known(PrincipalId::Owner)) => owner.to_owned(),
        (None, _) => "a paired device".to_owned(),
    };
    Person { name, principal }
}

impl Server {
    /// Who types this outside of every block. None when the server can't tell.
    pub(super) fn person(&self) -> Option<Person> {
        let Asker::NoBlock { name, credential } = self.link.asker() else {
            return None;
        };
        let principal = credential
            .clone()
            .map_or(PrincipalId::Owner, PrincipalId::Credential);
        // The name of who is here is no name on another computer.
        let owner = if far::asked().is_some() {
            OWNER.to_owned()
        } else {
            owner()
        };
        Some(called(Open::Known(principal), name.as_deref(), &owner))
    }
}
