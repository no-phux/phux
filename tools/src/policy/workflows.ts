// Read-only views of .github for the workflow policy tests.
import { readFileSync, readdirSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { repoPath } from "../lib/repo.ts";
import { list, str, strings, table, type Table } from "../lib/value.ts";

/** Every workflow file name, e.g. `ci.yml`. */
export function workflowNames(): string[] {
  return readdirSync(repoPath(".github/workflows"))
    .filter((name) => name.endsWith(".yml"))
    .sort();
}

export function actionNames(): string[] {
  return readdirSync(repoPath(".github/actions")).sort();
}

export function workflowText(name: string): string {
  return readFileSync(repoPath(`.github/workflows/${name}`), "utf8");
}

export function actionText(name: string): string {
  return readFileSync(repoPath(`.github/actions/${name}/action.yml`), "utf8");
}

export const workflow = (name: string): Table => table(Bun.YAML.parse(workflowText(name)));
export const action = (name: string): Table => table(Bun.YAML.parse(actionText(name)));

export function jobs(document: Table): Record<string, Table> {
  return Object.fromEntries(
    Object.entries(table(document["jobs"])).map(([name, job]) => [name, table(job)]),
  );
}

/** Every job of every workflow, labelled `file job`. */
export function everyJob(): [string, Table][] {
  return workflowNames().flatMap((name) =>
    Object.entries(jobs(workflow(name))).map(([id, lane]): [string, Table] => [
      `${name} ${id}`,
      lane,
    ]),
  );
}

export function job(document: Table, name: string): Table {
  const found = jobs(document)[name];
  if (found === undefined) throw new Error(`no job ${name}`);
  return found;
}

/** A job's steps, or a composite action's (`runs.steps`). */
export function steps(owner: Table): Table[] {
  return list(owner["steps"] ?? table(owner["runs"])["steps"]).map(table);
}

export const uses = (step: Table): string => str(step["uses"]) ?? "";
export const run = (step: Table): string => str(step["run"]) ?? "";
export const withInput = (step: Table, name: string): unknown => table(step["with"])[name];

export function needs(job: Table): string[] {
  const value = job["needs"];
  return typeof value === "string" ? [value] : list(value).map(String);
}

/** GitHub's `format('{0}-{1}', a, b)`, for expressions that build strings. */
function format(pattern: string, ...args: unknown[]): string {
  return pattern.replace(/\{(\d+)\}/g, (_, index: string) => String(args[Number(index)]));
}

const startsWith = (text: string, start: string): boolean => text.startsWith(start);

/**
 * Evaluate one workflow expression, with or without its `${{ }}`, against
 * `context`. Not a general GitHub interpreter: the workflows deliberately keep
 * their expressions JS-compatible, so this only rewrites hyphenated input
 * names (`inputs.linux-only`) into bracket lookups and supplies `format` and `startsWith`.
 */
export function evaluate(value: unknown, context: Table): unknown {
  if (typeof value !== "string") return value;
  const expression = value
    .replace(/^\$\{\{\s*|\s*\}\}$/g, "")
    .replace(/\binputs\.(\w+(?:-\w+)+)/g, 'inputs["$1"]');
  const result: unknown = runInNewContext(expression, { format, startsWith, ...context });
  return result;
}

/** A workflow's or job's concurrency group with every `${{ }}` evaluated. */
export function concurrencyGroup(owner: Table, context: Table): string {
  const group = str(table(owner["concurrency"])["group"]) ?? "";
  return group.replace(/\$\{\{([\s\S]*?)\}\}/g, (_, body: string) =>
    String(evaluate(body, context)),
  );
}

export function events(document: Table): Table {
  const on = document["on"];
  if (typeof on === "string") return { [on]: {} };
  if (Array.isArray(on)) return Object.fromEntries(on.map((event) => [String(event), {}]));
  return table(on);
}

export function asStrings(value: unknown): string[] {
  return typeof value === "string" ? [value] : strings(value);
}

/** A job once for each `part` that its matrix names, or as it is. */
export function matrixParts(lane: Table): Table[] {
  const rows = list(table(table(lane["strategy"])["matrix"])["include"]).map(table);
  const parts = rows.map((row) => str(row["part"])).filter((part) => part !== undefined);
  if (parts.length === 0) return [lane];
  return parts.map((part) => {
    const text = JSON.stringify(lane).replaceAll("${{ matrix.part }}", part);
    return table(JSON.parse(text) as unknown);
  });
}
