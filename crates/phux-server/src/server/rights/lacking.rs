//! Which permission somebody lacks, for the words that refuse them.
//!
//! Only for content of a class: a grant on all else gives none of it, so
//! nothing that they do have hints at what is missing.

use phux_protocol::kinds::Verbs;
use phux_protocol::scope::{ScopeGrant, Selector};
use phux_protocol::wire::frame::ControlClass;
use phux_resource::creator::Need;

use super::{LOOKS, On, Scope, sum};
use crate::edge::No;

impl Scope {
    /// Refuse who lacks `need` there, and say what they lack.
    pub(super) fn check(&self, need: &Need, on: On<'_>, what: &str) -> Result<(), No> {
        let answer = self.on(on, need.class).check(need.verbs, what);
        answer.map_err(|mut no| {
            if let Some(lacks) = self.lacking(need, on) {
                no.message = format!("{}: {lacks}", no.message);
            }
            no
        })
    }

    /// `None` when no grant that names the class would give it: then it is
    /// something else that is in the way.
    fn lacking(&self, need: &Need, on: On<'_>) -> Option<String> {
        let class = need.class?;
        if self.only_looks && !need.verbs.without(LOOKS).is_empty() {
            return None;
        }
        let missing = |clauses| {
            let may = sum(clauses, on, Some(class));
            let verbs = need.verbs.without(may.verbs).without(may.held);
            (!verbs.is_empty()).then(|| named(verbs, class))
        };
        if let Some(scope) = self.clauses.as_deref().and_then(missing) {
            let grant = if self.is_enrolled {
                format!(". On that computer: phux workload grant ID {scope}, then connect again")
            } else {
                String::new()
            };
            return Some(format!("that takes {scope}{grant}"));
        }
        // What it is called there, only the computer in between knows.
        let scope = self.within.as_deref().and_then(missing)?;
        Some(format!(
            "that takes {scope}:HOST on the computer in between, with its name for this one"
        ))
    }
}

/// As `phux workload grant` takes it.
fn named(verbs: Verbs, class: ControlClass) -> String {
    let grant = ScopeGrant {
        verbs,
        selector: Selector::Control(class, None),
        held: Verbs::EMPTY,
    };
    grant.to_string()
}
