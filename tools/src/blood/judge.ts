// phux's own end-to-end tests, against another server than the one in crates/phux-server.
import { existsSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { Failure, UsageError } from "../lib/command.ts";
import { repoPath, ROOT } from "../lib/repo.ts";
import { str, strings, table } from "../lib/value.ts";
import { judgeAnswers } from "./answers.ts";
import { bothWays } from "./both-ways.ts";
import { missing, noted, withoutPhux, worth } from "./rust-help.ts";
import { filterset, runTests } from "./suites.ts";

const LIST = "tools/src/blood/server-judge.toml";
/** One file would be too long for one list. */
const LISTS = [
  LIST,
  "tools/src/blood/server-judge-agents.toml",
  "tools/src/blood/server-judge-plugins.toml",
  "tools/src/blood/server-judge-edge.toml",
];
/** Only whoever names a browser can run these. */
const BROWSER_LIST = "tools/src/blood/server-judge-browser.toml";

function named(list: string): readonly string[] {
  return strings(table(Bun.TOML.parse(readFileSync(repoPath(list), "utf8")))["judges"]);
}

/** The tests that have to pass, as `binary::module::test`, where there is a browser or not. */
export function readJudges(hasBrowser = true): readonly string[] {
  return [...LISTS, ...(hasBrowser ? [BROWSER_LIST] : [])].flatMap(named).toSorted();
}

/** Whether the tests that need a browser count. In CI they always do, or nobody would see that they no longer run. */
export function hasBrowser(env: Readonly<Record<string, string | undefined>>): boolean {
  const is = (name: string): boolean => (env[name] ?? "") !== "";
  if (!is("CHROME") && is("CI"))
    throw new Failure(`name a browser with CHROME: in CI those in ${BROWSER_LIST} have to run`);
  return is("CHROME");
}

/** What a few tests need beside a browser, as `cli-judge.toml` names it, and how those tests begin. */
const NEEDS = {
  ffmpeg: "server::page::film::",
  "Claude Code": "server::talks::claude::",
} as const;
export type Need = keyof typeof NEEDS;

/** What of it is not here. In CI there is always ffmpeg, and one job has Claude Code. */
export function lacking(env: Readonly<Record<string, string | undefined>>): readonly Need[] {
  const is = (name: string): boolean => (env[name] ?? "") !== "";
  const out: Need[] = [];
  if (!is("CI") && Bun.which("ffmpeg") === null) out.push("ffmpeg");
  if (!is("CLAUDE")) out.push("Claude Code");
  return out;
}

/** One of several parts of a run, side by side on other computers. */
export interface Shard {
  readonly at: number;
  readonly of: number;
}

/** `2/3` is the second of three. */
export function parseShard(text: string): Shard {
  const [, at = 0, of = 0] = (/^(\d{1,2})\/(\d{1,2})$/.exec(text) ?? []).map(Number);
  if (at < 1 || at > of) throw new UsageError(`--shard is M/N, and not ${text}`);
  return { at, of };
}

/** What of TESTS is for SHARD. Every test is in just one of them, so each answers for all of its own. */
export function shareOf(tests: readonly string[], shard: Shard | undefined): readonly string[] {
  return shard === undefined ? tests : tests.filter((_, n) => n % shard.of === shard.at - 1);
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
    lines.push(`\nnot listed yet: add to ${[...LISTS, BROWSER_LIST].join(" or ")}`);
    lines.push(...fresh.map((test) => `  "${test}",`));
  }
  if (broken.length > 0) lines.push("\nlisted, and did not pass:", ...broken.map((t) => `  ${t}`));
  return { lines, code: broken.length > 0 ? 1 : 0 };
}

/** So much longer the store takes for each change with `--late`: whoever counts on a quick disk is found. */
const LATE_MS = "300";
/** Left out then: it has ten thousand changes, one after another, which would take most of an hour. */
const TOO_MANY = "server::terminal_browser::a_block_that_asked_for_too_much_splits_nothing_either";

/** An archive has the tests of other packages too. */
const OURS = "package(phux) & kind(test)";

export interface How {
  readonly late?: boolean;
  /** Of the listed ones alone. */
  readonly shard?: Shard | undefined;
}

/** Run the tests that `what` selects against `server`. Listed ones that fail are an error. */
export async function judge(
  server: string,
  what: string,
  { late = false, shard }: How = {},
): Promise<number> {
  if (!existsSync(server)) throw new Failure(`there is no ${server}`);
  const browser = hasBrowser(process.env);
  const lacks = lacking(process.env);
  const judges = readJudges(browser).filter(
    (test) => !lacks.some((need) => test.startsWith(NEEDS[need])) && (!late || test !== TOO_MANY),
  );
  const listed = shareOf(judges, shard);
  if (what === "listed" && listed.length === 0) throw new Failure(`${LIST} names no test`);
  const filter = `${OURS} & (${what === "listed" ? filterset(listed) : what})`;
  if (!browser) console.log(`left out: ${named(BROWSER_LIST).length} that need a browser`);
  for (const need of lacks) console.log(`left out: ${NEEDS[need]}, which needs ${need}`);
  forget();
  const both = bothWays(server);
  try {
    const profile = late ? "judge-late" : "judge";
    const [all, help] = await noted((asked) =>
      runTests(["--tests"], ["--profile", profile, "-E", filter], {
        ...both.env,
        PHUX_TEST_SERVER: server,
        PHUX_TEST_ASKED: asked,
        PHUX_TEST_CLI_LACKS: readCliList().rust.join(","),
        ...(late ? { PHUX_TEST_STORE_WAIT_MS: LATE_MS } : {}),
      }),
    );
    const fresh = [...all].flatMap(([test, ok]) => (ok && !listed.includes(test) ? [test] : []));
    const idle = new Set<string>();
    if (fresh.length > 0) {
      const same = await runTests(
        ["--tests"],
        ["--profile", "judge", "-E", `${OURS} & (${filterset(fresh)})`],
        {
          PHUX_TEST_SERVER: nothing(),
        },
      );
      for (const [test, ok] of same) if (ok) idle.add(test);
    }
    // With a filter of one's own, a listed test that was not selected is no failure.
    const ran = (test: string): boolean => what === "listed" || what === "all()" || all.has(test);
    const { lines, code } = verdict(listed, all, idle, ran);
    console.log([...lines, "", ...worth(all, help, " beside the command line")].join("\n"));
    return code;
  } finally {
    both.forget();
    forget();
  }
}

const CLI_LIST = "tools/src/blood/cli-judge.toml";

export interface CliList {
  /** What goes to the Rust command line. */
  readonly rust: readonly string[];
  /** Each test that does not pass yet, as `binary::module::test`, and why. */
  readonly fails: ReadonlyMap<string, string>;
}

export function readCliList(): CliList {
  const document = table(Bun.TOML.parse(readFileSync(repoPath(CLI_LIST), "utf8")));
  const causes = Object.entries(table(document["fails"]));
  return {
    rust: strings(document["rust"]),
    fails: new Map(causes.map(([test, cause]) => [test, str(cause) ?? ""])),
  };
}

/**
 * The tests that may fail here. Where there is a browser there is a screen too, and what needs no more than what is
 * there has to pass.
 */
export function excused(
  fails: ReadonlyMap<string, string>,
  browser: boolean,
  lacks: readonly Need[],
): ReadonlyMap<string, string> {
  const isThere = (cause: string): boolean =>
    browser &&
    (/^here: needs a (browser|screen)\b/.test(cause) ||
      Object.keys(NEEDS).some(
        (need) => cause === `here: needs ${need}` && !lacks.some((one) => one === need),
      ));
  return new Map([...fails].filter(([, cause]) => !isThere(cause)));
}

/** What to say, and the exit status: every test has to pass but those that the list names. */
export function cliVerdict(
  fails: ReadonlyMap<string, string>,
  all: ReadonlyMap<string, boolean>,
): { readonly lines: readonly string[]; readonly code: number } {
  const failed = [...all].flatMap(([test, ok]) => (ok ? [] : [test])).toSorted();
  const broken = failed.filter((test) => !fails.has(test));
  const fixed = [...fails.keys()].filter((test) => all.get(test) === true);
  const lines = [`${all.size - failed.length} of ${all.size} passed`];
  const unseen = failed.filter((test) => fails.get(test)?.startsWith("here:") === true);
  if (unseen.length > 0)
    lines.push(
      `${unseen.length} that did not pass lack something on this computer: see them pass in CI`,
    );
  if (fixed.length > 0)
    lines.push(`\npass now: take them out of ${CLI_LIST}`, ...fixed.map((t) => `  ${t}`));
  if (broken.length > 0) lines.push("\ndid not pass:", ...broken.map((t) => `  ${t}`));
  return { lines, code: broken.length > 0 ? 1 : 0 };
}

/** The filter that leaves out nothing. */
export const EVERY = "all()";

/** What cargo built. */
const built = (name: string): string =>
  join(process.env["CARGO_TARGET_DIR"] ?? join(ROOT, "target"), "debug", name);

/** What `cli` reaches other computers with. */
const edge = (): string => process.env["PHUX_TEST_EDGE"] ?? built("phux-edge");

/** Run the tests that `filter` selects with `cli` wherever they run `phux`, and the Rust server. */
export async function judgeCli(cli: string, filter: string, shard?: Shard): Promise<number> {
  const beside = edge();
  for (const one of [cli, beside]) if (!existsSync(one)) throw new Failure(`there is no ${one}`);
  const { rust, fails } = readCliList();
  const may = excused(fails, hasBrowser(process.env), lacking(process.env));
  const part = shard === undefined ? [] : ["--partition", `slice:${shard.at}/${shard.of}`];
  forget();
  try {
    const [all, help] = await noted((asked) =>
      runTests(["--tests"], ["--profile", "judge", ...part, "-E", `${OURS} & (${filter})`], {
        PHUX_TEST_CLI: cli,
        PHUX_TEST_EDGE: beside,
        PHUX_TEST_CLI_LACKS: rust.join(","),
        PHUX_TEST_ASKED: asked,
      }),
    );
    const { lines, code } = cliVerdict(may, all);
    console.log([...lines, "", ...worth(all, help, " beside the server")].join("\n"));
    if (filter !== EVERY) return code;
    console.log("\nwhat the tools of `phux mcp` answer, against their schemas:");
    const wrong = await judgeAnswers(cli, process.env["PHUX_TEST_SERVER"] ?? built("phux"));
    return Math.max(code, wrong);
  } finally {
    forget();
  }
}

/**
 * Run the tests that `filter` selects with `phux` as all of phux: command line and server, and no Rust one where a
 * test or the server could reach it. The red ones run once more with Rust's help, which says what they asked it for.
 */
export async function judgeSwitch(phux: string, filter: string, shard?: Shard): Promise<number> {
  const beside = edge();
  for (const one of [phux, beside]) if (!existsSync(one)) throw new Failure(`there is no ${one}`);
  const { rust, fails } = readCliList();
  const here = excused(fails, hasBrowser(process.env), lacking(process.env));
  const part = shard === undefined ? [] : ["--partition", `slice:${shard.at}/${shard.of}`];
  const own = { PHUX_TEST_CLI: phux, PHUX_TEST_SERVER: phux, PHUX_TEST_EDGE: beside };
  const run = (asked: string, choose: readonly string[], add: Record<string, string>) =>
    runTests(["--tests"], ["--profile", "judge", ...choose], {
      ...own,
      PHUX_TEST_ASKED: asked,
      ...add,
    });
  forget();
  try {
    const [all, has] = await noted((asked) =>
      run(asked, [...part, "-E", `${OURS} & (${filter})`], {
        PHUX_TEST_NO_RUST: "1",
        PATH: withoutPhux(process.env["PATH"] ?? ""),
      }),
    );
    const red = [...all].flatMap(([test, ok]) => (ok ? [] : [test])).toSorted();
    console.log(["", ...worth(all, has, "")].join("\n"));
    if (red.length === 0) return 0;
    const [again, help] = await noted((asked) =>
      run(asked, ["-E", `${OURS} & (${filterset(red)})`], { PHUX_TEST_CLI_LACKS: rust.join(",") }),
    );
    const mended = red.filter((test) => again.get(test) === true).length;
    console.log(`\n${red.length} of ${all.size} red, and ${mended} of these pass with Rust's help`);
    console.log(missing(red, help, fails, again).join("\n"));
    return red.every((test) => here.get(test)?.startsWith("here:") === true) ? 0 : 1;
  } finally {
    forget();
  }
}
