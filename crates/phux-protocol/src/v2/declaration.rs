//! What a creator says it can make and do.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::facts::Facts;
use super::names::{CreatorName, FlavorName};
use super::open::{Extra, Kept, Open};
use super::status::SizeUnit;

/// The version of the creator contract these messages carry.
pub const CONTRACT: u16 = 1;

/// Everything a creator declares, sent when it registers.
///
/// Its name is checked against the plugin manifest or configuration that
/// started it; saying it here proves nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Declaration {
    /// Its name.
    pub name: CreatorName,
    /// Its own version.
    pub version: String,
    /// The contract it was written for ([`CONTRACT`]).
    pub contract: u16,
    /// Features the server must have. One it does not know refuses the
    /// registration.
    #[serde(default)]
    pub requires: BTreeSet<String>,
    /// Whether plugins may add flavors to it.
    #[serde(default)]
    pub takes_flavors: bool,
    /// What it can make.
    #[serde(default)]
    pub flavors: Vec<Kept<Flavor>>,
    /// What can be asked of the creator itself. What can be asked of a block
    /// is on its flavor.
    #[serde(default)]
    pub methods: Vec<Kept<MethodSpec>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// One thing a creator can make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Flavor {
    /// Its name.
    pub name: FlavorName,
    /// Other names people may use for it.
    #[serde(default)]
    pub other_names: Vec<FlavorName>,
    /// What a person reads.
    pub title: String,
    /// Whether a new one can be asked for. Not when they only ever begin on
    /// the creator's side.
    #[serde(default = "yes")]
    pub opens: bool,
    /// What asking for a new one needs. [`Verb::Create`] is always part of
    /// it.
    #[serde(default = "create")]
    pub open_need: Kept<Need>,
    /// JSON Schema text for the options.
    pub options_schema: Option<String>,
    /// The format its options are in.
    pub options_format: String,
    /// What can be watched.
    #[serde(default)]
    pub outputs: Vec<Kept<OutputSpec>>,
    /// Input formats it takes. Empty: it can't be typed into.
    #[serde(default)]
    pub input: Vec<String>,
    /// What typing into it needs, and holding its keyboard. [`Verb::Input`]
    /// is always part of it.
    #[serde(default = "typing")]
    pub input_need: Kept<Need>,
    /// What can be asked of a block of this flavor. The same name may need
    /// more on another flavor.
    #[serde(default)]
    pub methods: Vec<Kept<MethodSpec>>,
    /// What a block of this flavor reports.
    #[serde(default)]
    pub events: Vec<Kept<EventSpec>>,
    /// What its size counts.
    #[serde(default)]
    pub size: Open<SizeUnit>,
    /// Whether what is started may use the ssh keys that people lend.
    #[serde(default)]
    pub uses_ssh_keys: bool,
    /// Whether its creator sees which program reads the input, so that input
    /// can be for that program alone.
    #[serde(default)]
    pub knows_reader: bool,
    /// What phux must know about its blocks.
    pub facts: Kept<Facts>,
}

fn create() -> Kept<Need> {
    Need {
        verbs: vec![Verb::Create.into()],
        class: None,
    }
    .into()
}

fn typing() -> Kept<Need> {
    Need {
        verbs: vec![Verb::Input.into()],
        class: None,
    }
    .into()
}

const fn yes() -> bool {
    true
}

/// One thing a block shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutputSpec {
    /// Its name: `screen`, `events`, `tree`.
    pub name: String,
    /// How it is delivered.
    pub delivery: Open<Delivery>,
    /// The formats it can be served in, best first.
    pub formats: Vec<String>,
    /// What a viewer needs.
    pub watch: Kept<Need>,
}

/// How an output reaches its viewers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// A starting picture, then every byte. For terminals.
    Stream,
    /// Numbered records. For agents and jobs.
    Log,
    /// Only the newest value.
    Snapshot,
}

/// The permission a caller needs. Configuration may raise it, never lower
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Need {
    /// Every one of these. One this build does not know can't be held.
    pub verbs: Vec<Open<Verb>>,
    /// The extra class for content that reaches past the block itself, such
    /// as a whole display.
    pub class: Option<Open<ControlClass>>,
}

/// One permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verb {
    /// See that something exists.
    Inventory,
    /// See what it shows.
    Observe,
    /// Make things.
    Create,
    /// Attach to it.
    Bind,
    /// Type into it.
    Input,
    /// Signal it.
    Signal,
    /// Name and move it.
    Organize,
    /// End it.
    Terminate,
}

/// What input to a block reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ControlClass {
    /// One browser page.
    Page,
    /// One application window.
    Window,
    /// A whole screen.
    Display,
}

/// One method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MethodSpec {
    /// Its name.
    pub name: String,
    /// What it does. Left out, or not known to this build, it is
    /// [`Effect::Dangerous`].
    #[serde(default)]
    pub effect: Open<Effect>,
    /// What a caller needs.
    pub need: Kept<Need>,
    /// Whether it drives the block the way typing does. It is then refused
    /// while someone else alone may type.
    #[serde(default)]
    pub drives: bool,
    /// Which argument names another block. The server looks that up before the
    /// creator hears of the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<BlockArg>,
    /// Whether a caller needs that on the session the block is in, and not
    /// only on the block.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_session: bool,
    /// JSON Schema text for the arguments.
    pub args_schema: Option<String>,
    /// JSON Schema text for the result.
    pub result_schema: Option<String>,
    /// Whether asking twice is harmless. Left out, it is not.
    #[serde(default)]
    pub repeat: Open<Repeat>,
    /// How long it may take.
    pub timeout_ms: u32,
}

/// An argument that is the key of a block. The arguments are a JSON object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlockArg {
    /// The name of the argument.
    pub arg: String,
    /// What a caller needs on that block.
    pub need: Kept<Need>,
    /// Whether the creator may bind its own block to that one meanwhile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ties: bool,
}

/// What a method does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Only reads. `BLOCK_READ` takes these and nothing else.
    Read,
    /// Changes something.
    Write,
    /// Needs to be confirmed.
    #[default]
    Dangerous,
}

/// Whether a method may be asked again when its answer was lost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    /// Yes.
    Safe,
    /// Only with the same operation id.
    #[default]
    Once,
}

/// One event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventSpec {
    /// Its name.
    pub name: String,
    /// What a listener needs.
    pub need: Kept<Need>,
    /// JSON Schema text for its body.
    pub schema: Option<String>,
}
