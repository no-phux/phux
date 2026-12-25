// Test-only recipe parity; deliberately not a general shell interpreter.
import { posix } from "node:path";
import { capture } from "../lib/process.ts";
import { repoPath } from "../lib/repo.ts";
import { list, str, table, type Table } from "../lib/value.ts";
import { action, run, steps, uses } from "../policy/workflows.ts";

export type Script = { script: string; cwd: string };

/** Keep each run step's directory, including steps inside local actions. */
export function executed(lane: Table, readAction: typeof action = action): Script[] {
  const cwd = str(table(table(lane["defaults"])["run"])["working-directory"]) ?? ".";
  return steps(lane).flatMap((step) => {
    const local = /^\.\/\.github\/actions\/([^/@]+)$/.exec(uses(step))?.[1];
    const commands = local === undefined ? [step] : steps(readAction(local));
    // Composite run steps do not inherit the caller's defaults.run.
    const fallback = local === undefined ? cwd : ".";
    return commands.map((command) => ({
      script: run(command),
      cwd: str(command["working-directory"]) ?? fallback,
    }));
  });
}

function literalDirectory(directory: string): boolean {
  return /^[\w.-]+(?:\/[\w.-]+)*\/?$/.test(directory) && !directory.split("/").includes("..");
}

/** Only the known Bash prologue and whole-line comments are non-commands. */
function scriptBody(script: string): string[] {
  const lines = script
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "" && (!line.startsWith("#") || line.startsWith("#!")));
  if (lines[0] === "#!/usr/bin/env bash") lines.shift();
  if (lines[0] === "set -euo pipefail") lines.shift();
  return lines;
}

function unsupportedCommand(line: string): boolean {
  return /[$`\\;&|<>]|^(?:cd|set)\b|^#!/.test(line);
}

/** A literal leading cd is sufficient for rune-check; other shell forms refuse. */
function leadingDirectory(lines: string[], cwd: string): string | undefined {
  const first = lines[0] ?? "";
  if (!first.startsWith("cd ")) return cwd;
  const directory = first.slice(3);
  if (!literalDirectory(directory)) return undefined;
  lines.shift();
  return posix.join(cwd, directory);
}

function inlineScript(script: string, cwd: string): Script | undefined {
  if (!literalDirectory(cwd)) return undefined;
  const lines = scriptBody(script);
  const directory = leadingDirectory(lines, cwd);
  if (directory === undefined || lines.some(unsupportedCommand)) return undefined;
  if (lines.length === 0) return undefined;
  return { script: lines.join("\n"), cwd: posix.join(directory, ".") };
}

export function runsRecipe(
  argv: readonly string[],
  body: readonly string[],
  scripts: readonly Script[],
): boolean {
  const commands = scripts.map(({ script }) => script).join("\n");
  // Preserve direct just invocations and the existing one-line recipe path.
  if (commands.includes(`just ${argv.join(" ")}`)) return true;
  if (argv.length !== 1) return false;
  if (body.length === 1) return commands.includes(body.join("\n"));
  const expected = inlineScript(body.join("\n"), ".");
  if (expected === undefined) return false;
  return scripts.some(({ script, cwd }) => Bun.deepEquals(inlineScript(script, cwd), expected));
}

/** Recipe name to its body lines, from just's own parser. */
export const RECIPES: Record<string, string[]> = Object.fromEntries(
  Object.entries(
    table(
      table(
        JSON.parse(capture(["just", "--dump", "--dump-format", "json"], { cwd: repoPath(".") })),
      )["recipes"],
    ),
  ).map(([name, recipe]) => [
    name,
    list(table(recipe)["body"]).map((line) => list(line).map(String).join("")),
  ]),
);
