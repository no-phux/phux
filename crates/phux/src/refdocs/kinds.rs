//! Built-in block declarations and the legacy wire authorization rules.

use std::fmt::Write as _;

use phux_protocol::kinds::{
    self, COMMAND_RULES, Carrier, EventSpec, FRAME_RULES, FeatureGate, FeatureWord, KindSpec,
    MethodSpec, Rule, Verb,
};

use super::Page;

/// Render `docs/reference/kinds.md`.
pub(crate) fn page() -> Page {
    let mut body = String::from(
        "## Built-in block creators\n\n\
         `phux --capabilities --json` (schema 2) lists these declarations in `kinds.creators` \
         with `built_in: true`. If a local 2.0 server answers, `kinds.server_answered` is true \
         and additional creators appear with `built_in: false`. Each flavor declares its own methods.\n\n\
         | Creator | Flavor | Block methods |\n|---|---|---|\n",
    );
    for creator in crate::capabilities::kinds::built_in() {
        for flavor in creator.flavors {
            let window = creator.name.as_str() == phux_window::CREATOR;
            let methods = flavor
                .methods
                .iter()
                .filter(|method| {
                    !window
                        || !matches!(
                            method.name.as_str(),
                            phux_window::ENV | phux_window::ENDS_WITH
                        )
                })
                .map(|method| format!("`{}`", method.name))
                .collect::<Vec<_>>();
            let _ = writeln!(
                body,
                "| `{}` | `{}` | {} |",
                creator.name.as_str(),
                flavor.name.as_str(),
                methods.join(", ")
            );
        }
    }
    body.push_str(
        "\nOn Linux, `sh.phux.window` also offers `env` and `ends_with` on `app` for private screens. \
         On macOS, `app` uses the person's screen and requires the `window` class. \
         On both systems, `screen` requires the `display` class.\n\n## 1.x wire permissions\n\n\
         The following tables come from `phux_protocol::kinds`. The same rows drive the 1.x workload-auth classifier, so the verbs listed for a method \
         are the verbs dispatch requires. A method is invoked through its \
         typed frame or command. The catalog describes methods and is never \
         an invocation handle, and reading it grants nothing.\n\n\
         Verbs are a closed set. A method whose rows \
         need only `INVENTORY` or `OBSERVE` is read-only; any other verb can \
         change server state; a method no row admits by verb (the `COMMAND` \
         envelope, a denied method) counts as mutating. A gate is the \
         `HELLO_OK` feature bit a client must see before relying on the \
         method, named as `phux status --json` names it; a gate in the \
         trailing words is marked `(features_ext)` or `(features_ext2)`. \
         Unmarked gates live in `features`.\n\n\
         Transport ALPNs are not methods. `phux-quic/1` is the terminal \
         channel, `phux-enroll/1` enrollment, `phux-relay/1` the relay \
         connector, `phux-satellite/1` a satellite's link, `phux-coord/1` \
         mail and claims, and `phux-share/1` the terminal-free share \
         channel. A share key and a full-join satellite (`link = \"full\"`) \
         dial `phux-share/1` only. The full join is read-write on configured \
         shares and nothing else; a missing marker is not a join. \
         `Command::Share` on `phux-quic/1` is owner and local clients only. \
         There is no separate SHARE feature bit in this slice. See \
         `docs/remote.md#linking-machines`.\n",
    );
    push_methods(
        &mut body,
        "## Server methods",
        "Addressed to the server or the connection rather than to one resource.",
        kinds::SERVER_METHODS,
    );
    push_events(&mut body, "## Server events", kinds::SERVER_EVENTS);
    push_methods(
        &mut body,
        "## Substrate methods",
        "Shared across resource kinds. Only resources with an output stream support attachment.",
        kinds::SUBSTRATE_METHODS,
    );
    push_events(&mut body, "## Substrate events", kinds::SUBSTRATE_EVENTS);
    for kind in &kinds::KINDS {
        push_kind(&mut body, kind);
    }
    push_rules(
        &mut body,
        "## Client frame classification",
        "Every client-originated frame lands on exactly one row.",
        &FRAME_RULES,
    );
    push_rules(
        &mut body,
        "## Command classification",
        "Every command nested in `COMMAND` lands on exactly one row; the \
         envelope alone grants nothing.",
        &COMMAND_RULES,
    );

    Page {
        file: "kinds.md",
        title: "Resource kinds",
        summary: "Built-in block creators, their flavors and methods, and 1.x wire permissions.",
        lede: "Built-in block creators, their flavors and methods, and 1.x wire permissions.",
        body,
    }
}

fn push_kind(body: &mut String, kind: &KindSpec) {
    let _ = write!(
        body,
        "\n## Kind `{}`\n\nWire tag `{}`; gate: {}.\n",
        kind.name,
        kind.kind.as_wire(),
        gate(kind.gate),
    );
    push_methods(body, "### Methods", "The kind's facet.", kind.methods);
    push_events(body, "### Events", kind.events);
    body.push_str("\n### Resource metadata keys\n\n");
    if kind.metadata_keys.is_empty() {
        body.push_str("None.\n");
    }
    for key in kind.metadata_keys {
        let _ = writeln!(body, "- `{key}`");
    }
}

fn push_methods(body: &mut String, heading: &str, intro: &str, methods: &[MethodSpec]) {
    let _ = write!(
        body,
        "\n{heading}\n\n{intro}\n\n\
         | Method | Carrier | Requires | Mutating | Gate | Status |\n\
         |---|---|---|---|---|---|\n"
    );
    for method in methods {
        let _ = writeln!(
            body,
            "| `{}` | {} | {} | {} | {} | {} |",
            method.name,
            carrier(method.carrier),
            requires(method),
            if method.mutating() { "yes" } else { "no" },
            gate(method.gate),
            if method.shipped {
                "shipped"
            } else {
                "spec-only"
            },
        );
    }
}

fn push_events(body: &mut String, heading: &str, events: &[EventSpec]) {
    let _ = write!(body, "\n{heading}\n\n");
    if events.is_empty() {
        body.push_str("None.\n");
        return;
    }
    body.push_str("| Event | Tag |\n|---|---|\n");
    for event in events {
        let _ = writeln!(body, "| `{}` | `0x{:02x}` |", event.name, event.tag);
    }
}

/// Escape `|` for use inside a markdown table cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

fn push_rules(body: &mut String, heading: &str, intro: &str, rules: &[&Rule]) {
    let _ = write!(
        body,
        "\n{heading}\n\n{intro}\n\n| Case | Requires | Subject |\n|---|---|---|\n"
    );
    for rule in rules {
        let _ = writeln!(
            body,
            "| {} | {} | `{:?}` |",
            cell(rule.case),
            rule.requirement_label(),
            rule.subject,
        );
    }
}

fn carrier(carrier: Carrier) -> String {
    match carrier {
        Carrier::Frame(type_byte) => format!("frame `0x{type_byte:02x}`"),
        Carrier::Command(tag) => format!("command `0x{tag:02x}`"),
        Carrier::Metadata(_) => "metadata key".to_owned(),
    }
}

/// The verbs a method can need, or, for a method no row grants by verb, the
/// distinct labels of its rows (`exempt: ...`, `nested`, `deny`).
fn requires(method: &MethodSpec) -> String {
    let verbs = method.verbs();
    if verbs.is_empty() {
        let mut labels: Vec<String> = method
            .rules
            .iter()
            .map(|rule| rule.requirement_label())
            .collect();
        labels.dedup();
        return labels.join("; ");
    }
    let mut label = verbs.iter().map(Verb::name).collect::<Vec<_>>().join(", ");
    if method.owner_uds_only() {
        label.push_str(" (owner socket only)");
    }
    if method
        .rules
        .iter()
        .any(|rule| rule.subject == phux_protocol::kinds::Subject::ControlledDocument)
    {
        label.push_str(" (control grant or owner socket)");
    }
    label
}

fn gate(gate: Option<FeatureGate>) -> String {
    let Some(gate) = gate else {
        return "none".to_owned();
    };
    match gate.word() {
        FeatureWord::Features => format!("`{}`", gate.snake_name()),
        FeatureWord::FeaturesExt => format!("`{}` (features_ext)", gate.snake_name()),
        FeatureWord::FeaturesExt2 => format!("`{}` (features_ext2)", gate.snake_name()),
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::caps::ServerFeature;
    use phux_protocol::kinds::{self, COMMAND_RULES, FRAME_RULES, FeatureGate};

    use super::{cell, gate, page};

    /// A gate names its caps word, so an extended feature is not "none".
    #[test]
    fn gate_cell_names_the_caps_word() {
        assert_eq!(gate(None), "none");
        assert_eq!(
            gate(Some(FeatureGate::Features(ServerFeature::ListDirectory))),
            "`list_directory`"
        );
        let ext = FeatureGate::FeaturesExt {
            mask: 0x1,
            wire_name: "PATH_QUERY",
        };
        assert_eq!(gate(Some(ext)), "`path_query` (features_ext)");
    }

    /// A `|` inside a case cannot split its table row.
    #[test]
    fn a_pipe_in_a_cell_is_escaped() {
        assert_eq!(cell("`{ a: X | Y }`"), "`{ a: X \\| Y }`");
    }

    #[test]
    fn kinds_page_lists_every_method_and_rule() {
        let body = page().body;
        for method in kinds::methods() {
            assert!(
                body.contains(&format!("| `{}` |", method.name)),
                "kinds.md has no row for method {}",
                method.name
            );
        }
        for rule in FRAME_RULES.iter().chain(COMMAND_RULES.iter()) {
            assert!(
                body.contains(&format!(
                    "| {} | {} |",
                    cell(rule.case),
                    rule.requirement_label()
                )),
                "kinds.md has no row for rule {}",
                rule.case
            );
        }
    }
}
