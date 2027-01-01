// What would happen today if phux in Blood took the place of the Rust one: phux's own end-to-end tests with it as all of
// phux, and the count of them, which may only rise.
import { existsSync, writeFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { capture } from "../lib/process.ts";
import { judgeAnswers } from "./answers.ts";
import { bothWays } from "./both-ways.ts";
import {
  edge,
  EVERY,
  excused,
  forget,
  hasBrowser,
  lacking,
  OURS,
  partition,
  readCliList,
  type Shard,
} from "./judge.ts";
import { byWhat, missing, noted, reasons, withoutPhux, worth, type Help } from "./rust-help.ts";
import { filterset, runTests } from "./suites.ts";

/** What one part of a run came to, or all of it. Tests are `binary::module::test`. */
export interface Count {
  /** As `2/3`. */
  readonly parts: readonly string[];
  /** Each test that passed, with what it has of Rust on purpose. */
  readonly green: Readonly<Record<string, readonly string[]>>;
  /** Of these, the ones that run no phux. */
  readonly idle: readonly string[];
  /** Of these, the ones after which a program was still there. */
  readonly left: readonly string[];
  /** Each of the others, with why. */
  readonly red: Readonly<Record<string, readonly string[]>>;
  /** What passed in this run or in one of an earlier commit. */
  readonly ever: readonly string[];
}

function plain(tests: readonly string[], what: Help): Record<string, readonly string[]> {
  return Object.fromEntries(
    tests.toSorted().map((test) => [test, [...(what.get(test) ?? [])].toSorted()]),
  );
}

export interface How {
  readonly shard?: Shard | undefined;
  /** Where to write the count. Then a red test is no error here: `switch-count` says whether it is one. */
  readonly count?: string | undefined;
}

/**
 * They are about a development build: that it leaves the files of a release alone, and may be told which computer it is
 * on. A release's own edge, taken out of it, has to be PHUX_TEST_EDGE, away from `target`, where an edge takes itself for
 * a development build.
 */
const DEVELOPERS = [
  "fleet::production_state_guard::a_code_registration_is_refused_before_its_ticket_is_spent",
  "fleet::production_state_guard::an_inherited_production_token_store_is_refused",
  "fleet::production_state_guard::relay_enrollment_into_production_is_refused_and_a_sandbox_is_not",
  "server::shared_home::each_computer_keeps_its_own",
];

/** These stop a takeover at each of its steps, which only a development build can be told to do. */
const STOPPED = "(binary(=server) & test(/^takes_over::/))";

/** Whether packaging wrote into `phux` that it is a release, which it then is wherever it lies. */
function isRelease(phux: string): boolean {
  const env = { ...process.env, PHUX_PROBE_BUILD_KIND: "1" };
  return capture([phux, "--version"], { env }).trim() === "release";
}

/**
 * Run the tests that `filter` selects with `phux` as all of phux: command line and server, and no Rust one where a
 * test or the server could reach it. The red ones run once more with Rust's help, which says what they asked it for.
 */
export async function judgeSwitch(phux: string, filter: string, { shard, count }: How = {}) {
  const beside = edge();
  for (const one of [phux, beside]) if (!existsSync(one)) throw new Failure(`there is no ${one}`);
  const { rust, alone: known } = readCliList();
  const may = excused(known, hasBrowser(process.env), lacking(process.env));
  const both = bothWays(phux);
  const own = {
    PHUX_TEST_CLI: phux,
    PHUX_TEST_SERVER: phux,
    PHUX_TEST_EDGE: beside,
    ...both.env,
  };
  const left = new Set<string>();
  const release = isRelease(phux);
  if (release)
    console.log(["left out, as this is a release:", ...DEVELOPERS, STOPPED].join("\n  "));
  const chosen = release ? `(${filter}) & not (${filterset(DEVELOPERS)} + ${STOPPED})` : filter;
  const run = (choose: readonly string[], add: Record<string, string>, stayed?: Set<string>) =>
    noted((asked) =>
      runTests(
        ["--tests"],
        ["--profile", "judge", ...choose],
        { ...own, PHUX_TEST_ASKED: asked, ...add },
        stayed,
      ),
    );
  forget();
  try {
    const alone = { PHUX_TEST_NO_RUST: "1", PATH: withoutPhux(process.env["PATH"] ?? "") };
    const [all, has] = await run([...partition(shard), "-E", `${OURS} & (${chosen})`], alone, left);
    const green = [...all].flatMap(([test, ok]) => (ok ? [test] : []));
    const red = [...all].flatMap(([test, ok]) => (ok ? [] : [test])).toSorted();
    const stayed = green.filter((test) => left.has(test)).toSorted();
    console.log(["", ...worth(all, has, ""), ...leftBehind(stayed)].join("\n"));
    let why: Help = new Map();
    if (red.length > 0) {
      const again = await run(["-E", `${OURS} & (${filterset(red)})`], {
        PHUX_TEST_CLI_LACKS: rust.join(","),
      });
      const mended = red.filter((test) => again[0].get(test) === true).length;
      console.log(
        `\n${red.length} of ${all.size} red, and ${mended} of these pass with Rust's help`,
      );
      why = reasons(red, again[1], known, again[0]);
      console.log(missing(red, why).join("\n"));
    }
    const idle = green.filter((test) => !has.has(test)).toSorted();
    const empty = hollow(idle);
    if (empty.length > 0) console.log(`\n${HOLLOW}:\n  ${empty.join("\n  ")}`);
    if (count !== undefined) {
      const said: Count = {
        parts: [shard === undefined ? "1/1" : `${shard.at}/${shard.of}`],
        green: plain(green, has),
        idle,
        left: stayed,
        red: plain(red, why),
        ever: green.toSorted(),
      };
      writeFileSync(count, JSON.stringify(said));
    }
    const off = unlike(may, all, filter === EVERY && shard === undefined);
    console.log(offLines(off).join("\n"));
    const code = count !== undefined || (isAsListed(off) && empty.length === 0) ? 0 : 1;
    if (filter !== EVERY || (shard?.at ?? 1) !== 1) return code;
    console.log("\nwhat the tools of `phux mcp` answer, against their schemas:");
    return Math.max(code, await judgeAnswers(phux, phux));
  } finally {
    both.forget();
    forget();
  }
}

/** What other tests run as a program: by themselves these do nothing. */
const FOR_ANOTHER = ["server::terminal_browser::a_program_in_a_block", "server::talks::the_agent"];

/** The tests of the server that passed and ran no phux: they lacked something, and returned at once. */
const hollow = (idle: readonly string[]): readonly string[] =>
  idle.filter((test) => test.startsWith("server::") && !FOR_ANOTHER.includes(test));

const HOLLOW = "Not run: they passed without a phux, so they lacked something";

function leftBehind(tests: readonly string[]): readonly string[] {
  if (tests.length === 0) return [];
  return [
    `\n${tests.length} green, and left a program behind:`,
    ...tests.map((test) => `  ${test}`),
  ];
}

/** Where a run and the list of what may be red differ. */
interface Unlike {
  readonly red: readonly string[];
  readonly passes: readonly string[];
  readonly gone: readonly string[];
}

/** `all` says of each test that ran whether it passed. `whole` if each test was to run. */
export function unlike(
  may: ReadonlyMap<string, string>,
  all: ReadonlyMap<string, boolean>,
  whole: boolean,
): Unlike {
  const listed = [...may.keys()];
  return {
    red: [...all].flatMap(([test, ok]) => (ok || may.has(test) ? [] : [test])).toSorted(),
    // What lacks something here may still pass.
    passes: listed.filter((test) => all.get(test) === true && !isOfHere(may, test)),
    gone: whole ? listed.filter((test) => !all.has(test)) : [],
  };
}

const isOfHere = (may: ReadonlyMap<string, string>, test: string): boolean =>
  may.get(test)?.startsWith("here:") === true;

const isAsListed = ({ red, passes, gone }: Unlike): boolean =>
  red.length + passes.length + gone.length === 0;

const OFF = {
  red: "Red, and not in the list",
  passes: "Green, and in the list of those that are red: take it out",
  gone: "In the list of those that are red, and did not run",
} as const;

function offLines(off: Unlike): readonly string[] {
  return (["red", "passes", "gone"] as const).flatMap((key) =>
    off[key].length === 0 ? [] : [`\n${OFF[key]}:`, ...off[key].map((test) => `  ${test}`)],
  );
}

/** What only these still ask for may be red when phux changes over: nothing of them is in phux itself. */
const MISSIONS: ReadonlySet<string> = new Set(["asks for mission auto", "asks for mission board"]);

/** The parts of one run together, with what was green before. */
export function added(parts: readonly Count[], before: Iterable<string>): Count {
  const green = Object.assign({}, ...parts.map((part) => part.green)) as Count["green"];
  const red = Object.assign({}, ...parts.map((part) => part.red)) as Count["red"];
  const ever = new Set([
    ...Object.keys(green),
    ...[...before].filter((test) => Object.hasOwn(red, test)),
  ]);
  return {
    parts: parts.flatMap((part) => part.parts).toSorted(),
    green,
    idle: parts.flatMap((part) => part.idle),
    left: parts.flatMap((part) => part.left).toSorted(),
    red,
    ever: [...ever].toSorted(),
  };
}

/** The parts of the run that gave no count. */
export function absent({ parts }: Count): readonly string[] {
  const of = Number(parts[0]?.split("/")[1] ?? 1);
  return Array.from({ length: of }, (_, n) => `${n + 1}/${of}`).filter((p) => !parts.includes(p));
}

/**
 * What to say, in Markdown, and the exit status: nothing that was green once may be red, and what is red has to be just
 * what `may` names. Without `before` it is for good, and nothing but missions may be.
 */
export function countVerdict(
  all: Count,
  before: ReadonlySet<string> | undefined,
  may: ReadonlyMap<string, string>,
): { readonly lines: readonly string[]; readonly code: number } {
  const [green, red] = [Object.keys(all.green), Object.keys(all.red)];
  const has: Help = new Map(Object.entries(all.green).map(([test, what]) => [test, new Set(what)]));
  const why: Help = new Map(Object.entries(all.red).map(([test, what]) => [test, new Set(what)]));
  const helped = green.filter((test) => (has.get(test)?.size ?? 0) > 0);
  const missions = red.filter((test) => [...(why.get(test) ?? [])].every((w) => MISSIONS.has(w)));
  const lost = [...(before ?? [])].filter((test) => Object.hasOwn(all.red, test));
  const gone = [...(before ?? [])].filter(
    (t) => !Object.hasOwn(all.green, t) && !Object.hasOwn(all.red, t),
  );
  const lacks = absent(all);
  const ran = [...green.map((t) => [t, true] as const), ...red.map((t) => [t, false] as const)];
  // A part without its count is named already.
  const off = unlike(may, new Map(ran), lacks.length === 0);
  const names = (title: string, tests: readonly string[]): readonly string[] =>
    tests.length === 0
      ? []
      : ["", `**${title}: ${tests.length}**`, "", ...tests.map((test) => `- \`${test}\``)];
  const groups = (title: string, tests: readonly string[], what: Help): readonly string[] =>
    tests.length === 0
      ? []
      : [
          "",
          `<details><summary>${title}</summary>`,
          ...byWhat(tests, what).flatMap(([name, some]) => names(name, some)),
          "",
          "</details>",
        ];
  const lines = [
    "### phux in Blood as all of phux",
    "",
    "| | tests |",
    "| --- | ---: |",
    `| green, Blood alone | **${green.length - helped.length}** |`,
    `| green, with Rust or an old phux in the test on purpose | ${helped.length} |`,
    `| green together | ${green.length} of ${green.length + red.length} |`,
    `| red | ${red.length} |`,
    `| red, and only missions are missing | ${missions.length} |`,
    "",
    `Of the green ones ${all.idle.length} run no phux at all, and ${all.left.length} left a program behind.${before === undefined ? "" : ` ${before.size} were green before.`}`,
    ...(lacks.length > 0 ? ["", `**No count came from ${lacks.join(", ")}.**`] : []),
    ...names(OFF.red, off.red),
    ...names(OFF.passes, off.passes),
    ...names(OFF.gone, off.gone),
    ...names("Was green once and is red now", lost),
    ...names("Was green once and did not run", gone),
    ...names(HOLLOW, hollow(all.idle)),
    ...names("Green, and left a program behind", all.left),
    ...groups("What the green ones have of Rust", helped, has),
    ...groups("What the red ones ask for", red, why),
  ];
  const wrong = before === undefined ? red.length - missions.length : lost.length;
  const ok = wrong + lacks.length + hollow(all.idle).length === 0 && isAsListed(off);
  return { lines, code: ok ? 0 : 1 };
}
