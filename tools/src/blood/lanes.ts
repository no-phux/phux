// Which jobs of blood.yml a change needs. What counts as a change is everything since the last commit
// that the workflow passed, on this branch or on main. A failed run after that one still stands for its
// green jobs where later commits cannot have broken them.
import { writeOutputs } from "../lib/actions.ts";
import { describe } from "../lib/command.ts";
import { ghLines } from "../lib/github.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { Classifier, type UnitMode } from "../routing/classify.ts";
import { NOTHING, proofs, without, type Proof } from "./proof.ts";
import { readJudges } from "./judge.ts";
import { BINARIES } from "./suites.ts";
import { diffPaths } from "../routing/detect.ts";
import { NATIVE_SETUP_PATHS } from "../routing/plan.ts";
import { matchesAny } from "../routing/routes.ts";

/** The engine is below everything, and these decide how it is built or tested. */
const ENGINE = [
  ".github/workflows/blood.yml",
  ".github/workflows/blood-passed.yml",
  ".github/actions/{blood-engine,setup-rust-lane,test-build}/**",
  ".config/blood-toolchain.json",
  "blood/{ghostty,engine}/**",
  "blood/{workspace.blood,package.lock}",
  "tools/src/dev/blood.ts",
];
/** The Rust side of the engine's C calls. C passes structs differently on each processor. */
const CALLS = ["crates/phux-vt/**", "Cargo.lock", "rust-toolchain.toml", ".cargo/**"];
const CLIENT = [
  ".github/workflows/blood-client.yml",
  "blood/{agents,chat,cli,client,config,web,dev,document,edge,inside,lua,machine,mail,model,page,plugin,server,share,shipped,state,store,terminal,tile,tui,wire,words}/**",
  "blood/workspace.blood",
  ".config/{lua,sqlite}.json",
  "crates/phux-wire-fixtures/tests/v2/*.txt",
  "crates/phux-agent-rules/{rules,src/fixtures}/**",
  "docs/spec/{wire-schema-2,config.schema}.json",
  "docs/reference/config.md",
  "crates/phux-config/src/default/**",
  "tools/src/blood/**",
  "tools/src/dev/blood-client.ts",
  "just/{blood,test}.just",
];
/** The desktop app has the client's state, links and wire in it. */
const DESKTOP = [
  ".github/{workflows/blood-desktop.yml,actions/{desk-libs,wgpu-native}/**}",
  ".config/wgpu-native.json",
  ".config/hex.json",
  "blood/{desktop,client,web,dev,voice}/**",
  "plugins/claude-talk/**",
  "blood/lint-known.json",
  "tools/src/blood/{desk*,lint*,rig,lock,voice*}.ts",
];
/** Blood's window kit with our changes to it, which its own tests try on Linux. */
const WINDOWS = [
  ".config/blood-toolchain.json",
  ".github/workflows/desk-ui-linux.yml",
  "blood/desktop/patches/{*.patch,bindings.sh}",
];
/** What a new machine is set up with, and Neovim's plugin, which is tried there. */
const NATIVE = NATIVE_SETUP_PATHS.filter((path) => path !== ".github/workflows/ci.yml");
/** The server in Blood, which is tried on a Mac too. */
const SERVER = [
  ".config/{blood-toolchain,sqlite}.json",
  "blood/{edge,engine,server,state,store,terminal,wire,words}/**",
  "blood/workspace.blood",
  "tools/src/blood/store.ts",
];
/** What the port to Blood is judged by, beside phux itself. The engine counts for everything. */
const JUDGE = [
  ".github/workflows/blood-judge.yml",
  ".config/{lua,old-phux,sqlite}.json",
  "blood/{agents,chat,cli,config,document,edge,inside,lua,machine,mail,page,plugin,server,share,shipped,state,store,terminal,tile,wire,words}/**",
  "crates/phux-{edge,pairing}/**",
  "crates/phux-wire-fixtures/tests/v2/*.txt",
  "docs/spec/wire-schema-2.json",
  "tools/src/blood/{cli-judge,server-judge*}.toml",
  "tools/src/blood/{judge*,sources,suites}.ts",
  "just/blood.just",
];
/** Values alone. The app has a copy of its own of them, and phux's tests try them. */
const COLOURS = ["crates/phux-design/{tokens,src/generated,tests}/**"];
/** What a push may hold and still have its app out before the whole list is over. clients/rune is in neither. */
const APP_ONLY = ["blood/desktop/**", "clients/rune/**", "docs/**", "**/*.md", ...COLOURS];
/** How blood.yml names a run in which somebody chose the jobs. */
export const PARTIAL = "only ";
/** The programs and end-to-end tests that the terminal client is checked with, and nothing else. */
const CLIENT_TARGETS = BINARIES.map((name) => `phux:${name}:`).join(",");

export interface Lanes {
  /** phux's tests on the engine, on arm64. */
  readonly pool: boolean;
  /** The same on x86_64, for a change of the engine or of the calls to it. */
  readonly pool_x86: boolean;
  readonly client: boolean;
  /** The server and the command line in Blood, by phux's end-to-end tests. */
  readonly judge: boolean;
  /** The desktop app in Blood, and the linter for all of our Blood. */
  readonly desktop: boolean;
  /** Blood's own tests of its windows, with our patches and without. */
  readonly windows: boolean;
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

/** `paths` is undefined when everything has to run. `released` has the release archives built too. */
export function lanes(paths: readonly string[] | undefined, released: boolean): Lanes {
  const all = paths === undefined || paths.some((path) => matchesAny(path, ENGINE));
  const { needed, unitMode, unitTargets, e2eNeeded } = new Classifier().classify(paths ?? []);
  const isPool = all || paths.includes(POOL);
  const isNarrow = !isPool && unitMode === "narrow";
  const pool = isPool || (needed.has("phux") && unitMode !== "skip");
  const own = paths?.some((path) => matchesAny(path, CLIENT)) === true;
  // A test's own change says nothing about the client, unless the client is judged by it.
  const client =
    all ||
    own ||
    (pool && !isNarrow) ||
    unitTargets.split(",").some((one) => BINARIES.includes(one.split(":")[1] ?? ""));
  // Any test may judge the command line. One in no list waits for the clock, and keeps its narrow archive.
  const judged = new Set([...BINARIES, ...readJudges().map((test) => test.split("::")[0] ?? "")]);
  const judge =
    all ||
    paths.some((path) => matchesAny(path, JUDGE)) ||
    (pool && !isNarrow) ||
    unitTargets
      .split(",")
      .some((one) => one.startsWith("phux:") && judged.has(one.split(":")[1] ?? ""));
  const desktop = all || paths?.some((path) => matchesAny(path, DESKTOP)) === true;
  const windows = paths?.some((path) => matchesAny(path, WINDOWS)) !== false;
  const rune = all || needed.has("rune");
  const isWhole = paths === undefined || paths.includes(REST);
  const rest = Object.entries({
    integrations: isWhole || needed.has("integrations"),
    native: isWhole || paths.some((path) => matchesAny(path, NATIVE)),
    "server-mac": isWhole || paths.some((path) => matchesAny(path, SERVER)),
  })
    .flatMap(([part, isNeeded]) => (isNeeded ? [part] : []))
    .join(" ");
  // `just e2e` goes by the targets whatever the mode, and a proof of the whole has to have tried it.
  const whole = { unit_mode: "workspace", unit_targets: "" } as const;
  const few = { unit_mode: "narrow", unit_targets: pool ? unitTargets : CLIENT_TARGETS } as const;
  // The judges run all of phux's tests, and its edge.
  const archive = !judge && (!pool || (isNarrow && !client && !desktop)) ? few : whole;
  return {
    pool,
    pool_x86: isPool || (pool && paths.some((path) => matchesAny(path, CALLS))),
    client,
    judge,
    desktop,
    windows,
    rune,
    rest,
    counts: paths === undefined,
    e2e: isPool || (pool && e2eNeeded),
    engine: pool || client || judge || desktop || windows || rune || rest !== "" || released,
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

/** Of what a change needs, or of everything, no more than the jobs in ONLY. A part of `rest` is one too. */
export function only(chosen: Lanes, names: readonly string[]): Lanes {
  const wants = (name: string): boolean => names.includes(name);
  const some = {
    pool: chosen.pool && wants("pool"),
    pool_x86: chosen.pool_x86 && (wants("pool") || wants("pool_x86")),
    client: chosen.client && wants("client"),
    judge: chosen.judge && wants("judge"),
    desktop: chosen.desktop && wants("desktop"),
    windows: chosen.windows && wants("windows"),
    rune: chosen.rune && wants("rune"),
    rest: wants("rest") ? chosen.rest : chosen.rest.split(" ").filter(wants).join(" "),
    counts: chosen.counts && wants("counts"),
  };
  const narrow = { unit_mode: "narrow", unit_targets: CLIENT_TARGETS } as const;
  const e2e = chosen.e2e && (some.pool || some.pool_x86);
  return { ...chosen, ...some, ...(some.pool || some.pool_x86 || some.judge ? {} : narrow), e2e };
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

interface BranchRuns {
  readonly name: string;
  readonly runs: readonly unknown[];
}

interface History {
  readonly paths: readonly string[] | undefined;
  readonly lists: readonly BranchRuns[];
  readonly base: string | undefined;
}

/** The workflow's runs on this branch and on main, newest first. */
function listed(branch: string): BranchRuns[] {
  return [...new Set([branch, "main"])].map((name) => {
    const query = ["run", "list", "--workflow", "blood.yml", "--branch", name, "--limit", "200"];
    const fields = ["--json", "conclusion,event,headSha,displayTitle,status", "--jq", ".[]"];
    return { name, runs: ghLines([...query, ...fields]) };
  });
}

/** The newest commit below HEAD that the workflow passed, looked for on this branch first, and the runs there. */
function lastGreen(
  lists: readonly BranchRuns[],
): { on: string; base: string; runs: readonly unknown[] } | undefined {
  for (const { name, runs } of lists) {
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

function descends(base: string, sha: string): boolean {
  try {
    git(["merge-base", "--is-ancestor", base, sha], ROOT);
    return true;
  } catch {
    return false;
  }
}

function treeOf(sha: string): string {
  return git(["rev-parse", `${sha}^{tree}`], ROOT).trim();
}

/**
 * A failed run whose commit is below HEAD, after the last green commit, and which is not a run for
 * chosen jobs. Its green jobs may stand for lanes that the commits after it cannot break.
 */
export function failedRun(
  run: unknown,
  base: string | undefined,
  below: (sha: string) => boolean,
  after: (base: string, sha: string) => boolean,
): string | undefined {
  if (base === undefined || !/^[0-9a-f]{40}$/.test(base)) return undefined;
  const each = table(run);
  const sha = str(each["headSha"]) ?? "";
  if (each["conclusion"] !== "failure" || each["status"] !== "completed") return undefined;
  if (str(each["displayTitle"])?.startsWith(PARTIAL) === true) return undefined;
  if (each["event"] !== "push" && each["event"] !== "workflow_dispatch") return undefined;
  if (!/^[0-9a-f]{40}$/.test(sha) || !below(sha) || sha === base) return undefined;
  if (!after(base, sha)) return undefined;
  return sha;
}

const LOOKED_BACK = 20;

export interface FailedLookup {
  readonly below?: (sha: string) => boolean;
  readonly after?: (base: string, sha: string) => boolean;
  readonly treeOf?: (sha: string) => string;
  readonly proofs?: (sha: string) => Proof[];
}

/**
 * Proofs of the failed runs after BASE whose commits are below HEAD. A proof counts only when its
 * own run's commit is in that same line of ancestry, so its changes to HEAD are known.
 */
export function failedProofs(
  lists: readonly BranchRuns[],
  base: string | undefined,
  headTree: string,
  lookup: FailedLookup = {},
): Proof[] {
  if (base === undefined || !/^[0-9a-f]{40}$/.test(base) || !/^[0-9a-f]{40}$/.test(headTree)) {
    return [];
  }
  const below = lookup.below ?? isBelow;
  const after = lookup.after ?? descends;
  const tree = lookup.treeOf ?? treeOf;
  const read = lookup.proofs ?? ((sha: string) => proofs(sha, { includeFailed: true }));
  const found: Proof[] = [];
  const seenRuns = new Set<string>();
  const seenProofs = new Set<string>();
  const trees = new Set([headTree]);
  let looked = 0;
  for (const { runs } of lists) {
    for (const each of runs) {
      const sha = failedRun(each, base, below, after);
      if (sha === undefined || seenRuns.has(sha)) continue;
      seenRuns.add(sha);
      let files: string;
      try {
        files = tree(sha);
      } catch {
        continue;
      }
      if (trees.has(files)) continue;
      trees.add(files);
      if (looked >= LOOKED_BACK) {
        console.error(`failed runs before ${sha} are not looked at, so their jobs run again`);
        return found;
      }
      looked++;
      let proofList: Proof[];
      try {
        proofList = read(sha);
      } catch (error) {
        console.error(`failed run ${sha}: cannot read its proof: ${describe(error)}`);
        continue;
      }
      for (const proof of proofList) {
        // An `only` run says nothing of the jobs that it left out.
        if (proof.partial === true) continue;
        if (!/^[0-9a-f]{40}$/.test(proof.sha)) continue;
        if (proof.sha !== base && !after(base, proof.sha)) continue;
        if (!below(proof.sha)) continue;
        let provedTree: string;
        try {
          provedTree = tree(proof.sha);
        } catch {
          continue;
        }
        if (provedTree !== files) continue;
        const key = `${proof.run}:${proof.sha}`;
        if (seenProofs.has(key)) continue;
        seenProofs.add(key);
        found.push(proof);
      }
    }
  }
  return found;
}

export interface StaleLookup {
  readonly below?: (sha: string) => boolean;
  readonly treeOf?: (sha: string) => string;
  readonly diff?: (from: string, to: string) => string[];
}

/** The lanes that the changes since PROOF's commit need again. Any doubt is every lane. */
export function stale(proof: Proof, headTree: string, lookup: StaleLookup = {}): Lanes {
  const below = lookup.below ?? isBelow;
  const tree = lookup.treeOf ?? treeOf;
  const diff = lookup.diff ?? diffPaths;
  try {
    if (!/^[0-9a-f]{40}$/.test(proof.sha)) throw new Error(`bad commit ${proof.sha}`);
    if (tree(proof.sha) === headTree) return NOTHING;
    if (!below(proof.sha)) throw new Error(`${proof.sha} is not below HEAD`);
    const paths = diff(proof.sha, "HEAD");
    // An empty diff is no proof that a lane is unchanged; only the same tree is.
    if (paths.length === 0) return lanes(undefined, false);
    return lanes(paths, false);
  } catch (error) {
    console.error(
      `run ${proof.run}: cannot tell what changed since ${proof.sha}: ${describe(error)}`,
    );
    return lanes(undefined, false);
  }
}

function since(branch: string): History {
  let lists: BranchRuns[] = [];
  try {
    lists = listed(branch);
  } catch (error) {
    console.error(`everything runs: ${describe(error)}`);
    return { paths: undefined, lists, base: undefined };
  }
  try {
    const last = lastGreen(lists);
    console.error(`since ${last?.base ?? "no green commit"}`);
    if (last === undefined) return { paths: undefined, lists, base: undefined };
    const paths = diffPaths(last.base, "HEAD");
    writeOutputs({
      quick: last.on === "main" && branch === last.on && isQuick(paths, last.runs, last.base),
    });
    return { paths, lists, base: last.base };
  } catch (error) {
    console.error(`everything runs: ${describe(error)}`);
    return { paths: undefined, lists, base: undefined };
  }
}

export interface Options {
  readonly everything: boolean;
  /** phux's tests on x86_64 and no more, tried once for a commit though its push did not need them. */
  readonly x86: boolean;
  readonly released: boolean;
  /** Not chosen by what changed, but these: pool, client, judge, desktop, windows, rune, rest or a part of it. */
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
  const history = isAll ? { paths: undefined, lists: [], base: undefined } : since(branch);
  const needed = lanes(history.paths, released);
  if (names.length > 0) return choose(only(needed, names), released);
  // A run on the same files need not be repeated, nor the green jobs of a failed run on the changes before.
  const candidate = branch !== "main";
  const earlier = proofs("HEAD", { includeFailed: candidate });
  let headTree = "";
  try {
    headTree = treeOf("HEAD");
  } catch (error) {
    console.error(`cannot tell the tree of HEAD: ${describe(error)}`);
  }
  const older =
    !candidate || history.paths === undefined
      ? []
      : failedProofs(history.lists, history.base, headTree);
  const every = [...earlier, ...older];
  const staleOf = new Map(every.map((proof) => [proof, stale(proof, headTree)]));
  const kept = earlier.find((proof) => Object.keys(table(proof.engines)).length === 2);
  writeOutputs({ kept: kept?.run ?? "", sums: JSON.stringify(kept?.engines ?? {}) });
  const proofsOf = (proof: Proof): Lanes => staleOf.get(proof) ?? lanes(undefined, false);
  return choose(
    without(x86 ? only(needed, ["pool_x86"]) : needed, every, proofsOf, candidate),
    released,
  );
}
