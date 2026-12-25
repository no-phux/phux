// The whole comparison: the probes on both clients, phux's own suites on the
// Blood one, and what changed since the results in blood/parity were recorded.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { repoPath } from "../lib/repo.ts";
import { table } from "../lib/value.ts";
import { checkedItems, report } from "./parity.ts";
import { PROBES, runProbes, type Results } from "./run.ts";
import { readSuites, runSuites } from "./suites.ts";

const RECORD = "blood/parity/results.json";
/** The same with a phux whose server runs on the Blood engine. */
const RECORD_ENGINE = "blood/parity/results-blood-engine.json";
const PAGE = "blood/parity/README.md";

/** Whether each probe and each end-to-end test passed. */
export interface Recorded {
  readonly probes: Readonly<Record<string, boolean>>;
  readonly suites: Readonly<Record<string, boolean>>;
}

const booleans = (value: unknown): Record<string, boolean> =>
  Object.fromEntries(Object.entries(table(value)).map(([name, passed]) => [name, passed === true]));

export function parseRecorded(text: string): Recorded {
  const document = table(JSON.parse(text));
  return { probes: booleans(document["probes"]), suites: booleans(document["suites"]) };
}

export function readRecorded(engine: boolean): Recorded {
  const path = repoPath(engine ? RECORD_ENGINE : RECORD);
  if (!existsSync(path)) return { probes: {}, suites: {} };
  return parseRecorded(readFileSync(path, "utf8"));
}

const counted = (of: Readonly<Record<string, boolean>>): string =>
  `${Object.values(of).filter(Boolean).length} of ${Object.keys(of).length}`;

/** What passed before and does not now, then what passes now and did not. */
export function changes(before: Recorded, now: Recorded): { lost: string[]; gained: string[] } {
  const lost: string[] = [];
  const gained: string[] = [];
  for (const kind of ["probes", "suites"] as const) {
    for (const [name, passed] of Object.entries(now[kind])) {
      const was = before[kind][name] === true;
      if (was && !passed) lost.push(name);
      if (!was && passed) gained.push(name);
    }
  }
  return { lost, gained };
}

export function page(recorded: Recorded, engine: Recorded): string {
  const { judges, notApplicable } = readSuites();
  const results: Results = {};
  for (const [name, passed] of Object.entries(recorded.probes)) results[name] = passed ? null : "";
  const passes = Object.values(recorded.suites).filter(Boolean).length;
  const probes = Object.values(recorded.probes);
  const verdict = (test: string): string => {
    const passed = recorded.suites[test];
    if (passed === undefined) return "not run";
    return passed ? "pass" : "**fail**";
  };
  return `# How far the Blood terminal client is

Written by \`just blood-tui-check --record\`; do not edit it. The Blood client is
done when nothing is missing in the first two rows and every test below passes.

\`\`\`sh
just blood-tui-check           # measure it again; fails when something that worked stops
just blood-tui attach          # try it: any \`phux\` arguments work
\`\`\`

## What it does

${probes.filter(Boolean).length} of ${probes.length} probes pass; the Rust UI passes all of them.
[\`items.toml\`](./items.toml) ranks everything the Rust UI does. An item works when every
probe for it passes, and counts as missing while it has none.

Those are with libghostty in the server. With [the Blood engine](../ghostty) there,
${counted(engine.probes)} probes and ${counted(engine.suites)} of the tests below pass.

${report(checkedItems(PROBES), PROBES, results)}

## phux's own end-to-end tests

${passes} of ${judges.length} pass with the Blood client in the Rust UI's place, unchanged.

| Test | Result |
|---|---|
${judges.map((test) => `| \`${test.replace(/^\w+::/, "")}\` | ${verdict(test)} |`).join("\n")}

Not applicable:

${[...notApplicable].map(([name, reason]) => `- \`${name}\`: ${reason}.`).join("\n")}
`;
}

export interface Comparison {
  readonly phux: string;
  readonly blood: string;
  readonly jobs: number;
  readonly suites: boolean;
  readonly record: boolean;
  /** `phux` was built with the Blood engine, which has a record of its own. */
  readonly engine: boolean;
}

export async function compare(options: Comparison): Promise<number> {
  const { phux, blood, jobs } = options;
  const names = Object.keys(PROBES);
  checkedItems(PROBES);
  const record = options.engine ? RECORD_ENGINE : RECORD;
  const before = readRecorded(options.engine);

  console.log("The Rust UI, which must pass every probe:");
  const control = await runProbes({ phux, blood: undefined }, names, jobs);
  // What the Rust UI fails once says nothing about the Blood client; what it fails twice is a fault.
  const again = names.filter((name) => control[name] !== null);
  for (const name of again) console.log(`\n--- ${name}, tried again\n${control[name] ?? ""}`);
  if (again.length > 0)
    Object.assign(control, await runProbes({ phux, blood: undefined }, again, 1));
  const unfair = names.filter((name) => control[name] !== null);
  if (unfair.length > 0) {
    const why = unfair.map((name) => `--- ${name}\n${control[name] ?? ""}`).join("\n");
    throw new Failure(`the Rust UI fails, so nothing was measured:\n${why}`);
  }

  console.log("\nThe Blood client:");
  const measured = await runProbes({ phux, blood }, names, jobs);
  const probes = Object.fromEntries(names.map((name) => [name, measured[name] === null]));
  for (const name of names) {
    if (measured[name] !== null) console.log(`\n--- ${name}\n${measured[name] ?? ""}`);
  }
  let { suites } = before;
  if (options.suites) {
    const ran = await runSuites(blood);
    suites = Object.fromEntries([...ran].map(([test, passed]) => [test, passed === true]));
  }

  const now = { probes, suites };
  const { lost, gained } = changes(before, now);
  console.log(`\nBlood client: ${counted(probes)} probes, ${counted(suites)} end-to-end tests`);
  if (gained.length > 0) console.log(`newly passing: ${gained.join(", ")}`);
  if (options.record) {
    writeFileSync(repoPath(record), `${JSON.stringify(now, null, 2)}\n`);
    writeFileSync(repoPath(PAGE), page(readRecorded(false), readRecorded(true)));
    console.log(`wrote ${record} and ${PAGE}`);
    return 0;
  }
  if (lost.length === 0) return 0;
  throw new Failure(`these passed when ${record} was recorded: ${lost.join(", ")}`);
}
