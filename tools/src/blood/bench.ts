// Holds the benchmarks of a Blood package to what was recorded for them. What a benchmark allocates is
// the same on every machine and may hardly grow. Its time is not, and only a multiple of it counts.
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { list, table } from "../lib/value.ts";

export interface Cost {
  readonly ns: number;
  readonly allocs: number;
}
export type Costs = Readonly<Record<string, Cost>>;

const MOST_ALLOCS = 1.1;
/** A few more never matter, where 1.1 times next to none is none. */
const SPARE_ALLOCS = 8;
const MOST_TIME = 5;

const count = (value: unknown, what: string): number => {
  if (typeof value !== "number") throw new Failure(`blood bench gave no ${what}`);
  return value;
};

/** What `blood bench --json` printed. */
export function costs(json: string): Costs {
  const all = list(table(JSON.parse(json))["benchmarks"]);
  if (all.length === 0) throw new Failure("blood bench ran nothing");
  return Object.fromEntries(
    all.map((one) => {
      const { name, stats } = table(one);
      const each = table(stats);
      const cost: Cost = {
        ns: Math.round(count(each["median_ns_per_iter"], "time")),
        allocs: Math.round(count(each["allocs_per_iter"], "allocations")),
      };
      return [String(name), cost];
    }),
  );
}

/** What is wrong with `now`, one line each. */
export function tooDear(was: Costs, now: Costs): string[] {
  const out: string[] = [];
  for (const [name, cost] of Object.entries(now)) {
    const old = was[name];
    if (old === undefined) {
      out.push(`${name} is not recorded; run blood-bench with --save`);
      continue;
    }
    if (cost.allocs > old.allocs * MOST_ALLOCS + SPARE_ALLOCS)
      out.push(`${name} allocates ${cost.allocs} times, and ${old.allocs} were recorded`);
    if (cost.ns > old.ns * MOST_TIME)
      out.push(`${name} takes ${cost.ns} ns, over ${MOST_TIME} times the ${old.ns} recorded`);
  }
  for (const name of Object.keys(was))
    if (now[name] === undefined) out.push(`${name} is recorded and did not run`);
  return out;
}

export function bench(directory: string, save: boolean): number {
  const at = resolve(directory);
  const blood = process.env["BLOOD"] ?? "blood";
  const ran = Bun.spawnSync([blood, "bench", ".", "--samples", "10", "--json"], {
    cwd: at,
    stdin: "ignore",
    stderr: "inherit",
  });
  if (ran.exitCode !== 0) throw new Failure(`blood bench failed in ${directory}`);
  const now = costs(ran.stdout.toString());
  for (const [name, { ns, allocs }] of Object.entries(now))
    console.log(
      `${name.padEnd(40)} ${(ns / 1000).toFixed(1).padStart(10)} us ${allocs} allocations`,
    );
  const file = join(at, "bench.json");
  if (save) {
    writeFileSync(file, `${JSON.stringify(now, null, 2)}\n`);
    return 0;
  }
  // SAFETY: this file is written by the branch above.
  const wrong = tooDear(JSON.parse(readFileSync(file, "utf8")) as Costs, now);
  for (const line of wrong) console.error(line);
  return wrong.length === 0 ? 0 : 1;
}
