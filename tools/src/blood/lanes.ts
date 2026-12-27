// Which jobs of blood.yml a change needs. What counts as a change is everything since the last commit
// that the workflow passed, on this branch or on BLOOD.
import { writeOutputs } from "../lib/actions.ts";
import { describe } from "../lib/command.ts";
import { ghLines } from "../lib/github.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { Classifier, type UnitMode } from "../routing/classify.ts";
import { proofs, without } from "./proof.ts";
import { diffPaths } from "../routing/detect.ts";
import { NATIVE_SETUP_PATHS } from "../routing/plan.ts";
import { matchesAny } from "../routing/routes.ts";

/** The engine is below everything, and these decide how it is built or tested. */
const ENGINE = [
  ".github/workflows/blood.yml",
  ".github/actions/{blood-engine,setup-rust-lane}/**",
  ".config/blood-toolchain.json",
  "blood/{ghostty,engine}/**",
  "tools/src/dev/blood.ts",
];
/** The Rust side of the engine's C calls. C passes structs differently on each processor. */
const CALLS = ["crates/phux-vt/**", "Cargo.lock", "rust-toolchain.toml", ".cargo/**"];
const CLIENT = [
  ".github/workflows/blood-client.yml",
  "blood/{client,dev,model}/**",
  "tools/src/blood/**",
  "tools/src/dev/blood-client.ts",
  "just/{blood,test}.just",
];
/** The desktop app has the client's state, links and wire in it. */
const DESKTOP = [
  ".github/{workflows/blood-desktop.yml,actions/{desk-libs,wgpu-native}/**}",
  ".config/wgpu-native.json",
  "blood/{desktop,client,dev}/**",
  "blood/lint-known.json",
  "tools/src/blood/{desk*,lint*,rig,lock}.ts",
];
/** Blood's window kit with our changes to it, which its own tests try on Linux. */
const WINDOWS = [
  ".config/blood-toolchain.json",
  ".github/workflows/desk-ui-linux.yml",
  "blood/desktop/patches/{*.patch,bindings.sh}",
];
/** What a new machine is set up with, and Neovim's plugin, which is tried there. */
const NATIVE = NATIVE_SETUP_PATHS.filter((path) => path !== ".github/workflows/ci.yml");
/** Values alone. The app has a copy of its own of them, and phux's tests try them. */
const COLOURS = ["crates/phux-design/{tokens,src/generated,tests}/**"];
/** What a push may hold and still have its app out before the whole list is over. The old app is in none of it. */
const APP_ONLY = ["blood/desktop/**", "clients/rune/**", "docs/**", "**/*.md", ...COLOURS];
/** How blood.yml names a run in which somebody chose the jobs. */
export const PARTIAL = "only ";
/** The programs and end-to-end tests that the terminal client is checked with, and nothing else. */
const CLIENT_TARGETS = "phux:automation_e2e:,phux:lifecycle_e2e:,phux:terminal_e2e:";

export interface Lanes {
  /** phux's tests on the engine, on arm64. */
  readonly pool: boolean;
  /** The same on x86_64, for a change of the engine or of the calls to it. */
  readonly pool_x86: boolean;
  readonly client: boolean;
  /** The desktop app in Blood, and the linter for all of our Blood. */
  readonly desktop: boolean;
  /** Blood's own tests of its windows, with our patches and without. */
  readonly windows: boolean;
  readonly browser: boolean;
  readonly rune: boolean;
  /** What only ci.yml tries else, by the names of the jobs in blood-rest.yml. */
  readonly rest: string;
  /** How many instructions the server's hot paths take, against the baseline. Only by the clock. */
  readonly counts: boolean;
  /** Any of the above, or a release: they all start from the engine. */
  readonly engine: boolean;
  /** With phux's tests also those that start its programs, `just e2e`. */
  readonly e2e: boolean;
  /** For `just test-archive`. */
  readonly unit_mode: UnitMode;
  readonly unit_targets: string;
}

const REST = ".github/workflows/blood-rest.yml";
/** The jobs of phux's own tests. */
const POOL = ".github/workflows/blood-pool.yml";
/** The browser job itself. ENGINE has the workflow that calls it. */
const BROWSER = ".github/workflows/blood-browser.yml";

/** `paths` is undefined when everything has to run. `released` has the release archives built too. */
export function lanes(paths: readonly string[] | undefined, released: boolean): Lanes {
  const all = paths === undefined || paths.some((path) => matchesAny(path, ENGINE));
  const { needed, unitMode, unitTargets, e2eNeeded, uniffiNeeded } = new Classifier().classify(
    paths ?? [],
  );
  const isPool = all || paths.includes(POOL);
  const isNarrow = !isPool && unitMode === "narrow";
  const pool = isPool || (needed.has("phux") && unitMode !== "skip");
  const own = paths?.some((path) => matchesAny(path, CLIENT)) === true;
  // A test's own change says nothing about the client, unless the client is judged by it.
  const client =
    all || own || (pool && !isNarrow) || /terminal_e2e|lifecycle_e2e/.test(unitTargets);
  const desktop = all || paths?.some((path) => matchesAny(path, DESKTOP)) === true;
  const windows = paths?.some((path) => matchesAny(path, WINDOWS)) !== false;
  const browser = all || needed.has("web") || paths.includes(BROWSER);
  // The old app is compiled with new colours by the clock.
  const shapes = paths?.filter((path) => !matchesAny(path, COLOURS)) ?? [];
  const rune = all || new Classifier().classify(shapes).needed.has("rune");
  const isWhole = paths === undefined || paths.includes(REST);
  const rest = Object.entries({
    ffi:
      all ||
      isWhole ||
      (needed.has("phux") && uniffiNeeded && !["narrow", "skip"].includes(unitMode)),
    integrations: isWhole || needed.has("integrations"),
    native: isWhole || paths.some((path) => matchesAny(path, NATIVE)),
  })
    .flatMap(([part, isNeeded]) => (isNeeded ? [part] : []))
    .join(" ");
  // `just e2e` goes by the targets whatever the mode, and a proof of the whole has to have tried it.
  const whole = { unit_mode: "workspace", unit_targets: "" } as const;
  const few = { unit_mode: "narrow", unit_targets: pool ? unitTargets : CLIENT_TARGETS } as const;
  const archive = !pool || (isNarrow && !client && !desktop) ? few : whole;
  return {
    pool,
    pool_x86: isPool || (pool && paths.some((path) => matchesAny(path, CALLS))),
    client,
    desktop,
    windows,
    browser,
    rune,
    rest,
    counts: paths === undefined,
    e2e: isPool || (pool && e2eNeeded),
    engine: pool || client || desktop || windows || browser || rune || rest !== "" || released,
    ...archive,
  };
}

/**
 * Whether the app may be out as soon as it has passed itself, with the phux that is out: nothing but the app has
 * changed since BASE, the last green commit, or what is in neither the app nor how phux works, and no push after
 * that came to a red end.
 */
export function isQuick(paths: readonly string[], runs: readonly unknown[], base: string): boolean {
  const later = runs.map(table).filter((run) => run["event"] === "push");
  const end = later.findIndex((run) => run["headSha"] === base);
  const isRed = later
    .slice(0, end === -1 ? undefined : end)
    .some((run) => run["conclusion"] !== "" && run["conclusion"] !== "success");
  const isApp = (path: string): boolean =>
    matchesAny(path, APP_ONLY) && !matchesAny(path, [...ENGINE, ...WINDOWS]);
  return !isRed && paths.every(isApp);
}

/** Of what a change needs, or of everything, no more than the jobs in ONLY. */
export function only(chosen: Lanes, names: readonly string[]): Lanes {
  const wants = (name: string): boolean => names.includes(name);
  const some = {
    pool: chosen.pool && wants("pool"),
    pool_x86: chosen.pool_x86 && (wants("pool") || wants("pool_x86")),
    client: chosen.client && wants("client"),
    desktop: chosen.desktop && wants("desktop"),
    windows: chosen.windows && wants("windows"),
    browser: chosen.browser && wants("browser"),
    rune: chosen.rune && wants("rune"),
    rest: wants("rest") ? chosen.rest : "",
    counts: chosen.counts && wants("counts"),
  };
  const narrow = { unit_mode: "narrow", unit_targets: CLIENT_TARGETS } as const;
  return { ...chosen, ...some, ...(some.pool || some.pool_x86 ? {} : { ...narrow, e2e: false }) };
}

/** The commits that the workflow passed, newest first. RUNS are of one branch, as `gh run list` tells them. */
export function greens(runs: readonly unknown[]): string[] {
  const all = runs.map(table);
  const pushed = new Set(all.flatMap((run) => (run["event"] === "push" ? [run["headSha"]] : [])));
  return all.flatMap((run) => {
    const sha = str(run["headSha"]) ?? "";
    if (run["conclusion"] !== "success" || !/^[0-9a-f]{40}$/.test(sha)) return [];
    // It says nothing about the jobs that somebody left out.
    if (str(run["displayTitle"])?.startsWith(PARTIAL) === true) return [];
    // The clock may leave nearly all of a pushed commit to the run of its push, so only that one counts.
    return run["event"] === "push" || !pushed.has(sha) ? [sha] : [];
  });
}

/** The newest commit below HEAD that the workflow passed, looked for on this branch first, and the runs there. */
function lastGreen(branch: string): { on: string; base: string; runs: unknown[] } | undefined {
  for (const name of new Set([branch, "BLOOD"])) {
    const query = ["run", "list", "--workflow", "blood.yml", "--branch", name, "--limit", "200"];
    const fields = ["--json", "conclusion,event,headSha,displayTitle", "--jq", ".[]"];
    const runs = ghLines([...query, ...fields]);
    const base = greens(runs).find(isBelow);
    if (base !== undefined) return { on: name, base, runs };
  }
  return undefined;
}

function isBelow(sha: string): boolean {
  try {
    git(["merge-base", "--is-ancestor", sha, "HEAD"], ROOT);
    return true;
  } catch {
    return false;
  }
}

function changed(branch: string): string[] | undefined {
  try {
    const last = lastGreen(branch);
    console.error(`since ${last?.base ?? "no green commit"}`);
    if (last === undefined) return undefined;
    const paths = diffPaths(last.base, "HEAD");
    writeOutputs({
      quick: last.on === "BLOOD" && branch === last.on && isQuick(paths, last.runs, last.base),
    });
    return paths;
  } catch (error) {
    console.error(`everything runs: ${describe(error)}`);
    return undefined;
  }
}

export interface Options {
  readonly everything: boolean;
  /** phux's tests on x86_64 and no more, tried once for a commit though its push did not need them. */
  readonly x86: boolean;
  readonly released: boolean;
  /** Not chosen by what changed, but these: pool, client, desktop, windows, browser, rune, rest. */
  readonly names: readonly string[];
}

function choose(chosen: Lanes, released: boolean): number {
  const some =
    chosen.rest !== "" ||
    Object.entries(chosen).some(([name, value]) => name !== "engine" && value === true);
  const all = { ...chosen, engine: some || released };
  console.error(all);
  writeOutputs({ ...all });
  return 0;
}

/** For blood.yml's `plan`: BRANCH is what it runs on. */
export function main(branch: string, options: Options): number {
  const { everything, x86, released, names } = options;
  const isAll = everything || x86 || names.length > 0;
  const needed = lanes(isAll ? undefined : changed(branch), released);
  if (names.length > 0) return choose(only(needed, names), released);
  // A run on the same files need not be repeated, but only for what it has tried.
  const earlier = proofs("HEAD");
  const kept = earlier.find((proof) => Object.keys(table(proof.engines)).length === 2);
  writeOutputs({ kept: kept?.run ?? "", sums: JSON.stringify(kept?.engines ?? {}) });
  return choose(without(x86 ? only(needed, ["pool_x86"]) : needed, earlier), released);
}
