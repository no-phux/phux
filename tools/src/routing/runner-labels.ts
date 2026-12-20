import { isTable, list, table, type Table } from "../lib/value.ts";

export function runnerLabels(value: unknown): string[] {
  if (typeof value === "string") return [value.trim()];
  if (Array.isArray(value)) return value.flatMap(runnerLabels);
  if (isTable(value)) return runnerLabels(value["labels"]);
  return [];
}

// Actions allows both matrix.os and matrix['os'], including on object-valued axes.
export function runnerPaths(labels: string[]): string[][] {
  return labels.flatMap((label) => {
    const path = /^\$\{\{\s*matrix(.+?)\s*\}\}$/.exec(label)?.[1];
    if (!path) return [];
    const parts = [...path.matchAll(/\.([\w-]+)|\[\s*'([^']+)'\s*\]/g)];
    if (parts.map(([token]) => token).join("") !== path) return [];
    return [parts.map((part) => part[1] ?? part[2] ?? "")];
  });
}

export function matrixLabels(row: Table, paths: string[][]): string[] {
  return paths.flatMap((path) =>
    runnerLabels(path.reduce<unknown>((value, key) => table(value)[key], row)),
  );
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
