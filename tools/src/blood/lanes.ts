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
const CLIENT = [
  // The job that tests the client also lints the desktop.
  "blood/{client,desktop,model,parity}/**",
  "blood/lint-known.json",
  "tools/src/blood/**",
  "tools/src/dev/blood-client.ts",
  "just/{blood,test}.just",
];
/** The programs and end-to-end tests that the terminal client is checked with, and nothing else. */
const CLIENT_TARGETS = "phux:automation_e2e:,phux:lifecycle_e2e:,phux:terminal_e2e:";

export interface Lanes {
  /** phux's tests on the engine, on arm64. */
  readonly pool: boolean;
  /** The same on x86_64, where C passes structs differently. */
  readonly pool_x86: boolean;
  readonly client: boolean;
  readonly browser: boolean;
  readonly rune: boolean;
  /** Any of the above, or a release: they all start from the engine. */
  readonly engine: boolean;
  /** For `just test-archive`. */
  readonly unit_mode: UnitMode;
  readonly unit_targets: string;
}

/** `paths` is undefined when everything has to run. `released` has the release archives built too. */
export function lanes(
  paths: readonly string[] | undefined,
  isBlood: boolean,
  released: boolean,
): Lanes {
  const all = paths === undefined || paths.some((path) => matchesAny(path, ENGINE));
  const { needed, unitMode, unitTargets } = new Classifier().classify(paths ?? []);
  const isNarrow = !all && unitMode === "narrow";
  const pool = all || (needed.has("phux") && unitMode !== "skip");
  const own = paths?.some((path) => matchesAny(path, CLIENT)) === true;
  // A test's own change says nothing about the client, unless the client is judged by it.
  const client =
    all || own || (pool && !isNarrow) || /terminal_e2e|lifecycle_e2e/.test(unitTargets);
  const browser = all || needed.has("web");
  const rune = all || needed.has("rune");
  const archive: Pick<Lanes, "unit_mode" | "unit_targets"> = pool
    ? { unit_mode: isNarrow && !client ? unitMode : "workspace", unit_targets: unitTargets }
    : { unit_mode: "narrow", unit_targets: CLIENT_TARGETS };
  return {
    pool,
    pool_x86: pool && !isNarrow && (isBlood || all),
    client,
    browser,
    rune,
    engine: pool || client || browser || rune || released,
    ...archive,
  };
}

/** The newest commit below HEAD that the workflow passed, looked for on this branch first. */
function lastGreen(branch: string): string | undefined {
  for (const name of new Set([branch, "BLOOD"])) {
    const query = ["run", "list", "--workflow", "blood.yml", "--branch", name, "--limit", "50"];
    const only = ["--status", "success", "--json", "headSha", "--jq", ".[]"];
    for (const run of ghLines([...query, ...only])) {
      const sha = str(table(run)["headSha"]) ?? "";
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

/** For blood.yml's `plan`: BRANCH is what it runs on. */
export function main(branch: string, everything: boolean, released: boolean): number {
  const chosen = lanes(everything ? undefined : changed(branch), branch === "BLOOD", released);
  console.error(chosen);
  writeOutputs({ ...chosen });
  return 0;
}
