import { isTable } from "../lib/value.ts";

export function runnerLabels(value: unknown): string[] {
  if (typeof value === "string") return [value.trim()];
  if (Array.isArray(value)) return value.flatMap(runnerLabels);
  if (isTable(value)) return runnerLabels(value["labels"]);
  return [];
}

// Actions allows both matrix.os and matrix['os'] for the same runner axis.
export function runnerAxes(labels: string[]): string[] {
  return labels.flatMap((label) => {
    const match = /^\$\{\{\s*matrix(?:\.([\w-]+)|\[\s*'([^']+)'\s*\])\s*\}\}$/.exec(label);
    const key = match?.[1] ?? match?.[2];
    return key ? [key] : [];
  });
}
