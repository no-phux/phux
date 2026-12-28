//! Reads a declaration someone else wrote and says what is wrong with it.

use std::collections::BTreeSet;
use std::fmt;

use phux_protocol::kinds::{Verb, Verbs};
use serde_json::{Map, Value};

use super::call::TELL;
use super::declare::{
    CONTRACT, Declaration, Effect, EventSpec, Flavor, MethodSpec, Need, OutputSpec,
};
use super::text::{ignored, join};

/// Longest a method may take.
const MAX_TIMEOUT_MS: u32 = 10 * 60 * 1000;

/// Most bytes in one schema.
const MAX_SCHEMA_BYTES: usize = 64 * 1024;

/// Something wrong with a declaration, or something this build left out of
/// it, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    /// The path of the field: `flavors.0.outputs.1`.
    pub at: String,
    /// What about it.
    pub why: String,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.at, self.why)
    }
}

/// A declaration as this build understands it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadDeclaration {
    /// What it declares, without the entries below.
    pub declaration: Declaration,
    /// Fields this build does not know, and whole entries it left out
    /// because one of their values was not understood. A person sees them;
    /// the rest works.
    pub notes: Vec<Fault>,
}

impl Declaration {
    /// Read a declaration that may come from a newer creator.
    ///
    /// A field this build does not know is ignored. A flavor, output,
    /// method or event with a value it does not know is left out alone, and
    /// the rest is kept, also when it was the only thing that drove its
    /// flavor. All of it is noted.
    ///
    /// # Errors
    ///
    /// Every [`Fault`] that stops the creator from being registered at all.
    pub fn read(json: &Value) -> Result<ReadDeclaration, Vec<Fault>> {
        let mut notes = Vec::new();
        let Value::Object(given) = json else {
            return Err(vec![fault("", "not an object")]);
        };
        let mut given = given.clone();
        let partial = keep_usable_flavors(&mut given, &mut notes);
        keep_usable::<MethodSpec>(&mut given, "methods", "", &mut notes);
        let given = Value::Object(given);
        let mut declaration = Self::deserialize(&given)?;
        // What was left out may have been all that drove the flavor.
        for (flavor, partial) in declaration.flavors.iter_mut().zip(partial) {
            let driven = flavor.is_driven();
            if partial && flavor.facts.controllable != driven {
                flavor.facts.controllable = driven;
                let at = format!("flavors.{}", flavor.name);
                notes.push(fault(&at, "nothing this phux knows drives it"));
            }
        }
        let faults = declaration.faults();
        if !faults.is_empty() {
            return Err(faults);
        }
        if let Ok(read) = serde_json::to_value(&declaration) {
            let unknown = ignored(&given, &read).into_iter();
            notes.extend(unknown.map(|at| fault(&at, "not known to this phux")));
        }
        Ok(ReadDeclaration { declaration, notes })
    }

    fn deserialize(json: &Value) -> Result<Self, Vec<Fault>> {
        serde_json::from_value(json.clone()).map_err(|error| vec![fault("", &error.to_string())])
    }

    /// Everything that stops this declaration from being registered.
    #[must_use]
    pub fn faults(&self) -> Vec<Fault> {
        let mut out = Faults::default();
        out.when(self.contract != CONTRACT, "contract", || {
            format!("this phux speaks contract {CONTRACT}")
        });
        for feature in &self.requires {
            out.add("requires", format!("this phux has no {feature:?}"));
        }
        let names = |flavor: &Flavor| {
            let others = flavor.other_names.iter().map(ToString::to_string);
            std::iter::once(flavor.name.to_string())
                .chain(others)
                .collect::<Vec<_>>()
        };
        out.unique("flavors", self.flavors.iter().flat_map(names));
        out.unique("methods", self.methods.iter().map(|m| m.name.to_string()));
        for (n, flavor) in self.flavors.iter().enumerate() {
            check_flavor(flavor, &format!("flavors.{n}"), &mut out);
        }
        for (n, method) in self.methods.iter().enumerate() {
            let at = format!("methods.{n}");
            check_method(method, &at, &mut out);
            out.when(method.drives, &join(&at, "drives"), || {
                "only a method of a block can drive one".to_owned()
            });
            out.when(method.on_session, &join(&at, "on_session"), || {
                "only a block is in a session".to_owned()
            });
        }
        out.0
    }
}

fn check_flavor(flavor: &Flavor, at: &str, out: &mut Faults) {
    let outputs = flavor.outputs.iter().map(|o| o.name.to_string());
    out.unique(&join(at, "outputs"), outputs);
    for (n, output) in flavor.outputs.iter().enumerate() {
        let at = format!("{at}.outputs.{n}");
        out.need(&output.watch, &join(&at, "watch"));
        out.when(output.formats.is_empty(), &join(&at, "formats"), || {
            "an output needs a format".to_owned()
        });
    }
    let methods = flavor.methods.iter().map(|m| m.name.to_string());
    out.unique(&join(at, "methods"), methods);
    for (n, method) in flavor.methods.iter().enumerate() {
        check_method(method, &format!("{at}.methods.{n}"), out);
    }
    let events = flavor.events.iter().map(|e| e.name.to_string());
    out.unique(&join(at, "events"), events);
    for (n, event) in flavor.events.iter().enumerate() {
        let at = format!("{at}.events.{n}");
        out.need(&event.need, &join(&at, "need"));
        out.schema(event.schema.as_deref(), &join(&at, "schema"));
    }
    let schema = flavor.options_schema.as_deref();
    out.schema(schema, &join(at, "options_schema"));
    let creates = flavor.open_need.verbs.contains(Verb::Create);
    out.when(!creates, &join(at, "open_need"), || {
        "opening needs at least the permission to create".to_owned()
    });
    let types = flavor.input_need.verbs.contains(Verb::Input);
    out.when(!types, &join(at, "input_need"), || {
        "typing needs at least the permission to type".to_owned()
    });
    let told = flavor.method(TELL).is_some();
    out.when(
        told && !flavor.facts.converses,
        &join(at, "facts.converses"),
        || format!("true for a flavor with {TELL}: it can be told things"),
    );
    out.when(
        flavor.facts.controllable != flavor.is_driven(),
        &join(at, "facts.controllable"),
        || "true exactly when it takes input or a method drives it".to_owned(),
    );
}

fn check_method(method: &MethodSpec, at: &str, out: &mut Faults) {
    let reads = method.effect == Effect::Read;
    out.need(&method.need, &join(at, "need"));
    if let Some(names) = &method.names {
        out.need(&names.need, &join(at, "names.need"));
        // A class is asked for in place of the block.
        let organizes = |need: &Need| need.verbs.contains(Verb::Organize) && need.class.is_none();
        let may_tie = organizes(&method.need) && organizes(&names.need) && !reads;
        out.when(names.ties && !may_tie, &join(at, "names.ties"), || {
            "only a method that needs organize on both, of no class, and is no read, ties them"
                .to_owned()
        });
    }
    // It may need more than looking takes, such as a file does that whoever
    // may type could read there.
    out.when(reads && method.drives, &join(at, "drives"), || {
        "a read drives nothing".to_owned()
    });
    out.when(
        method.timeout_ms == 0 || method.timeout_ms > MAX_TIMEOUT_MS,
        &join(at, "timeout_ms"),
        || format!("must be 1 to {MAX_TIMEOUT_MS}"),
    );
    out.schema(method.args_schema.as_deref(), &join(at, "args_schema"));
    out.schema(method.result_schema.as_deref(), &join(at, "result_schema"));
}

/// Leave out the flavors that can't be read, and the parts of the others that
/// can't. Says for each one kept whether a part of it was left out.
fn keep_usable_flavors(given: &mut Map<String, Value>, notes: &mut Vec<Fault>) -> Vec<bool> {
    let mut partial = Vec::new();
    if let Some(Value::Array(flavors)) = given.get_mut("flavors") {
        for (n, flavor) in flavors.iter_mut().enumerate() {
            let Value::Object(fields) = flavor else {
                partial.push(false);
                continue;
            };
            let at = format!("flavors.{n}");
            let before = notes.len();
            keep_usable::<OutputSpec>(fields, "outputs", &at, notes);
            keep_usable::<MethodSpec>(fields, "methods", &at, notes);
            keep_usable::<EventSpec>(fields, "events", &at, notes);
            partial.push(notes.len() > before);
        }
    }
    let kept = keep_usable::<Flavor>(given, "flavors", "", notes);
    let pairs = partial.into_iter().zip(kept);
    pairs
        .filter_map(|(part, kept)| kept.then_some(part))
        .collect()
}

/// Leave out the entries of `given[list]` that don't read as a `T`, and say
/// for each whether it was kept.
fn keep_usable<T: serde::de::DeserializeOwned>(
    given: &mut Map<String, Value>,
    list: &str,
    within: &str,
    notes: &mut Vec<Fault>,
) -> Vec<bool> {
    let Some(Value::Array(entries)) = given.get_mut(list) else {
        return Vec::new();
    };
    let read = entries
        .iter()
        .map(|entry| serde_json::from_value::<T>(entry.clone()));
    let errors: Vec<_> = read.map(Result::err).collect();
    for (n, error) in errors.iter().enumerate() {
        if let Some(error) = error {
            let at = join(within, &format!("{list}.{n}"));
            notes.push(fault(&at, &format!("left out: {error}")));
        }
    }
    let kept: Vec<_> = errors.iter().map(Option::is_none).collect();
    let mut keep = kept.iter();
    entries.retain(|_| keep.next() == Some(&true));
    kept
}

fn fault(at: &str, why: &str) -> Fault {
    Fault {
        at: at.to_owned(),
        why: why.to_owned(),
    }
}

#[derive(Default)]
struct Faults(Vec<Fault>);

impl Faults {
    fn add(&mut self, at: &str, why: String) {
        self.0.push(Fault {
            at: at.to_owned(),
            why,
        });
    }

    fn when(&mut self, broken: bool, at: &str, why: impl FnOnce() -> String) {
        if broken {
            self.add(at, why());
        }
    }

    fn unique(&mut self, at: &str, names: impl Iterator<Item = String>) {
        let mut seen = BTreeSet::new();
        for name in names {
            if !seen.insert(name.clone()) {
                self.add(at, format!("{name} is declared twice"));
            }
        }
    }

    /// An empty need would let anyone in.
    fn need(&mut self, need: &Need, at: &str) {
        self.when(need.verbs == Verbs::EMPTY, at, || {
            "names no permission".to_owned()
        });
    }

    fn schema(&mut self, schema: Option<&str>, at: &str) {
        let Some(text) = schema else { return };
        let json = serde_json::from_str::<Value>(text);
        self.when(text.len() > MAX_SCHEMA_BYTES || json.is_err(), at, || {
            format!("not JSON of at most {MAX_SCHEMA_BYTES} bytes")
        });
    }
}
