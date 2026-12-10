// Source counts are independent of compiler features, targets and lint levels.
// Scan crates/*/src, including inline tests, but ignore comments and literals.
import { existsSync, readFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { git, show } from "../lib/git.ts";
import { repoPath } from "../lib/repo.ts";
import { isTable } from "../lib/value.ts";
import { rustCode } from "./rust-production.ts";

const BASELINE = "tools/src/policy/lint-debt-baseline.json";
const METRICS = ["allow", "unwrap", "expect"] as const;
type Counts = Record<(typeof METRICS)[number], number>;
type Baseline = Record<string, Counts>;
const ZERO: Counts = { allow: 0, unwrap: 0, expect: 0 };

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
  const counts = new Map<string, Counts>();
  for (const path of new Set(paths.split("\0").sort())) {
    const match = /^crates\/([^/]+)\/(Cargo\.toml|src\/.*\.rs)$/s.exec(path);
    const crate = match?.[1];
    if (crate === undefined || !existsSync(repoPath(path))) continue;
    const total = counts.get(crate) ?? { ...ZERO };
    if (match?.[2] !== "Cargo.toml") {
      const file = countDebt(readFileSync(repoPath(path), "utf8"));
      for (const metric of METRICS) total[metric] += file[metric];
    }
    counts.set(crate, total);
  }
  return Object.fromEntries(counts);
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
      if (!isTable(row) || Object.keys(row).length !== METRICS.length) {
        throw new Failure(`${BASELINE}: expected allow, unwrap and expect counts for ${crate}`);
      }
      return [
        crate,
        { allow: count(row.allow), unwrap: count(row.unwrap), expect: count(row.expect) },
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

export function lintDebt(print: boolean, base?: string): number {
  if (print) {
    console.log(JSON.stringify(collect(), null, 2));
    return 0;
  }
  const baseline = parse(readFileSync(repoPath(BASELINE), "utf8"));
  if (base !== undefined) {
    const prior = show(base, BASELINE);
    if (prior === undefined) return 0; // The baseline is being introduced.
    const increases = debtChanges(parse(prior), baseline, true);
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
