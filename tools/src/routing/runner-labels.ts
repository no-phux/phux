import { isTable, list, str, table, type Table } from "../lib/value.ts";

export type AppleLeg = { job: string; leg?: string; name?: string; runsOn: string };

export function appleLegs(jobId: string, lane: Table): AppleLeg[] {
  const labels = runnerLabels(lane["runs-on"]);
  const matrix = table(lane["strategy"])["matrix"];
  const paths = runnerPaths(labels);
  const fixed = labels.find(isAppleRunner);
  if (fixed === undefined && paths.length === 0) return [];
  return budgetRows(matrix).flatMap((row) => {
    const runner = fixed ?? matrixLabels(row, paths).find(isAppleRunner);
    if (runner === undefined) return [];
    const leg = str(row["name"]) ?? str(row["target"]) ?? str(row["lane"]);
    return [namedLeg(jobId, lane, runner, leg)];
  });
}

function namedLeg(jobId: string, lane: Table, runsOn: string, leg?: string): AppleLeg {
  const entry: AppleLeg = { job: jobId, runsOn };
  if (leg !== undefined && leg !== jobId) entry.leg = leg;
  const name = str(lane["name"]);
  if (name !== undefined && !name.includes("${{") && !/\s/.test(name) && name !== jobId) {
    entry.name = name;
  }
  return entry;
}

function isAppleRunner(label: string): boolean {
  return /^(?:macos|xcode)-/i.test(label);
}

export function runnerLabels(value: unknown): string[] {
  if (typeof value === "string") return [value.trim()];
  if (Array.isArray(value)) return value.flatMap(runnerLabels);
  if (isTable(value)) return runnerLabels(value["labels"]);
  return [];
}

type RunnerPath = (string | number)[];

// Actions paths can mix property names and array indices, e.g. matrix.target.runners[0].
export function runnerPaths(labels: string[]): RunnerPath[] {
  return labels.flatMap((label) => {
    const path = /^\$\{\{\s*matrix(.+?)\s*\}\}$/i.exec(label)?.[1];
    if (!path) return [];
    const parts = [...path.matchAll(/\.([\w-]+)|\[\s*(?:'([^']+)'|(\d+))\s*\]/g)];
    if (parts.map(([token]) => token).join("") !== path) return [];
    return [parts.map((part) => part[1] ?? part[2] ?? Number(part[3]))];
  });
}

function runnerProperty(value: unknown, key: string | number): unknown {
  if (typeof key === "number") return list(value)[key];
  // Actions context dictionaries ignore case; preserve the original runner label.
  const wanted = key.toLowerCase();
  return Object.entries(table(value)).find(([name]) => name.toLowerCase() === wanted)?.[1];
}

export function matrixLabels(row: Table, paths: RunnerPath[]): string[] {
  return paths.flatMap((path) => runnerLabels(path.reduce<unknown>(runnerProperty, row)));
}

// Actions schedules the product of the axes, minus partial row exclusions.
// Include-only matrices instead schedule one job per explicit row.
export function budgetRows(matrix: unknown): Table[] {
  const { include, exclude, ...axes } = table(matrix);
  if ([matrix, include, exclude].some((value) => typeof value === "string"))
    throw new Error("Review Apple budget for dynamic matrix");
  if (include !== undefined) {
    if (Object.keys(axes).length > 0)
      throw new Error("Review Apple budget for mixed include and axes");
    return list(include).map(table);
  }
  let rows: Table[] = [{}];
  for (const [key, values] of Object.entries(axes)) {
    if (!Array.isArray(values)) throw new Error(`Unknown Apple matrix axis: ${key}`);
    rows = rows.flatMap((row) => values.map((value: unknown) => ({ ...row, [key]: value })));
  }
  const exclusions = list(exclude).map((item) => Object.entries(table(item)));
  return rows.filter((row) => !exclusions.some((pairs) => pairs.every(([k, v]) => row[k] === v)));
}
