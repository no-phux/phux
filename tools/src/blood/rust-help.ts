// What the judges have of Rust: which test had the Rust phux do what, and a run in which there is none.
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { Failure } from "../lib/command.ts";
import { repoPath } from "../lib/repo.ts";

/** What each test had of Rust, by `binary::module::test`. One that only ran `phux` has nothing. */
export type Help = ReadonlyMap<string, ReadonlySet<string>>;

/** The note of a test that runs `phux` at all (crates/phux/tests/common/runner.rs). */
const RUNS = "phux";

/** From the lines `WHAT<tab>TEST` that the tests and their programs left. */
export function readHelp(text: string): Help {
  const help = new Map<string, Set<string>>();
  for (const line of text.split("\n").filter(Boolean)) {
    const [what = "", test = ""] = line.split("\t");
    const has = help.get(test) ?? new Set<string>();
    if (what !== RUNS) has.add(what);
    help.set(test, has);
  }
  return help;
}

/** Each of `what` with its tests, the one with the most first. */
export function byWhat(
  tests: readonly string[],
  help: Help,
): readonly (readonly [string, readonly string[]])[] {
  const found = new Map<string, string[]>();
  for (const test of tests)
    for (const what of help.get(test) ?? []) found.set(what, [...(found.get(what) ?? []), test]);
  return [...found].toSorted(([a, x], [b, y]) => y.length - x.length || (a < b ? -1 : 1));
}

/** What the green tests are worth. `rust` is what all of them have from Rust anyway. */
export function worth(
  all: ReadonlyMap<string, boolean>,
  help: Help,
  rust: string,
): readonly string[] {
  const green = [...all].flatMap(([test, ok]) => (ok ? [test] : []));
  const helped = green.filter((test) => (help.get(test)?.size ?? 0) > 0);
  const none = green.filter((test) => !help.has(test)).length;
  return [
    `${green.length} green: ${green.length - helped.length} without Rust's help, ${helped.length} with it${rust}; ${none} run no phux at all`,
    ...byWhat(helped, help).map(([what, tests]) => `  ${what}: ${tests.length}`),
  ];
}

/** Why each test of a run without Rust is red: the commands that Rust would have done, or else its cause. */
export function reasons(
  red: readonly string[],
  help: Help,
  causes: ReadonlyMap<string, string>,
  again: ReadonlyMap<string, boolean>,
): Help {
  const cause = (test: string): string =>
    causes.get(test) ??
    (again.get(test) === true
      ? "passes beside Rust and asks it for nothing, so by chance or only without it"
      : "no cause is known");
  return new Map(
    red.map((test) => {
      const asks = [...(help.get(test) ?? [])].map((what) => `asks for ${what}`);
      return [test, new Set(asks.length > 0 ? asks : [cause(test)])];
    }),
  );
}

/** The red tests by why they are. */
export function missing(red: readonly string[], why: Help): readonly string[] {
  return byWhat(red, why).flatMap(([what, tests]) => [
    `\n${what}: ${tests.length}`,
    ...tests.toSorted().map((test) => `  ${test}`),
  ]);
}

/** `path` without the folders that have a phux. */
export function withoutPhux(path: string): string {
  const has = (dir: string): boolean =>
    ["phux", "phuxd", "phux-edge"].some((name) => existsSync(join(dir, name)));
  const left = path.split(delimiter).filter((dir) => !has(dir));
  // What a test gives a server of its own (crates/phux/tests/server/server.rs).
  for (const dir of ["/usr/bin", "/bin"])
    if (has(dir)) throw new Failure(`there is a phux in ${dir}, where the tests would find it`);
  return left.join(delimiter);
}

/** Run `run` with a file for the notes, and give what it gives and them. */
export async function noted<T>(run: (asked: string) => Promise<T>): Promise<readonly [T, Help]> {
  const folder = mkdtempSync(join(tmpdir(), "phux-judge-"));
  try {
    const asked = join(folder, "asked");
    const given = await run(asked);
    return [given, readHelp(existsSync(asked) ? readFileSync(asked, "utf8") : "")];
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** The commands that the program says itself that it lacks. */
export function lacksItself(): readonly string[] {
  const text = readFileSync(repoPath("blood/cli/verb/later.blood"), "utf8");
  const [, names = ""] = /NAMES: \[str; \d+\] = \[([^\]]*)\]/.exec(text) ?? [];
  return [...names.matchAll(/"([^"]+)"/g)].map(([, name = ""]) => name);
}
