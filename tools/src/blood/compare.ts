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

export function page(recorded: Recorded): string {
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
}

export async function compare(options: Comparison): Promise<number> {
  const { phux, blood, jobs } = options;
  const names = Object.keys(PROBES);
  checkedItems(PROBES);
  const before = existsSync(repoPath(RECORD))
    ? parseRecorded(readFileSync(repoPath(RECORD), "utf8"))
    : { probes: {}, suites: {} };

  console.log("The Rust UI, which must pass every probe:");
  const control = await runProbes({ phux, blood: undefined }, names, jobs);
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
  const count = (of: Readonly<Record<string, boolean>>): string =>
    `${Object.values(of).filter(Boolean).length} of ${Object.keys(of).length}`;
  console.log(`\nBlood client: ${count(probes)} probes, ${count(suites)} end-to-end tests`);
  if (gained.length > 0) console.log(`newly passing: ${gained.join(", ")}`);
  if (options.record) {
    writeFileSync(repoPath(RECORD), `${JSON.stringify(now, null, 2)}\n`);
    writeFileSync(repoPath(PAGE), page(now));
    console.log(`wrote ${RECORD} and ${PAGE}`);
    return 0;
  }
  if (lost.length === 0) return 0;
  throw new Failure(`these passed when ${RECORD} was recorded: ${lost.join(", ")}`);
}
