// Source counts are independent of compiler features, targets and lint levels.
// Scan crates/*/src, including inline tests, but ignore comments and literals.
// `sleep` counts the tests alone, crates/*/tests too: a test waits for what it
// needs with `eventually`, or moves a paused clock, and never guesses a time.
import { existsSync, readFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { git, show } from "../lib/git.ts";
import { repoPath } from "../lib/repo.ts";
import { isTable } from "../lib/value.ts";
import { productionFiles, rustCode } from "./rust-production.ts";

const BASELINE = "tools/src/policy/lint-debt-baseline.json";
const METRICS = ["allow", "unwrap", "expect", "sleep"] as const;
type Counts = Record<(typeof METRICS)[number], number>;
type Baseline = Record<string, Counts>;
const ZERO: Counts = { allow: 0, unwrap: 0, expect: 0, sleep: 0 };

export function countDebt(source: string): Counts {
  const code = rustCode(source);
  const counts = { ...ZERO };
  for (const attr of code.matchAll(/#\s*!?\s*\[\s*(?:r#)?(?:allow\s*\(|cfg_attr\s*\([^\]]*\])/g)) {
    counts.allow += [...attr[0].matchAll(/(?:\[|,)\s*(?:r#)?allow\s*\(/g)].length;
  }
  for (const call of code.matchAll(
    /(?:\.\s*(?:r#)?(unwrap|expect)\s*\(|\b(?:Option|Result)\s*::\s*(?:r#)?(unwrap|expect)\b)/g,
  )) {
    if ((call[1] ?? call[2]) === "unwrap") counts.unwrap += 1;
    else counts.expect += 1;
  }
  return counts;
}

const sleeps = (code: string): number => [...code.matchAll(/\bsleep\s*\(/g)].length;

/** The sleeps in the tests of a crate, whose sources are `files` by path. */
export function testSleeps(files: Readonly<Record<string, string>>): number {
  const shipped = productionFiles(
    Object.fromEntries(Object.entries(files).filter(([path]) => !path.includes("/tests/"))),
  );
  return Object.entries(files).reduce(
    (sum, [path, source]) => sum + sleeps(rustCode(source)) - sleeps(rustCode(shipped[path] ?? "")),
    0,
  );
}

function collect(): Baseline {
  const paths = git([
    "ls-files",
    "-z",
    "--cached",
    "--others",
    "--exclude-standard",
    "--",
    "crates",
  ]);
  const crates = new Map<string, { total: Counts; files: Record<string, string> }>();
  for (const path of new Set(paths.split("\0").sort())) {
    const match = /^crates\/([^/]+)\/(Cargo\.toml|(src|tests)\/.*\.rs)$/s.exec(path);
    const crate = match?.[1];
    if (crate === undefined || !existsSync(repoPath(path))) continue;
    const seen = crates.get(crate) ?? { total: { ...ZERO }, files: {} };
    crates.set(crate, seen);
    if (match?.[3] === undefined) continue;
    const source = readFileSync(repoPath(path), "utf8");
    seen.files[path] = source;
    if (match[3] === "tests") continue;
    const file = countDebt(source);
    for (const metric of METRICS) seen.total[metric] += file[metric];
  }
  return Object.fromEntries(
    [...crates].map(([crate, { total, files }]) => [crate, { ...total, sleep: testSleeps(files) }]),
  );
}

function count(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0) {
    throw new Failure(`${BASELINE}: counts must be nonnegative integers`);
  }
  return value;
}

function parse(text: string): Baseline {
  const value: unknown = JSON.parse(text);
  if (!isTable(value)) throw new Failure(`${BASELINE}: expected an object keyed by crate`);
  return Object.fromEntries(
    Object.entries(value).map(([crate, row]) => {
      if (!isTable(row)) {
        throw new Failure(`${BASELINE}: expected ${METRICS.join(", ")} counts for ${crate}`);
      }
      return [
        crate,
        {
          allow: count(row.allow),
          unwrap: count(row.unwrap),
          expect: count(row.expect),
          // A base from before sleeps were counted sets no limit.
          sleep: row.sleep === undefined ? Number.POSITIVE_INFINITY : count(row.sleep),
        },
      ];
    }),
  );
}

export function debtChanges(before: Baseline, after: Baseline, increasesOnly: boolean): string[] {
  const crates = new Set([...Object.keys(before), ...Object.keys(after)].sort());
  return [...crates].flatMap((crate) => {
    const prev = (Object.hasOwn(before, crate) ? before[crate] : undefined) ?? ZERO;
    const next = (Object.hasOwn(after, crate) ? after[crate] : undefined) ?? ZERO;
    return METRICS.filter((metric) =>
      increasesOnly ? next[metric] > prev[metric] : next[metric] !== prev[metric],
    ).map((metric) => `${crate} ${metric}: ${prev[metric]} → ${next[metric]}`);
  });
}

/** What rose, where code that moved into a new crate may bring along what the
 * other crates lost in the same change, and nothing more. So no crate that was
 * there rises, and neither does the sum. */
export function debtIncreases(before: Baseline, after: Baseline): string[] {
  const moves = (metric: keyof Counts): boolean => {
    const crates = [...new Set([...Object.keys(before), ...Object.keys(after)])];
    const change = (crate: string) =>
      (after[crate]?.[metric] ?? 0) - (before[crate]?.[metric] ?? 0);
    const lost = crates.map((crate) => Math.max(0, -change(crate)));
    const taken = crates.map((crate) => (Object.hasOwn(before, crate) ? 0 : change(crate)));
    return sum(taken) <= sum(lost);
  };
  const moved = new Set(METRICS.filter(moves));
  const start: Baseline = { ...before };
  for (const [crate, row] of Object.entries(after)) {
    if (Object.hasOwn(before, crate)) continue;
    const counts = { ...ZERO };
    for (const metric of moved) counts[metric] = row[metric];
    start[crate] = counts;
  }
  return debtChanges(start, after, true);
}

const sum = (counts: readonly number[]): number => counts.reduce((all, one) => all + one, 0);

export function lintDebt(print: boolean, base?: string): number {
  if (print) {
    console.log(JSON.stringify(collect(), null, 2));
    return 0;
  }
  const baseline = parse(readFileSync(repoPath(BASELINE), "utf8"));
  if (base !== undefined) {
    const prior = show(base, BASELINE);
    if (prior === undefined) return 0; // The baseline is being introduced.
    const increases = debtIncreases(parse(prior), baseline);
    if (increases.length)
      throw new Failure(`baseline increases are forbidden\n${increases.join("\n")}`);
    return 0;
  }
  const measured = collect();
  const changes = debtChanges(baseline, measured, false);
  if (changes.length) {
    throw new Failure(
      `source differs from ${BASELINE}\n${changes.join("\n")}\nRecord reductions with: bun tools/main.ts lint-debt --print > ${BASELINE}`,
    );
  }
  console.log(`lint-debt: ${Object.keys(measured).length} crates match their baseline`);
  return 0;
}
