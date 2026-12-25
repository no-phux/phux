// Which jobs of blood.yml a change needs. What counts as a change is everything since the last commit
// that the workflow passed, on this branch or on BLOOD.
import { writeOutputs } from "../lib/actions.ts";
import { describe } from "../lib/command.ts";
import { ghLines } from "../lib/github.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { Classifier, type UnitMode } from "../routing/classify.ts";
import { diffPaths } from "../routing/detect.ts";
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
const CALLS = ["crates/phux-vt/**", "Cargo.lock"];
const CLIENT = [
  "blood/{client,model}/**",
  "tools/src/blood/**",
  "tools/src/dev/blood-client.ts",
  "just/{blood,test}.just",
];
/** The desktop app has the client's state, links and wire in it. */
const DESKTOP = [
  ".github/{workflows/blood-desktop.yml,actions/{desk-libs,wgpu-native}/**}",
  ".config/wgpu-native.json",
  "blood/{desktop,client}/**",
  "blood/lint-known.json",
  "tools/src/blood/{desk*,lint*,rig,lock}.ts",
];
/** Blood's window kit with our changes to it, which its own tests try on Linux. */
const WINDOWS = [
  ".config/blood-toolchain.json",
  ".github/workflows/desk-ui-linux.yml",
  "blood/desktop/patches/{*.patch,bindings.sh}",
];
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
  /** Any of the above, or a release: they all start from the engine. */
  readonly engine: boolean;
  /** For `just test-archive`. */
  readonly unit_mode: UnitMode;
  readonly unit_targets: string;
}

/** `paths` is undefined when everything has to run. `released` has the release archives built too. */
export function lanes(paths: readonly string[] | undefined, released: boolean): Lanes {
  const all = paths === undefined || paths.some((path) => matchesAny(path, ENGINE));
  const { needed, unitMode, unitTargets } = new Classifier().classify(paths ?? []);
  const isNarrow = !all && unitMode === "narrow";
  const pool = all || (needed.has("phux") && unitMode !== "skip");
  const own = paths?.some((path) => matchesAny(path, CLIENT)) === true;
  // A test's own change says nothing about the client, unless the client is judged by it.
  const client =
    all || own || (pool && !isNarrow) || /terminal_e2e|lifecycle_e2e/.test(unitTargets);
  const desktop = all || paths?.some((path) => matchesAny(path, DESKTOP)) === true;
  const windows = paths?.some((path) => matchesAny(path, WINDOWS)) !== false;
  const browser = all || needed.has("web");
  const rune = all || needed.has("rune");
  const archive: Pick<Lanes, "unit_mode" | "unit_targets"> = pool
    ? {
        unit_mode: isNarrow && !client && !desktop ? unitMode : "workspace",
        unit_targets: unitTargets,
      }
    : { unit_mode: "narrow", unit_targets: CLIENT_TARGETS };
  return {
    pool,
    pool_x86: all || (pool && paths.some((path) => matchesAny(path, CALLS))),
    client,
    desktop,
    windows,
    browser,
    rune,
    engine: pool || client || desktop || windows || browser || rune || released,
    ...archive,
  };
}

/** Of what a change needs, or of everything, no more than the jobs in ONLY. */
export function only(chosen: Lanes, names: readonly string[]): Lanes {
  const wants = (name: string): boolean => names.includes(name);
  const some = {
    pool: chosen.pool && wants("pool"),
    pool_x86: chosen.pool_x86 && wants("pool"),
    client: chosen.client && wants("client"),
    desktop: chosen.desktop && wants("desktop"),
    windows: chosen.windows && wants("windows"),
    browser: chosen.browser && wants("browser"),
    rune: chosen.rune && wants("rune"),
  };
  const narrow = { unit_mode: "narrow", unit_targets: CLIENT_TARGETS } as const;
  return { ...chosen, ...some, ...(some.pool ? {} : narrow) };
}

/** The newest commit below HEAD that the workflow passed, looked for on this branch first. */
function lastGreen(branch: string): string | undefined {
  for (const name of new Set([branch, "blooddesk/main", "BLOOD"])) {
    const query = ["run", "list", "--workflow", "blood.yml", "--branch", name, "--limit", "50"];
    const only = ["--status", "success", "--json", "headSha,displayTitle", "--jq", ".[]"];
    for (const run of ghLines([...query, ...only])) {
      const sha = str(table(run)["headSha"]) ?? "";
      // It says nothing about the jobs that somebody left out.
      if (str(table(run)["displayTitle"])?.startsWith(PARTIAL) === true) continue;
      if (/^[0-9a-f]{40}$/.test(sha) && isBelow(sha)) return sha;
    }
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
    const base = lastGreen(branch);
    console.error(`since ${base ?? "no green commit"}`);
    return base === undefined ? undefined : diffPaths(base, "HEAD");
  } catch (error) {
    console.error(`everything runs: ${describe(error)}`);
    return undefined;
  }
}

export interface Options {
  readonly everything: boolean;
  /** Its files have passed in another run. */
  readonly proven: boolean;
  readonly released: boolean;
  /** Not chosen by what changed, but these: pool, client, desktop, windows, browser, rune. */
  readonly names: readonly string[];
}

/** For blood.yml's `plan`: BRANCH is what it runs on. */
export function main(branch: string, options: Options): number {
  const { everything, proven, released, names } = options;
  const paths = (): string[] | undefined => {
    if (names.length > 0) return undefined;
    if (proven) return [];
    return everything ? undefined : changed(branch);
  };
  const needed = lanes(paths(), released);
  const chosen = names.length > 0 ? only(needed, names) : needed;
  console.error(chosen);
  writeOutputs({ ...chosen });
  return 0;
}
