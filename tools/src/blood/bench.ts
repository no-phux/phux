// Holds the benchmarks of a Blood package to what was recorded for them. What a benchmark allocates is
// the same on every machine and may hardly grow. Its time depends on the machine: it is printed, no more.
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { list, table } from "../lib/value.ts";
import { compilerPath, DESKTOP, exclusively, WORK, workspace } from "./desk.ts";

export interface Cost {
  readonly ns: number;
  readonly allocs: number;
}
export type Costs = Readonly<Record<string, Cost>>;
/** How often each benchmark allocates. */
export type Allocs = Readonly<Record<string, number>>;

const MOST_ALLOCS = 1.1;
/** A few more never matter, where 1.1 times next to none is none. */
const SPARE_ALLOCS = 8;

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
export function tooDear(was: Allocs, now: Costs): string[] {
  const out: string[] = [];
  for (const [name, cost] of Object.entries(now)) {
    const old = was[name];
    if (old === undefined) {
      out.push(`${name} is not recorded; run blood-bench with --save`);
      continue;
    }
    if (cost.allocs > old * MOST_ALLOCS + SPARE_ALLOCS)
      out.push(`${name} allocates ${cost.allocs} times, and ${old} were recorded`);
  }
  for (const name of Object.keys(was))
    if (now[name] === undefined) out.push(`${name} is recorded and did not run`);
  return out;
}

export function bench(directory: string, save: boolean): number {
  const at = resolve(directory);
  const run = (blood: string, cwd: string) =>
    Bun.spawnSync([blood, "bench", ".", "--samples", "10", "--json"], {
      cwd,
      stdin: "ignore",
      stderr: "inherit",
    });
  // The app is built in a workspace of its own.
  const ran =
    at === DESKTOP
      ? exclusively(() => {
          workspace();
          return run(compilerPath(), join(WORK, "desktop"));
        })
      : run(process.env["BLOOD"] ?? "blood", at);
  if (ran.exitCode !== 0) throw new Failure(`blood bench failed in ${directory}`);
  const now = costs(ran.stdout.toString());
  for (const [name, { ns, allocs }] of Object.entries(now))
    console.log(
      `${name.padEnd(40)} ${(ns / 1000).toFixed(1).padStart(10)} us ${allocs} allocations`,
    );
  const file = join(at, "bench.json");
  if (save) {
    const allocs = Object.fromEntries(
      Object.entries(now).map(([name, cost]) => [name, cost.allocs]),
    );
    writeFileSync(file, `${JSON.stringify(allocs, null, 2)}\n`);
    return 0;
  }
  // SAFETY: this file is written by the branch above.
  const wrong = tooDear(JSON.parse(readFileSync(file, "utf8")) as Allocs, now);
  for (const line of wrong) console.error(line);
  return wrong.length === 0 ? 0 : 1;
}
