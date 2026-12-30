//! What a creator declares about itself.

use std::collections::BTreeSet;

use phux_core::block::{BlockKey, CreatorName, Facts, FlavorName, Opaque, PluginId};
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::wire::frame::ControlClass;
use serde::{Deserialize, Serialize};

use super::tag::Tag;
use super::values::{Refused, SizeUnit};

/// The contract this build speaks.
pub const CONTRACT: u16 = 1;

/// Everything core knows about a creator before it makes anything.
///
/// It is said once per registration and never changes during one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declaration {
    /// Its name. Core compares it with the name the creator was installed
    /// or configured under; saying a name does not make it so.
    pub name: CreatorName,
    /// Its own version, for people.
    pub version: String,
    /// The contract it speaks: [`CONTRACT`].
    pub contract: u16,
    /// Contract features it can't work without. Core refuses a creator that
    /// asks for one it does not know.
    #[serde(default)]
    pub requires: BTreeSet<String>,
    /// Whether plugins may contribute flavors to it.
    #[serde(default)]
    pub takes_flavors: bool,
    /// The presets it offers.
    #[serde(default)]
    pub flavors: Vec<Flavor>,
    /// What can be asked of the creator itself. What can be asked of a block
    /// is on its flavor.
    #[serde(default)]
    pub methods: Vec<MethodSpec>,
}

/// One preset a creator offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flavor {
    /// Its name.
    pub name: FlavorName,
    /// Names it also answers to, such as one it had before.
    #[serde(default)]
    pub other_names: Vec<FlavorName>,
    /// Its name for people.
    pub title: String,
    /// Whether core may ask for a new one. False for things that only ever
    /// begin on the creator's side and are announced.
    #[serde(default = "yes")]
    pub opens: bool,
    /// What opening one takes. It names more than the permission to create
    /// when a new one could see or do more than its own block, such as a
    /// picture of a whole display.
    #[serde(default = "create")]
    pub open_need: Need,
    /// JSON Schema text for the options, for forms and for programs.
    #[serde(default)]
    pub options_schema: Option<String>,
    /// The format the options are in.
    pub options_format: Tag,
    /// What it shows.
    #[serde(default)]
    pub outputs: Vec<OutputSpec>,
    /// Input formats it accepts. Empty: nothing can be typed into it.
    #[serde(default)]
    pub input: Vec<Tag>,
    /// What typing into one takes, and holding its keyboard. It names more
    /// than the permission to type when that reaches more than its own block,
    /// such as a page with the person's logins.
    #[serde(default = "typing")]
    pub input_need: Need,
    /// What can be asked of a block of this flavor. Another flavor may have a
    /// method of the same name that takes another permission: a click in a
    /// window is not a click on the whole display.
    #[serde(default)]
    pub methods: Vec<MethodSpec>,
    /// What a block of this flavor may announce to subscribers.
    #[serde(default)]
    pub events: Vec<EventSpec>,
    /// What its size counts.
    #[serde(default)]
    pub size: SizeUnit,
    /// Whether what is started may use the ssh keys that people lend this
    /// server. It is told where in [`Start::ssh_keys`](super::Start).
    #[serde(default)]
    pub uses_ssh_keys: bool,
    /// Whether its creator sees which program reads the input, so that input
    /// can be [for that program alone](super::Input::for_reader).
    #[serde(default)]
    pub knows_reader: bool,
    /// What core's rules need to know.
    pub facts: Facts,
}

const fn yes() -> bool {
    true
}

const fn create() -> Need {
    Need::of(&[Verb::Create])
}

const fn typing() -> Need {
    Need::of(&[Verb::Input])
}

/// A flavor a plugin adds to a creator that takes them.
///
/// It is a name for some options of a flavor the creator declared, and
/// nothing more. Facts, outputs, methods and permissions are that flavor's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contribution {
    /// The plugin.
    pub from: PluginId,
    /// The name it adds.
    pub name: FlavorName,
    /// The declared flavor it stands on. The creator is asked for this one,
    /// and told the name beside it ([`Contributed`]).
    pub base: FlavorName,
    /// Its name for people.
    pub title: String,
    /// Its options, in the base's format.
    #[serde(with = "super::text::opaque")]
    pub options: Opaque,
}

/// Which plugin's flavor a run was asked for by.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Contributed {
    /// The name the plugin added.
    pub flavor: FlavorName,
    /// The plugin.
    pub from: PluginId,
}

/// One output of a flavor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputSpec {
    /// Its name: `screen`, `events`, `tree`, `pixels`.
    pub name: Tag,
    /// How it reaches a viewer.
    pub delivery: Delivery,
    /// The formats it can be in, the best first.
    pub formats: Vec<Tag>,
    /// What watching it takes.
    pub watch: Need,
}

/// How an output reaches a viewer, and what core promises about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// A picture and every change after it. The picture is correct and a
    /// gap is never silent.
    Stream,
    /// Records in order, without duplicates. A gap is named.
    Log,
    /// The newest value. Steps between may be missed.
    Snapshot,
}

/// The permission a caller must hold. Configuration may raise it, never
/// lower it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Need {
    /// Every verb named here.
    #[serde(with = "super::text::verbs")]
    pub verbs: Verbs,
    /// A class of its own for content that reaches past the block, such as
    /// a whole display.
    #[serde(default, with = "super::text::class")]
    pub class: Option<ControlClass>,
}

impl Need {
    /// Needs `verbs` and no class.
    #[must_use]
    pub const fn of(verbs: &[Verb]) -> Self {
        Self {
            verbs: Verbs::of(verbs),
            class: None,
        }
    }
}

/// What a method does. A missing or unknown word is [`Self::Dangerous`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Changes nothing. Asked with a read, and nothing else is.
    Read,
    /// Changes something.
    Write,
    /// Changes something that can't be put back.
    #[default]
    #[serde(other)]
    Dangerous,
}

/// Whether doing a method twice is the same as doing it once. A missing or
/// unknown word is [`Self::Once`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    /// It is.
    Safe,
    /// It is not. A repeated operation id gets the first answer.
    #[default]
    #[serde(other)]
    Once,
}

/// One method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodSpec {
    /// Its name.
    pub name: Tag,
    /// What it does.
    #[serde(default)]
    pub effect: Effect,
    /// What calling it takes ([`Self::needs`]).
    pub need: Need,
    /// Whether it drives the block the way typing does. Then it is refused
    /// while someone else holds the block's input, and it counts as
    /// activity. A block that is a part of another ([`Flavor::is_part`]) has
    /// no input of its own: there it is that of the other one.
    #[serde(default)]
    pub drives: bool,
    /// Which argument names another block, and what a caller needs there. Its
    /// creator is told which block that is in [`super::Call::names`], and
    /// takes it from nowhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<BlockArg>,
    /// Whether it changes the session that the block is in, or makes something
    /// there. A caller then needs [`Self::needs`] on that session: who has only
    /// the block may not call it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_session: bool,
    /// JSON Schema text for the arguments.
    #[serde(default)]
    pub args_schema: Option<String>,
    /// JSON Schema text for the result.
    #[serde(default)]
    pub result_schema: Option<String>,
    /// Whether it may be repeated.
    #[serde(default)]
    pub repeat: Repeat,
    /// How long core waits for an answer.
    pub timeout_ms: u32,
}

impl MethodSpec {
    /// The verbs a caller must hold: those declared, and for anything that
    /// is not a read at least the permission to type.
    #[must_use]
    pub const fn needs(&self) -> Verbs {
        match self.effect {
            Effect::Read => self.need.verbs,
            Effect::Write | Effect::Dangerous => self.need.verbs.union(Verbs::of(&[Verb::Input])),
        }
    }
}

/// An argument that names a block of this server by its key. The arguments of
/// such a method are a JSON object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockArg {
    /// The name of the argument.
    pub arg: Tag,
    /// What a caller needs on that block.
    pub need: Need,
    /// Whether the creator may bind its block to that one while the call is
    /// out ([`super::CreatorPort::rebind`]). A caller has to be allowed to
    /// arrange both.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ties: bool,
}

impl BlockArg {
    /// The block that these arguments name.
    ///
    /// # Errors
    ///
    /// They name none.
    pub fn read(&self, args: &Opaque) -> Result<BlockKey, Refused> {
        let args: serde_json::Value = serde_json::from_slice(&args.bytes)
            .map_err(|why| Refused::new(format!("the arguments are not JSON: {why}")))?;
        let key = args.get(self.arg.as_str()).and_then(|key| key.as_str());
        let key = key.and_then(|key| key.parse().ok());
        key.ok_or_else(|| Refused::new(format!("{} has to be the key of a block", self.arg)))
    }
}

/// One event a block may announce.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSpec {
    /// Its name.
    pub name: Tag,
    /// What hearing it takes.
    pub need: Need,
    /// JSON Schema text for its body.
    #[serde(default)]
    pub schema: Option<String>,
}

impl Declaration {
    /// The declared flavor `contribution` stands on.
    ///
    /// Two plugins may add the same name. Core never picks between them, so
    /// that is not refused here.
    ///
    /// # Errors
    ///
    /// Why this creator can't take it.
    pub fn base_of(&self, contribution: &Contribution) -> Result<&Flavor, Refused> {
        if !self.takes_flavors {
            return Err(Refused::new("it takes no flavors from plugins"));
        }
        if self.flavor(&contribution.name).is_some() {
            return Err(Refused::new("it has a flavor of that name itself"));
        }
        let base = self.flavor(&contribution.base);
        let base = base.ok_or_else(|| Refused::new("it has no such flavor to stand on"))?;
        if !base.opens {
            return Err(Refused::new("that flavor is only ever announced"));
        }
        if base.options_format != *contribution.options.format {
            return Err(Refused::new("the options are in another format"));
        }
        Ok(base)
    }

    /// The flavor called `name`, by its own name or another it answers to.
    #[must_use]
    pub fn flavor(&self, name: &FlavorName) -> Option<&Flavor> {
        let own = self.flavors.iter().find(|flavor| flavor.name == *name);
        own.or_else(|| {
            let mut flavors = self.flavors.iter();
            flavors.find(|flavor| flavor.other_names.contains(name))
        })
    }

    /// The creator's own method `name`.
    #[must_use]
    pub fn method(&self, name: &str) -> Option<&MethodSpec> {
        self.methods.iter().find(|method| method.name == *name)
    }
}

impl Flavor {
    /// The output `name`.
    #[must_use]
    pub fn output(&self, name: &str) -> Option<&OutputSpec> {
        self.outputs.iter().find(|output| output.name == *name)
    }

    /// The method `name`.
    #[must_use]
    pub fn method(&self, name: &str) -> Option<&MethodSpec> {
        self.methods.iter().find(|method| method.name == *name)
    }

    /// The event `name`.
    #[must_use]
    pub fn event(&self, name: &str) -> Option<&EventSpec> {
        self.events.iter().find(|event| event.name == *name)
    }

    /// Whether a block of this flavor may ask a person something: one that
    /// converses, one that people type into, whose program may, or one that is
    /// there only bound to another, which asks for that.
    #[must_use]
    pub const fn may_ask(&self) -> bool {
        self.facts.converses || self.facts.controllable || self.facts.needs_binding
    }

    /// Whether a block of this flavor is no more than a part of the one that it
    /// is bound to: it is in no tab.
    #[must_use]
    pub const fn is_part(&self) -> bool {
        self.facts.needs_binding && !self.facts.placeable
    }

    /// Whether anything drives a block of this flavor: input, or a method. The
    /// methods of a part drive what it is a part of.
    #[must_use]
    pub fn is_driven(&self) -> bool {
        let has_driver = || self.methods.iter().any(|method| method.drives);
        !self.input.is_empty() || (!self.is_part() && has_driver())
    }
}
