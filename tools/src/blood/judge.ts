// phux's own end-to-end tests, against another server than the one in crates/phux-server.
import { existsSync, readFileSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { Failure } from "../lib/command.ts";
import { repoPath, ROOT } from "../lib/repo.ts";
import { strings, table } from "../lib/value.ts";
import { filterset, runTests } from "./suites.ts";

const LIST = "tools/src/blood/server-judge.toml";
/** One file would be too long for one list. */
const LISTS = [
  LIST,
  "tools/src/blood/server-judge-agents.toml",
  "tools/src/blood/server-judge-edge.toml",
];

/** The tests that have to pass, as `binary::module::test`. */
export function readJudges(): readonly string[] {
  return LISTS.flatMap((list) =>
    strings(table(Bun.TOML.parse(readFileSync(repoPath(list), "utf8")))["judges"]),
  ).toSorted();
}

/** A server that is none: whatever passes with it says nothing about a server. */
function nothing(): string {
  const found = Bun.which("false");
  if (found === null) throw new Failure("there is no `false` here");
  return found;
}

/** The `phux`es that the tests put beside a server, each as large as the one that cargo built. */
function forget(): void {
  const target = process.env["CARGO_TARGET_DIR"] ?? join(ROOT, "target");
  rmSync(join(target, "debug/judged"), { recursive: true, force: true });
}

/** What is wrong with a run of everything, in which each test that comes in from outside would fail. */
export function lacksEdge(server: string, what: string): string | undefined {
  const edge = join(dirname(server), "phux-edge");
  if ((what !== "listed" && what !== "all()") || existsSync(edge)) return undefined;
  return `there is no ${edge}: nobody gets in from outside. Put it there (cargo build -p phux-edge), or select tests`;
}

/** What to say, and the exit status. `all` is every outcome, `idle` what passes without a server too. */
export function verdict(
  listed: readonly string[],
  all: ReadonlyMap<string, boolean>,
  idle: ReadonlySet<string>,
  ran: (test: string) => boolean,
): { readonly lines: readonly string[]; readonly code: number } {
  const passed = [...all].flatMap(([test, ok]) => (ok && !idle.has(test) ? [test] : []));
  const broken = listed.filter((test) => ran(test) && all.get(test) !== true);
  const fresh = passed.filter((test) => !listed.includes(test)).toSorted();
  const lines = passed.toSorted().map((test) => `pass ${test}`);
  lines.push(`\n${passed.length} of ${all.size} passed, and ${idle.size} more need no server`);
  if (fresh.length > 0) {
    lines.push(`\nnot listed yet: add to ${LISTS.join(" or ")}`);
    lines.push(...fresh.map((test) => `  "${test}",`));
  }
  if (broken.length > 0) lines.push("\nlisted, and did not pass:", ...broken.map((t) => `  ${t}`));
  return { lines, code: broken.length > 0 ? 1 : 0 };
}

/** Run the tests that `what` selects against `server`. Listed ones that fail are an error. */
export async function judge(server: string, what: string): Promise<number> {
  if (!existsSync(server)) throw new Failure(`there is no ${server}`);
  const lacks = lacksEdge(server, what);
  if (lacks !== undefined) throw new Failure(lacks);
  const listed = readJudges();
  if (what === "listed" && listed.length === 0) throw new Failure(`${LIST} names no test`);
  const filter = what === "listed" ? filterset(listed) : `kind(test) & (${what})`;
  forget();
  try {
    const all = await runTests(["--tests"], ["--profile", "judge", "-E", filter], {
      PHUX_TEST_SERVER: server,
    });
    const fresh = [...all].flatMap(([test, ok]) => (ok && !listed.includes(test) ? [test] : []));
    const idle = new Set<string>();
    if (fresh.length > 0) {
      const same = await runTests(["--tests"], ["--profile", "judge", "-E", filterset(fresh)], {
        PHUX_TEST_SERVER: nothing(),
      });
      for (const [test, ok] of same) if (ok) idle.add(test);
    }
    // With a filter of one's own, a listed test that was not selected is no failure.
    const ran = (test: string): boolean => what === "listed" || what === "all()" || all.has(test);
    const { lines, code } = verdict(listed, all, idle, ran);
    console.log(lines.join("\n"));
    return code;
  } finally {
    forget();
  }
}
