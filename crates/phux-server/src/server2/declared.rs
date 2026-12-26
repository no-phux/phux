//! What can be opened, and who can open it: `FLAVORS_READ` and `CREATORS_READ`.
//!
//! Both are answered from the registry. Nothing here names a creator of its
//! own. A creator that is not connected is listed as down. One answer stays
//! under the record's limit; what does not fit follows, as `HOST_VIEW` does.

use phux_core::block::CreatorName;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{CreatorsRead, FlavorsRead};
use phux_protocol::v2::server::{Creators as CreatorsSent, Flavors as FlavorsSent};
use phux_protocol::v2::{FlavorList, Record as _};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::Flavor;

use super::asks::{Answer, broken, not_yet};
use super::host::Server;
use super::same;
use crate::creators::Known;
use crate::edge2::No;

/// What `name` asked for. Absent on the request: every flavor.
enum Asked {
    All,
    /// A flavor name, or one of its other names.
    Name(String),
    /// `plugin/name`. No contribution is stored yet, so none match.
    OfPlugin,
}

impl Server {
    pub(super) fn flavors_read(&self, client: u32, ask: &FlavorsRead) -> Answer {
        if !self.clients.contains_key(&client) {
            return Ok(());
        }
        if elsewhere(self, ask.host) {
            return Err(not_yet("flavors on another host"));
        }
        let asked = ask.name.as_deref().map(asked_name).transpose()?;
        let asked = asked.unwrap_or(Asked::All);
        let only = ask.creator.as_ref().map(core_name).transpose()?;
        let known = self.registry.known().map_err(|why| broken(&why))?;
        let lines = lines_of(&known, &asked, only.as_ref())?;
        say_flavors(self, client, ask.request_id, lines);
        Ok(())
    }

    pub(super) fn creators_read(&self, client: u32, ask: &CreatorsRead) -> Answer {
        if !self.clients.contains_key(&client) {
            return Ok(());
        }
        let known = self.registry.known().map_err(|why| broken(&why))?;
        let lines = known
            .iter()
            .map(creator_line)
            .collect::<Result<Vec<_>, _>>()?;
        say_creators(self, client, ask.request_id, lines);
        Ok(())
    }
}

fn elsewhere(server: &Server, host: Option<wire::HostKey>) -> bool {
    host.is_some_and(|host| host.as_bytes() != server.known.host().as_bytes())
}

fn asked_name(name: &str) -> Result<Asked, No> {
    let Some((plugin, flavor)) = name.split_once('/') else {
        let flavor = wire::FlavorName::new(name).map_err(bad_name)?;
        return Ok(Asked::Name(flavor.to_string()));
    };
    wire::PluginId::new(plugin).map_err(bad_name)?;
    wire::FlavorName::new(flavor).map_err(bad_name)?;
    Ok(Asked::OfPlugin)
}

fn bad_name(why: impl std::fmt::Display) -> No {
    No::new(ErrorCode::InvalidCommand, "wrong_name", why.to_string())
}

fn core_name(name: &wire::CreatorName) -> Result<CreatorName, No> {
    name.as_str().parse().map_err(bad_name)
}

fn lines_of(
    known: &[Known],
    asked: &Asked,
    only: Option<&CreatorName>,
) -> Result<Vec<(wire::FlavorLine, wire::Opaque)>, No> {
    let mut lines = Vec::new();
    for one in known {
        if only.is_some_and(|only| one.name != *only) {
            continue;
        }
        let Some(declared) = &one.declaration else {
            continue;
        };
        for flavor in &declared.flavors {
            if !matches_asked(flavor, asked) {
                continue;
            }
            let default = is_default(&flavor.name, known);
            lines.push((line(&one.name, flavor, default)?, options_of(flavor)));
        }
    }
    Ok(lines)
}

fn matches_asked(flavor: &Flavor, asked: &Asked) -> bool {
    match asked {
        Asked::All => true,
        Asked::Name(name) => {
            flavor.name.as_str() == name
                || flavor
                    .other_names
                    .iter()
                    .any(|other| other.as_str() == name)
        }
        // A plugin's flavor is not kept beside the creator's own. Nothing
        // matches until one is.
        Asked::OfPlugin => false,
    }
}

/// The one meant when its name alone matches. Several of one name, and none
/// is: nothing is guessed.
fn is_default(name: &phux_core::block::FlavorName, known: &[Known]) -> bool {
    let mut found = 0;
    for one in known {
        let Some(declared) = &one.declaration else {
            continue;
        };
        found += usize::from(declared.flavors.iter().any(|flavor| flavor.name == *name));
    }
    found == 1
}

fn line(creator: &CreatorName, flavor: &Flavor, default: bool) -> Result<wire::FlavorLine, No> {
    let made_by = wire::FlavorRef {
        creator: shown(creator)?,
        flavor: shown(&flavor.name)?,
        from: None,
        base: None,
    };
    let other_names = flavor
        .other_names
        .iter()
        .map(shown)
        .collect::<Result<_, _>>()?;
    Ok(wire::FlavorLine {
        made_by: made_by.into(),
        other_names,
        title: flavor.title.clone(),
        facts: shown::<wire::Facts>(&flavor.facts)?.into(),
        default,
    })
}

fn options_of(flavor: &Flavor) -> wire::Opaque {
    let bytes = flavor.options_schema.clone().unwrap_or_default();
    wire::Opaque::new(flavor.options_format.as_str(), bytes)
}

fn creator_line(known: &Known) -> Result<wire::CreatorLine, No> {
    let down = (!known.up).then(|| {
        wire::Down {
            why: wire::DownWhy::CreatorAway.into(),
            note: None,
            again: None,
        }
        .into()
    });
    Ok(wire::CreatorLine {
        name: shown(&known.name)?,
        declared: known.declaration.as_ref().map(shown).transpose()?,
        down,
        blocks: known.blocks,
    })
}

fn shown<T: serde::de::DeserializeOwned>(value: &impl serde::Serialize) -> Result<T, No> {
    same::record(value).ok_or_else(|| broken(&"a declaration can't be shown"))
}

fn say_flavors(
    server: &Server,
    client: u32,
    request_id: u32,
    lines: Vec<(wire::FlavorLine, wire::Opaque)>,
) {
    let parts = parts(lines, FlavorList::MAX_BYTES, |(line, _)| json_bytes(line));
    let last = parts.len() - 1;
    for (n, part) in parts.into_iter().enumerate() {
        let (flavors, options): (Vec<_>, Vec<_>) = part.into_iter().unzip();
        let matches = wire::FlavorList {
            flavors: flavors.into_iter().map(Into::into).collect(),
            extra: wire::Extra::new(),
        };
        let sent = FlavorsSent {
            request_id,
            matches: Box::new(matches),
            options,
            more: (n < last).then_some(true),
        };
        server.say(client, sent);
    }
}

fn say_creators(server: &Server, client: u32, request_id: u32, lines: Vec<wire::CreatorLine>) {
    let parts = parts(lines, wire::CreatorList::MAX_BYTES, json_bytes);
    let last = parts.len() - 1;
    for (n, part) in parts.into_iter().enumerate() {
        let creators = wire::CreatorList {
            creators: part.into_iter().map(Into::into).collect(),
            extra: wire::Extra::new(),
        };
        let sent = CreatorsSent {
            request_id,
            list: Box::new(creators),
            more: (n < last).then_some(true),
        };
        server.say(client, sent);
    }
}

/// How long this is in a list, with what is between two.
fn json_bytes(line: &impl serde::Serialize) -> usize {
    serde_json::to_vec(line).map_or(0, |json| json.len() + 1)
}

/// What a list has besides its lines.
const AROUND: usize = 64;

/// Parts of `items` that are each at most `most` bytes long. One item that is
/// longer is a part of its own: it can't be cut, and dropping it would hide it.
fn parts<T>(items: Vec<T>, most: usize, bytes_of: impl Fn(&T) -> usize) -> Vec<Vec<T>> {
    let (mut parts, mut used) = (vec![Vec::new()], AROUND);
    for item in items {
        let bytes = bytes_of(&item);
        let is_full = parts.last().is_some_and(|part: &Vec<T>| !part.is_empty());
        if is_full && used + bytes > most {
            parts.push(Vec::new());
            used = AROUND;
        }
        used += bytes;
        if let Some(part) = parts.last_mut() {
            part.push(item);
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_cut_where_a_record_ends() {
        let lines = vec!["a".repeat(100); 25];
        let cut = parts(lines.clone(), 1024, json_bytes);
        assert!(cut.len() > 1);
        let fits =
            |part: &Vec<String>| serde_json::to_vec(part).is_ok_and(|json| json.len() <= 1024);
        assert!(cut.iter().all(fits));
        assert_eq!(cut.concat(), lines);
        let long = parts(vec!["a".repeat(2000), "b".into()], 1024, json_bytes);
        assert_eq!(long.len(), 2, "one that is too long goes alone");
        assert_eq!(parts(Vec::<String>::new(), 1024, json_bytes).len(), 1);
    }
}
