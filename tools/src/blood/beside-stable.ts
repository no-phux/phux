// Every probe and step of the terminal client with two phuxes: the one that people have, and the one that is to take its
// place. What the first does, the second has to do too. It goes when nobody has a server in Rust any more.
import { appendFileSync } from "node:fs";
import { CLIENT_CHECKS, LIVE_CHECKS } from "./live-checks.ts";
import { PROBES, runProbes, type Results } from "./run.ts";

const ODD = "it does not fail any more: take it out of FAILS_IN_STABLE";

/** What each gives with one phux: why it failed, or null. */
async function all(phux: string, blood: string, jobs: number): Promise<Results> {
  const results: Results = await runProbes({ phux, blood }, Object.keys(PROBES), jobs);
  for (const [name, check] of Object.entries({ ...LIVE_CHECKS, ...CLIENT_CHECKS })) {
    try {
      await check(blood, phux, () => undefined);
      results[name] = null;
    } catch (error) {
      results[name] = error instanceof Error ? error.message : String(error);
    }
    console.log(`${results[name] === null ? "pass" : "FAIL"} ${name}`);
  }
  return results;
}

/** What the one that people have does, and the other does not. */
export const lost = (stable: Results, next: Results): string[] =>
  Object.keys(stable).filter((name) => stable[name] === null && next[name] !== null);

/** What the phux that is out is known to fail, each with its why. Whatever else it fails is a fault of the rig. */
const FAILS_IN_STABLE: Readonly<Record<string, string>> = {};

/** Where the phux that is out does not do what is known of it: then the comparison says nothing. */
export const unexpected = (stable: Results, known = FAILS_IN_STABLE): string[] =>
  Object.keys({ ...stable, ...known }).filter(
    (name) => (typeof stable[name] === "string") !== name in known,
  );

/** A line for each that fails with one of them, as a table for the summary of a run. */
export function differences(stable: Results, next: Results): string {
  const word = (why: string | null | undefined): string => (why === null ? "passes" : "fails");
  const names = Object.keys(stable);
  const rows = names
    .filter((name) => stable[name] !== null || next[name] !== null)
    .map((name) => `| ${name} | ${word(stable[name])} | ${word(next[name])} |`);
  const head = `${names.length} probes and checks. Those that fail:`;
  if (rows.length === 0) return `${names.length} probes and checks, and all pass with both.\n`;
  return [head, "", "| | the phux that is out | this one |", "|---|---|---|", ...rows, ""].join(
    "\n",
  );
}

export async function besideStable(
  stable: string,
  phux: string,
  blood: string,
  jobs: number,
): Promise<number> {
  console.log(`with ${stable}`);
  const has = await all(stable, blood, jobs);
  console.log(`\nwith ${phux}`);
  const does = await all(phux, blood, jobs);
  const gone = lost(has, does);
  for (const name of gone) console.log(`\n--- ${name}\n${does[name] ?? "it was not tried"}`);
  const odd = unexpected(has);
  for (const name of odd)
    console.log(`\n--- ${name}, with the phux that is out\n${has[name] ?? ODD}`);
  const table = differences(has, does);
  console.log(`\n${table}`);
  const summary = process.env["GITHUB_STEP_SUMMARY"];
  if (summary !== undefined) appendFileSync(summary, table);
  return gone.length + odd.length === 0 ? 0 : 1;
}
