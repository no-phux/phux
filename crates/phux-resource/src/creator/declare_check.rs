//! Reads a declaration someone else wrote and says what is wrong with it.

use std::collections::BTreeSet;
use std::fmt;

use phux_protocol::kinds::{Verb, Verbs};
use serde_json::{Map, Value};

use super::declare::{CONTRACT, Declaration, Effect, Flavor, MethodSpec, MethodTarget, Need};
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
    /// the rest is kept. Both are noted.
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
        keep_usable::<Flavor>(&mut given, "flavors", &mut notes);
        keep_usable::<MethodSpec>(&mut given, "methods", &mut notes);
        keep_usable::<super::declare::EventSpec>(&mut given, "events", &mut notes);
        let given = Value::Object(given);
        let declaration = Self::deserialize(&given)?;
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
        out.unique(
            "methods",
            self.methods
                .iter()
                .map(|m| format!("{:?} {}", m.on, m.name)),
        );
        out.unique("events", self.events.iter().map(|e| e.name.to_string()));
        for (n, flavor) in self.flavors.iter().enumerate() {
            self.check_flavor(flavor, &format!("flavors.{n}"), &mut out);
        }
        for (n, method) in self.methods.iter().enumerate() {
            check_method(method, &format!("methods.{n}"), &mut out);
        }
        for (n, event) in self.events.iter().enumerate() {
            let at = format!("events.{n}");
            out.need(&event.need, &join(&at, "need"));
            out.schema(event.schema.as_deref(), &join(&at, "schema"));
        }
        out.0
    }

    fn check_flavor(&self, flavor: &Flavor, at: &str, out: &mut Faults) {
        let outputs = flavor.outputs.iter().map(|o| o.name.to_string());
        out.unique(&join(at, "outputs"), outputs);
        for (n, output) in flavor.outputs.iter().enumerate() {
            let at = format!("{at}.outputs.{n}");
            out.need(&output.watch, &join(&at, "watch"));
            out.when(output.formats.is_empty(), &join(&at, "formats"), || {
                "an output needs a format".to_owned()
            });
        }
        out.schema(
            flavor.options_schema.as_deref(),
            &join(at, "options_schema"),
        );
        let creates = flavor.open_need.verbs.contains(Verb::Create);
        out.when(!creates, &join(at, "open_need"), || {
            "opening needs at least the permission to create".to_owned()
        });
        let driven = self
            .methods
            .iter()
            .any(|method| method.drives && method.on == MethodTarget::Block);
        let can_drive = driven || !flavor.input.is_empty();
        out.when(
            flavor.facts.controllable != can_drive,
            &join(at, "facts.controllable"),
            || "true exactly when it takes input or a method drives it".to_owned(),
        );
    }
}

fn check_method(method: &MethodSpec, at: &str, out: &mut Faults) {
    out.need(&method.need, &join(at, "need"));
    let reads = method.effect == Effect::Read;
    out.when(
        reads && (method.need.verbs.mutates() || method.drives),
        &join(at, "need"),
        || "a read may ask for nothing more than inventory or observe".to_owned(),
    );
    out.when(
        method.timeout_ms == 0 || method.timeout_ms > MAX_TIMEOUT_MS,
        &join(at, "timeout_ms"),
        || format!("must be 1 to {MAX_TIMEOUT_MS}"),
    );
    out.schema(method.args_schema.as_deref(), &join(at, "args_schema"));
    out.schema(method.result_schema.as_deref(), &join(at, "result_schema"));
}

/// Leave out the entries of `given[list]` that don't read as a `T`, and the
/// outputs of those that would without them.
fn keep_usable<T: serde::de::DeserializeOwned>(
    given: &mut Map<String, Value>,
    list: &str,
    notes: &mut Vec<Fault>,
) {
    let Some(Value::Array(entries)) = given.get_mut(list) else {
        return;
    };
    let mut kept = Vec::new();
    for (n, mut entry) in std::mem::take(entries).into_iter().enumerate() {
        let at = format!("{list}.{n}");
        if let Value::Object(fields) = &mut entry
            && list == "flavors"
        {
            let mut inner = Vec::new();
            keep_usable::<super::declare::OutputSpec>(fields, "outputs", &mut inner);
            notes.extend(inner.into_iter().map(|note| Fault {
                at: join(&at, &note.at),
                why: note.why,
            }));
        }
        match serde_json::from_value::<T>(entry.clone()) {
            Ok(_) => kept.push(entry),
            Err(error) => notes.push(fault(&at, &format!("left out: {error}"))),
        }
    }
    *entries = kept;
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
