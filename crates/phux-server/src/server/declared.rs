//! What can be opened, and who can open it: `FLAVORS_READ` and `CREATORS_READ`.
//!
//! Both are answered from the registry. Nothing here names a creator of its
//! own. A creator that is not connected is listed as down. A guest hears only
//! of what made a block they see, and of what they may open. One answer stays
//! under the record's limit; what does not fit follows, as `HOST_VIEW` does.

use phux_core::block::{CreatorName, FlavorRef, Model};
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{CreatorsRead, FlavorsRead};
use phux_protocol::v2::server::{Creators as CreatorsSent, Flavors as FlavorsSent};
use phux_protocol::v2::{FlavorList, Record as _};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{Flavor, Need};

use super::asks::{Answer, broken, not_yet};
use super::host::Server;
use super::rights::Rights;
use super::same;
use crate::creators::Known;
use crate::edge::No;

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
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        if elsewhere(self, ask.host) {
            return Err(not_yet("flavors on another host"));
        }
        let asked = ask.name.as_deref().map(asked_name).transpose()?;
        let asked = asked.unwrap_or(Asked::All);
        let only = ask.creator.as_ref().map(core_name).transpose()?;
        let known = self.creators_for(&one.rights)?;
        let lines = lines_of(&known, &asked, only.as_ref())?;
        say_flavors(self, client, ask.request_id, lines);
        Ok(())
    }

    pub(super) fn creators_read(&self, client: u32, ask: &CreatorsRead) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let lines = self
            .creators_for(&one.rights)?
            .iter()
            .map(|known| self.creator_line(known))
            .collect::<Result<Vec<_>, _>>()?;
        say_creators(self, client, ask.request_id, lines);
        Ok(())
    }

    /// The creators that someone with these rights may know of.
    fn creators_for(&self, rights: &Rights) -> Result<Vec<Known>, No> {
        let mut known = self.registry.known().map_err(|why| broken(&why))?;
        let new = self.new_openers(&known);
        if rights.is_owners() {
            known.extend(new);
            return Ok(known);
        }
        let model = self.registry.model();
        // What it needs is not known before it runs, and is no secret then.
        let creates = rights.opens(model, &Need::of(&[Verb::Create]));
        let new = new.into_iter().filter(|_| creates);
        let viewer = rights.viewer();
        let seen = model.blocks().filter(|block| viewer.sees_row(block));
        let made: Vec<&FlavorRef> = seen.map(|block| &*block.made_by).collect();
        let known = known.into_iter();
        Ok(known
            .filter_map(|one| as_seen(one, &made, model, rights))
            .chain(new)
            .collect())
    }

    /// Those that open something and never ran here.
    fn new_openers(&self, known: &[Known]) -> Vec<Known> {
        let is_new = |name: &&CreatorName| known.iter().all(|one| one.name != **name);
        let new = self.makers.openers().filter(is_new);
        let new = new.map(|name| Known {
            name: name.clone(),
            declaration: None,
            up: false,
            blocks: 0,
        });
        new.collect()
    }

    fn creator_line(&self, known: &Known) -> Result<wire::CreatorLine, No> {
        // One that is started when it is needed can be used.
        let is_down = !(known.up || self.makers.can_start(&known.name));
        let down = is_down.then(|| {
            wire::Down {
                why: wire::DownWhy::CreatorAway.into(),
                note: None,
                again: None,
            }
            .into()
        });
        let declared = known.declaration.as_ref();
        let opens = self.makers.opened_by(&known.name).iter();
        let opens = opens.filter(|opens| {
            let has = |flavor: &Flavor| flavor.name.as_str() == opens.flavor.as_str();
            declared.is_none_or(|declared| declared.flavors.iter().any(has))
        });
        Ok(wire::CreatorLine {
            name: shown(&known.name)?,
            declared: declared.map(shown).transpose()?,
            down,
            blocks: known.blocks,
            opens: opens.cloned().map(Into::into).collect(),
        })
    }
}

/// A creator as someone sees it for whom only `made` is there: with the flavors
/// of those and the ones they may open. `None`: they need not know of it.
fn as_seen(mut one: Known, made: &[&FlavorRef], model: &Model, rights: &Rights) -> Option<Known> {
    let own = made.iter().filter(|made| made.creator == one.name);
    let own: Vec<_> = own.map(|made| made.stands_on()).collect();
    one.blocks = u32::try_from(own.len()).unwrap_or(u32::MAX);
    let mut opens = false;
    if let Some(declared) = &mut one.declaration {
        declared.flavors.retain(|flavor| {
            let may_open = flavor.opens && rights.opens(model, &flavor.open_need);
            opens |= may_open;
            may_open || own.contains(&&flavor.name)
        });
    }
    (opens || !own.is_empty()).then_some(one)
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
    use phux_creator_kit::toy::Echo;
    use phux_resource::creator::Creator as _;

    use super::*;
    use crate::policy::testing::{parse_scopes, scoped_grant};
    use crate::server::rights::tests::a_model;
    use crate::server::rights::tests::guest::Tested;

    /// What it looks like and does is told by the flavor that it stands on.
    #[test]
    fn a_plugins_flavor_is_told_with_the_one_it_stands_on() -> Tested {
        let declared = Echo::default().declare();
        let (creator, line) = (declared.name.clone(), declared.flavors[0].name.clone());
        let made = FlavorRef {
            creator: creator.clone(),
            flavor: "notes".parse()?,
            from: Some("tools".parse()?),
            base: Some(line.clone()),
        };
        let known = Known {
            name: creator,
            declaration: Some(declared),
            up: true,
            blocks: 5,
        };
        let model = a_model();
        let grant = scoped_grant(&parse_scopes(&["observe@global"]), None)?;
        let rights = Rights::new(&grant, false, &model);
        let seen = as_seen(known, &[&made], &model, &rights).ok_or("hidden")?;
        assert_eq!(seen.blocks, 1);
        let flavors = seen.declaration.ok_or("nothing declared")?.flavors;
        assert!(flavors.iter().any(|flavor| flavor.name == line));
        Ok(())
    }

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
