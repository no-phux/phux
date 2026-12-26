//! What a device that is paired here may do on a computer behind this one.
//!
//! That computer hears whoever comes this way as the owner's own program. So
//! the server here says in `HELLO` what the connection may do at most, in the
//! words of a record, and the server there holds it to that. It can only take
//! away, so it is safe from anybody, and a client's own words give way to it.

use phux_core::actor::PrincipalKind;
use phux_core::block::{Caller, Evidence};
use phux_core::{Actor, PrincipalId};
use phux_protocol::scope::{EffectiveClause, ScopeGrant, Selector};

use crate::policy::{Authority, ConnectionGrant};

/// What of `grant` reaches `computer`, for the server there to read. `None`
/// when nothing does.
pub(super) fn words(grant: &ConnectionGrant, computer: &str) -> Option<Vec<String>> {
    let Authority::Scoped { effective, .. } = &grant.authority else {
        return None;
    };
    let reaches = |clause: &EffectiveClause| {
        let asked = as_seen_there(&clause.requested, computer)?;
        let given = as_seen_there(&clause.ceiling, computer)?;
        let grant = ScopeGrant {
            verbs: clause.verbs,
            selector: narrower(asked, given)?,
            held: clause.held,
        };
        Some(grant.to_string())
    };
    let words: Vec<_> = effective.clauses().iter().filter_map(reaches).collect();
    (!words.is_empty()).then_some(words)
}

/// The same selector on `computer` itself, if it has anything there.
fn as_seen_there(selector: &Selector, computer: &str) -> Option<Selector> {
    match selector {
        Selector::Global => Some(Selector::Global),
        Selector::HostSatellite(host) if host.as_str() == computer => Some(Selector::HostLocal),
        Selector::Control(class, Some(host)) if host.as_str() == computer => {
            Some(Selector::Control(*class, None))
        }
        // The others are of this computer.
        _ => None,
    }
}

fn narrower(one: Selector, other: Selector) -> Option<Selector> {
    match (one, other) {
        (one, other) if one == other => Some(one),
        (Selector::Global, Selector::HostLocal) | (Selector::HostLocal, Selector::Global) => {
            Some(Selector::HostLocal)
        }
        // No grant gives a class that does not name it.
        _ => None,
    }
}

/// Who comes that way. The server here knows only that it is not the owner, and
/// not whether a person is there. So it takes the right to type from nobody who
/// may be one.
pub(super) const KIND: PrincipalKind = PrincipalKind::Automation;

pub(super) fn caller() -> Caller {
    Caller {
        actor: Actor {
            principal: principal(),
            ..Actor::owner()
        },
        block: None,
        evidence: Evidence::Unconfirmed,
        label: None,
        creator: None,
    }
}

/// All of them have this one. So what one holds is never held on for it once
/// it left: another could go on with that.
pub(super) fn principal() -> PrincipalId {
    PrincipalId::Credential("another computer".to_owned())
}

/// What such words give. What can't be read gives nothing.
pub(super) fn read(words: &[String]) -> Vec<EffectiveClause> {
    let grants = words.iter().filter_map(|text| ScopeGrant::parse(text).ok());
    let clause = |grant: ScopeGrant| EffectiveClause {
        requested: grant.selector.clone(),
        ceiling: grant.selector,
        verbs: grant.verbs,
        held: grant.held,
    };
    grants.map(clause).collect()
}

#[cfg(test)]
mod tests {
    use super::{read, words};
    use crate::policy::ConnectionGrant;
    use crate::policy::testing::{parse_scopes, scoped_grant};
    use phux_protocol::scope::Selector;

    fn grant(scopes: &[&str]) -> ConnectionGrant {
        scoped_grant(&parse_scopes(scopes), None).unwrap_or_else(|why| unreachable!("{why}"))
    }

    #[test]
    fn only_what_reaches_a_computer_is_said_there() {
        let grant = grant(&[
            "inventory,observe@host",
            "observe,?signal@host:box",
            "input@page:box",
            "input@page",
        ]);
        let said = words(&grant, "box").unwrap_or_default();
        let mut there = read(&said).into_iter().map(|one| one.ceiling);
        assert!(there.any(|one| one == Selector::HostLocal), "{said:?}");
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said.iter().any(|one| one.contains("?signal")), "{said:?}");
        assert_eq!(words(&grant, "other"), None);
    }

    #[test]
    fn words_that_can_not_be_read_give_nothing() {
        assert!(read(&["everything".to_owned()]).is_empty());
    }
}
