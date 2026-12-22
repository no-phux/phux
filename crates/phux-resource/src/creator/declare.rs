//! What a creator declares about itself.

use std::collections::BTreeSet;

use phux_core::block::{CreatorName, Facts, FlavorName};
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::wire::frame::ControlClass;
use serde::{Deserialize, Serialize};

use super::tag::Tag;
use super::values::SizeUnit;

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
    /// What can be asked of it or of its blocks.
    #[serde(default)]
    pub methods: Vec<MethodSpec>,
    /// What its blocks may announce to subscribers.
    #[serde(default)]
    pub events: Vec<EventSpec>,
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
    /// What its size counts.
    #[serde(default)]
    pub size: SizeUnit,
    /// What core's rules need to know.
    pub facts: Facts,
}

const fn yes() -> bool {
    true
}

const fn create() -> Need {
    Need::of(&[Verb::Create])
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

/// What a method is asked of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MethodTarget {
    /// One block.
    Block,
    /// The creator itself.
    Creator,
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
    /// What it is asked of.
    pub on: MethodTarget,
    /// What it does.
    #[serde(default)]
    pub effect: Effect,
    /// What calling it takes ([`Self::needs`]).
    pub need: Need,
    /// Whether it drives the block the way typing does. Then it is refused
    /// while someone else holds the block's input, and it counts as
    /// activity.
    #[serde(default)]
    pub drives: bool,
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
    /// The flavor called `name`, by its own name or another it answers to.
    #[must_use]
    pub fn flavor(&self, name: &FlavorName) -> Option<&Flavor> {
        let own = self.flavors.iter().find(|flavor| flavor.name == *name);
        own.or_else(|| {
            let mut flavors = self.flavors.iter();
            flavors.find(|flavor| flavor.other_names.contains(name))
        })
    }

    /// The method `name` of `on`.
    #[must_use]
    pub fn method(&self, on: MethodTarget, name: &str) -> Option<&MethodSpec> {
        let mut methods = self.methods.iter();
        methods.find(|method| method.on == on && method.name == *name)
    }

    /// The event `name`.
    #[must_use]
    pub fn event(&self, name: &str) -> Option<&EventSpec> {
        self.events.iter().find(|event| event.name == *name)
    }
}

impl Flavor {
    /// The output `name`.
    #[must_use]
    pub fn output(&self, name: &str) -> Option<&OutputSpec> {
        self.outputs.iter().find(|output| output.name == *name)
    }
}
