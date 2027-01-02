// Every phux command that an integration or a plugin runs, or tells somebody
// to run, is one that phux has: they are no Rust, so no compiler says so.
import { expect, test } from "bun:test";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

const read = (path: string) => readFileSync(repoPath(path), "utf8");

/** What the reference says and what only programs run; not what only 1.x had. */
const COMMANDS = new Set([
  ...[...read("docs/reference/cli.md").matchAll(/^## `phux ([^`]+)`$/gm)].map((at) => at[1]),
  ...[...read("crates/phux/src/tests/aliases.rs").matchAll(/^ +"phux ([a-z -]+)",$/gm)].map(
    (at) => at[1],
  ),
  // Only the Blood program has it, and the reference is still written by the Rust one.
  "theme off",
]);
const GROUPS = new Set([...COMMANDS].map((command) => command?.replace(/ ?[^ ]+$/, "")));

/** The command that `words` begin with and that phux does not have. */
function missing(words: readonly string[]): string | undefined {
  let command = "";
  for (const word of words) {
    if (!GROUPS.has(command) || !/^[a-z][a-z-]*$/.test(word)) return undefined;
    command = `${command} ${word}`.trim();
    if (!COMMANDS.has(command)) return command;
  }
  return undefined;
}

/** A command line of a shell script. */
const LINE = /(?:"\$\{?phux\}?"|\brun_phux|\bexec phux) ([a-z][a-z -]*)/g;
/** A command in the words for a person. A template of TypeScript has a `$`. */
const NAMED = /`phux ([a-z][a-z -]*)[^`$\n]*`/g;
/** The words that a list of arguments begins with. */
const LIST = /[[{]\s*((?:"[a-z-]+"\s*,?\s*)+)/g;

function commandsIn(text: string): string[][] {
  const lines = [...text.matchAll(LINE), ...text.matchAll(NAMED)].map((at) =>
    (at[1] ?? "").trim().split(/ +/),
  );
  const lists = [...text.matchAll(LIST)].map((at) => (at[1] ?? "").match(/[a-z-]+/g) ?? []);
  // A list can be of anything: it is a command when it begins with a group.
  return [...lines, ...lists.filter(([first]) => GROUPS.has(first))];
}

test("the plugins call only commands that phux has", () => {
  const files = execFileSync("git", ["ls-files", "integrations", "plugins"], {
    cwd: repoPath("."),
    encoding: "utf8",
  })
    .split("\n")
    .filter((path) => /\.([cm]?[jt]sx?|sh|lua|rs|toml|json)$/.test(path));
  const wrong = files.flatMap((path) =>
    commandsIn(read(path)).flatMap((words) => {
      const command = missing(words);
      return command === undefined ? [] : [`${path}: phux ${command}`];
    }),
  );
  expect(wrong).toEqual([]);
});

test("a command that only 1.x had is found in each of the forms", () => {
  for (const text of [
    'command(settings, ["agent", "respond-question"], rest)',
    'run_phux agent respond-question "$target"',
    "Run `phux agent respond-question` in a pane.",
  ]) {
    expect(commandsIn(text).map(missing)).toEqual(["agent respond-question"]);
  }
});
