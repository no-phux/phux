import { filterset } from "../blood/suites.ts";

// The e2e lane's selection, read by `just test-archive` and `just e2e`
// through `eval "$(bun tools/main.ts e2e-select)"`. These are nextest binary
// IDs; Cargo's --test names are their suffixes. Keep them unique across
// packages. tools/src/policy/e2e-lanes.test.ts fails when an ignored
// `*_e2e.rs` is in no lane.
export const E2E_BINARIES = [
  "phux::automation_e2e",
  "phux::terminal_e2e",
  "phux::recording_e2e",
  "phux::lifecycle_e2e",
  "phux::first_five_minutes_e2e",
  "phux::upload_e2e",
  "phux::download_e2e",
  "phux::cp_e2e",
  "phux::git_e2e",
  "phux::credentials_e2e",
  "phux-server::perf",
] as const;

export interface E2eSelection {
  /** Cargo `--test` arguments. */
  readonly targets: readonly string[];
  /** The nextest filterset naming every selected binary. */
  readonly filter: string;
  /** Extra partition arguments for a narrowed lane. */
  readonly partitionExtra: readonly string[];
}

/**
 * The binaries `PHUX_UNIT_TARGETS` (`pkg:bin[:features]`, comma-separated)
 * names. Narrow only when every requested target maps to this lane: a mixed
 * selection may contain an e2e consumer outside this list. The tests in
 * `attaching` are left out: they need a terminal client.
 */
export function selectE2e(unitTargets: string, attaching: readonly string[] = []): E2eSelection {
  // `IFS=, read -ra` drops one trailing empty field.
  const specs = unitTargets === "" ? [] : unitTargets.replace(/,$/, "").split(",");
  const selected: string[] = [];
  for (const spec of specs) {
    const [pkg = "", bin = ""] = spec.split(":");
    const id = E2E_BINARIES.find((candidate) => candidate === `${pkg}::${bin}`);
    if (id !== undefined) selected.push(id);
  }
  let partitionExtra = ["--no-tests=warn"];
  let chosen: readonly string[] = selected;
  if (selected.length === 0 || selected.length !== specs.length) {
    partitionExtra = [];
    chosen = E2E_BINARIES;
  }
  const targets = chosen.flatMap((id) => ["--test", id.slice(id.indexOf("::") + 2)]);
  const all = chosen.map((id) => `binary_id(${id})`).join(" + ");
  return {
    targets,
    filter: attaching.length === 0 ? all : `(${all}) - (${filterset(attaching)})`,
    partitionExtra,
  };
}

/** A single-quoted POSIX shell word. */
export function shellQuote(value: string): string {
  return /^[\w@%+=:,./-]+$/.test(value) ? value : `'${value.replaceAll("'", `'\\''`)}'`;
}

/**
 * Bash assignments of `e2e_targets`, `e2e_filter`, `e2e_partition_extra`, and
 * of `attaching_filter`: the tests that need a terminal client.
 */
export function e2eAssignments(selection: E2eSelection, attaching: readonly string[]): string {
  const array = (values: readonly string[]) => `(${values.map(shellQuote).join(" ")})`;
  return [
    `e2e_targets=${array(selection.targets)}`,
    `e2e_filter=${shellQuote(selection.filter)}`,
    `e2e_partition_extra=${array(selection.partitionExtra)}`,
    `attaching_filter=${shellQuote(filterset(attaching))}`,
  ].join("\n");
}
