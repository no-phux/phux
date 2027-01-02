import { deepEqual, isTable, str, table, type Table } from "../lib/value.ts";

export type AppleLeg = { job: string; leg?: string; name?: string; runsOn: string };

export function appleLegs(jobId: string, lane: Table): AppleLeg[] {
  const labels = runnerLabels(lane["runs-on"]);
  const matrix = table(lane["strategy"])["matrix"];
  if (!labels.some((label) => isAppleRunner(label) || label.includes("${{"))) return [];
  return budgetRows(matrix).flatMap((row) => {
    const resolved = labels.flatMap((label) => resolveLabel(label, row));
    // A matrix value can itself supply an expression. Check after substitution.
    const dynamic = resolved.find((label) => label.includes("${{"));
    if (dynamic !== undefined)
      throw new Error(`Review Apple budget for dynamic runner: ${dynamic}`);
    const runner = resolved.find(isAppleRunner);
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

function runnerLabels(value: unknown): string[] {
  if (typeof value === "string") return [value.trim()];
  if (Array.isArray(value)) return value.flatMap(runnerLabels);
  if (isTable(value)) return runnerLabels(value["labels"]);
  return [];
}

const matrixExpression = /\$\{\{\s*matrix\s*((?:\.|\[)[^}]+?)\s*\}\}/i;

// Actions paths can mix property names and array indices, e.g. matrix.target.runners[0].
function matrixValue(row: Table, path: string): unknown {
  // Consume whitespace between tokens without changing quoted property names.
  const parts = [...path.matchAll(/(?:\.\s*([\w-]+)|\[\s*(?:'([^']+)'|(\d+))\s*\])\s*/g)];
  if (parts.map(([token]) => token).join("") !== path) {
    throw new Error(`Review Apple budget for dynamic runner: matrix${path}`);
  }
  return parts.reduce<unknown>(
    (value, part) => runnerProperty(value, part[1] ?? part[2] ?? Number(part[3])),
    row,
  );
}

function runnerProperty(value: unknown, key: string | number): unknown {
  // Keep an unresolved container visible to the dynamic runner check in appleLegs.
  if (str(value)?.includes("${{")) return value;
  // Actions coerces the index according to the container, regardless of quoting.
  if (Array.isArray(value)) return value[Math.floor(Number(key))];
  // Actions context dictionaries ignore case; preserve the original runner label.
  const wanted = String(key).toLowerCase();
  return Object.entries(table(value)).find(([name]) => name.toLowerCase() === wanted)?.[1];
}

function resolveLabel(label: string, row: Table): string[] {
  // A standalone expression can select a list of labels. Embedded values are text.
  const parts = label.split(matrixExpression);
  const [prefix, path, suffix] = parts;
  if (parts.length === 3 && prefix === "" && path && suffix === "") {
    return runnerLabels(matrixValue(row, path));
  }
  return [parts.map((part, i) => (i % 2 === 0 ? part : matrixValue(row, part))).join("")];
}

// An unresolved row must not become {}: an empty exclusion matches every job.
function explicitRows(value: unknown): Table[] {
  if (!Array.isArray(value) || !value.every(isTable))
    throw new Error("Review Apple budget for dynamic matrix");
  return value;
}

// Actions schedules the product of the axes, minus partial row exclusions.
// Include-only matrices instead schedule one job per explicit row.
export function budgetRows(matrix: unknown): Table[] {
  const { include, exclude, ...axes } = table(matrix);
  if (typeof matrix === "string") throw new Error("Review Apple budget for dynamic matrix");
  const exclusions = explicitRows(exclude ?? []).map((item) => Object.entries(item));
  const additions = include === undefined ? [] : explicitRows(include);
  if (include !== undefined && Object.keys(axes).length === 0) return additions;
  let rows: Table[] = [{}];
  for (const [key, values] of Object.entries(axes)) {
    if (!Array.isArray(values)) throw new Error(`Unknown Apple matrix axis: ${key}`);
    rows = rows.flatMap((row) => values.map((value: unknown) => ({ ...row, [key]: value })));
  }
  const original = rows.filter(
    (row) => !exclusions.some((pairs) => pairs.every(([k, v]) => row[k] === v)),
  );
  if (additions.length === 0) return original;
  if (JSON.stringify(matrix).includes("${{"))
    throw new Error("Review Apple budget for dynamic matrix");
  return applyIncludes(original, additions);
}

// Only original combinations are eligible. Later includes can replace fields
// added by earlier ones, but cannot overwrite an axis or extend an appended job.
function applyIncludes(original: Table[], additions: Table[]): Table[] {
  const rows = original.map((row) => ({ ...row }));
  for (const addition of additions) {
    const fields = Object.entries(addition);
    let matched = false;
    for (const [index, row] of original.entries()) {
      if (fields.some(([key, value]) => Object.hasOwn(row, key) && !deepEqual(row[key], value)))
        continue;
      rows[index] = { ...rows[index], ...addition };
      matched = true;
    }
    if (!matched) rows.push(addition);
  }
  return rows;
}
