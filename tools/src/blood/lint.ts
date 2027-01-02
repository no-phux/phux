// `blood lint` on phux's own Blood, as a gate. Every finding fails, advice too. Those from before the
// gate stand in `blood/lint-known.json` as counts, which only go down.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { objectsOf } from "../dev/blood-stores.ts";
import { output, sh } from "../dev/shell.ts";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { compilerPath, exclusively, settle, WORK, workspace } from "./desk.ts";
import { SOURCES, sources } from "./sources.ts";
import { VOICE_WORK, voiceWorkspace } from "./voice.ts";

const KNOWN = join(ROOT, "blood/lint-known.json");
/** Where our Blood is. */
const PLACES = ["blood", "plugins/claude-talk"];
const UPSTREAMS = ["origin/blooddesk/main", "@{upstream}"];
/** How long one who has just written a file waits, in ms: for a build in the same worktree, and for the compiler. */
const PATIENCE = 2_000;
const LIMIT = 20_000;
/**
 * To see that nobody uses an export the compiler reads all of the workspace again: over 10 s of 13. CI does it,
 * and so does `blood-lint` by hand. One who writes or pushes does not wait for it.
 */
const SOON = '{"lexicon": true, "allow": ["unwired_export"]}\n';

export interface Finding {
  /** From the root of the repository. */
  readonly file: string;
  /** Counted from 1. */
  readonly line: number;
  readonly rule: string;
  readonly text: string;
}

/** How often each rule finds something in each file. */
export type Counts = Record<string, Record<string, number>>;

/** Where files are linted, and which part of the repository is there. */
interface Place {
  readonly cwd: string;
  /** What the compiler's paths are relative to. */
  readonly root: string;
  readonly from: string;
  /** The folder that is linted there, when that is not all of `from`. */
  readonly under?: string;
}

/** The client goes with the desktop and the browser: an export that only one of them calls is used. */
const DESK: Place = { cwd: join(WORK, "desktop"), root: WORK, from: "blood" };
// Its `blood-lint.json` allows `large_copy_struct`: `std.ffi.MutPtr` reads only what copies, and the
// records of the C interface are as large as libghostty's headers make them. And `shadowed_param`:
// an entry point takes pointers that may be null, and goes on under the same names with those that are not.
/** What nothing else of ours is compiled with. */
const ALONE = ["blood/dev", "blood/model", "plugins/claude-talk"].map((from): Place => {
  const directory = join(ROOT, from);
  return { cwd: directory, root: directory, from };
});
/** These are built where they are, in one workspace, and lie in it as they do in the repository. */
const SERVER = join(ROOT, "blood");
const MEMBERS = [
  "agents",
  "chat",
  "cli",
  "config",
  "document",
  "edge",
  "engine",
  "inside",
  "lua",
  "machine",
  "mail",
  "mission",
  "opencode",
  "page",
  "plugin",
  "server",
  "share",
  "shipped",
  "state",
  "terminal",
  "tile",
  "tui",
  "window",
  "wire",
  "words",
].map((name) => `blood/${name}`);
for (const under of MEMBERS) ALONE.push({ cwd: SERVER, root: SERVER, from: "blood", under });
const STORE = "blood/store";
ALONE.push({ cwd: join(ROOT, STORE), root: SERVER, from: "blood", under: STORE });
/** It is compiled with the speech engine of Hex, in a workspace of its own. */
const VOICE: Place = {
  cwd: join(VOICE_WORK, "voice"),
  root: VOICE_WORK,
  from: "blood",
  under: "blood/voice",
};
ALONE.push(VOICE);

const holds = ({ from, under = from }: Place, file: string) => file.startsWith(`${under}/`);

/** Whether a path from the root of the repository is Blood code that is linted. */
export function isOurs(file: string): boolean {
  if (
    !/^(?:blood\/(?:agents|chat|cli|client|config|desktop|dev|document|edge|engine|inside|lua|machine|mail|mission|model|opencode|page|phone|plugin|server|share|shipped|state|store|terminal|tile|tui|voice|web|window|wire|words)|plugins\/claude-talk)\/.*\.blood$/.test(
      file,
    )
  )
    return false;
  // These are in no workspace, or are bindings to the C of Hex.
  if (/^blood\/(?:desktop\/(?:workspace|patches)|voice\/(?:host|workspace))\//.test(file))
    return false;
  return !file.endsWith("/package.blood") && !file.includes("/.");
}

const ITEM =
  /^(?:@\w+(?:\(.*?\))? +)*(?:extern |linear )?(?:fn|struct|enum|const|type|trait|service|layer) +([\w.]+)/;

/** Items without `pub` or `priv`, for which `blood lint` has no rule. They are public. */
export function bareItems(file: string, source: string): Finding[] {
  return source.split("\n").flatMap((line, i) => {
    const name = ITEM.exec(line)?.[1];
    if (name === undefined) return [];
    const text = `\`${name}\` is neither \`pub\` nor \`priv\` | fix: write \`pub\` if another folder uses it, else \`priv\``;
    return [{ file, line: i + 1, rule: "bare_item", text }];
  });
}

/** `Fs.stat`, which reads as if it told of the file and tells of a link to it. Its other name says so. */
export function looksAtLinks(file: string, source: string): Finding[] {
  return source.split("\n").flatMap((line, i) => {
    if (!/\bFs\.stat\(/.test(line)) return [];
    const text =
      "`Fs.stat` tells of a link itself | fix: `place.at_end` or `Fs.stat_follow_os` for what it leads to, `Fs.lstat` for the link";
    return [{ file, line: i + 1, rule: "stat_of_a_link", text }];
  });
}

/** The line, counted from 1, that declares NAME, such as `desk.app.App.update` or a test's title. */
export function declaredAt(source: string, name: string): number | undefined {
  const namespace = /^namespace ([\w.]+)/m.exec(source)?.[1];
  if (namespace === undefined || !name.startsWith(`${namespace}.`)) return undefined;
  const short = name.slice(namespace.length + 1);
  const test = `test ${JSON.stringify(short)}`;
  const at = source.split("\n").findIndex((line) => {
    if (line.startsWith(test)) return true;
    const item = ITEM.exec(line.replace(/\b(?:pub|priv) /, ""));
    return item?.[1] === short;
  });
  return at < 0 ? undefined : at + 1;
}

interface Reported {
  readonly error?: string;
  readonly message?: string;
  /** What does not compile. Beside findings these are other things. */
  readonly diagnostics?: readonly unknown[];
  readonly findings?: readonly {
    readonly rule: string;
    readonly def_name: string;
    readonly message: string;
    readonly suggestion?: string;
    readonly span?: { readonly file: string; readonly line: number };
  }[];
}

/** What the compiler printed as JSON, with `sources` by their path from the root of the repository. */
export function findingsOf(
  printed: string,
  from: string,
  sources: ReadonlyMap<string, string>,
): Finding[] {
  let said: Reported;
  try {
    said = JSON.parse(printed) as Reported;
  } catch {
    throw new Failure(`blood lint printed no JSON: ${printed.slice(0, 400)}`);
  }
  if (said.findings === undefined) {
    const broken = said.diagnostics?.map(String).join("\n");
    throw new Failure(`blood lint: ${said.message ?? broken ?? said.error ?? printed}`);
  }
  return said.findings.map(({ rule, def_name, message, suggestion, span }) => {
    const text = suggestion === undefined ? message : `${message} | fix: ${suggestion}`;
    if (span !== undefined) return { file: `${from}/${span.file}`, line: span.line, rule, text };
    // A finding on a whole item has no place.
    for (const [file, source] of sources) {
      const line = declaredAt(source, def_name);
      if (line !== undefined) return { file, line, rule, text: `${def_name}: ${text}` };
    }
    return { file: `${from}/${def_name}`, line: 1, rule, text };
  });
}

/** The findings of files whose rule has more there than is known, and the known counts lowered. */
export function judge(
  known: Counts,
  files: readonly string[],
  findings: readonly Finding[],
): { over: Finding[]; known: Counts } {
  const found: Counts = {};
  for (const { file, rule } of findings) {
    const rules = (found[file] ??= {});
    rules[rule] = (rules[rule] ?? 0) + 1;
  }
  const next = { ...known };
  for (const file of files) {
    const left = Object.entries(known[file] ?? {}).flatMap(([rule, count]) => {
      const now = Math.min(count, found[file]?.[rule] ?? 0);
      return now === 0 ? [] : [[rule, now] as const];
    });
    if (left.length > 0) next[file] = Object.fromEntries(left);
    else delete next[file];
  }
  const over = findings.filter(
    ({ file, rule }) => (found[file]?.[rule] ?? 0) > (known[file]?.[rule] ?? 0),
  );
  return { over, known: next };
}

/** One line for each file, so that two branches seldom change the same one. */
export function written(counts: Counts): string {
  const lines = Object.entries(counts)
    .toSorted(([a], [b]) => (a < b ? -1 : 1))
    .map(([file, rules]) => `  ${JSON.stringify(file)}: ${JSON.stringify(rules)}`);
  return `{\n${lines.join(",\n")}\n}\n`;
}

/** Reads `written`, also with a merge conflict in it: the lower count of two is the newer one. */
export function readCounts(text: string): Counts {
  const counts: Counts = {};
  for (const [, file = "", body = "{}"] of text.matchAll(/^ {2}"(.+)": (\{.*\}),?$/gm)) {
    const rules = JSON.parse(body) as Record<string, number>;
    const twin = counts[file];
    const both = Object.entries(rules).flatMap(([rule, count]) => {
      const least = Math.min(count, twin === undefined ? count : (twin[rule] ?? 0));
      return least === 0 ? [] : [[rule, least] as const];
    });
    counts[file] = Object.fromEntries(both);
  }
  return counts;
}

function knownCounts(): { text: string; counts: Counts } {
  const text = existsSync(KNOWN) ? readFileSync(KNOWN, "utf8") : written({});
  return { text, counts: readCounts(text) };
}

/** The compiler has too much to do before it can answer. */
class Late extends Failure {}

/**
 * Runs the compiler in one place. Answers all it finds there in `files`. With a `limit` a person or an
 * agent waits: it goes before other work on the machine, and gives up when it takes longer.
 */
function lintAt(place: Place, files: readonly string[], limit?: number): Finding[] {
  if (files.length === 0) return [];
  const sources = new Map(files.map((file) => [file, readFileSync(join(ROOT, file), "utf8")]));
  const paths = files.map((file) =>
    relative(place.cwd, join(place.root, relative(place.from, file))),
  );
  if (limit !== undefined && objectsOf(place.cwd).length === 0)
    throw new Late("nothing is built here yet");
  const nice = limit === undefined ? ["nice", "-n", "10"] : [];
  const ran = sh([...nice, compilerPath(), "lint", "--json", ...paths], {
    cwd: place.cwd,
    env: { BLOOD_JOBS: "4", ...process.env },
    timeout: limit,
  });
  if (ran.late) throw new Late("the compiler takes too long");
  const said = findingsOf(ran.stdout || ran.stderr, place.from, sources);
  const own = [...sources].flatMap((one) => [...bareItems(...one), ...looksAtLinks(...one)]);
  return [...said, ...own];
}

/** `Quick` leaves out what only CI looks for. */
type Depth = "Whole" | "Quick";

function findingsIn(files: readonly string[], depth: Depth, limit?: number): Finding[] {
  const alone = ALONE.map((place) => ({
    place,
    own: files.filter((file) => holds(place, file)),
  })).filter(({ own }) => own.length > 0);
  const desk = files.filter((file) => !alone.some(({ own }) => own.includes(file)));
  if (desk.length > 0) workspace();
  if (desk.length > 0 && depth === "Quick") settle("blood-lint.json", SOON);
  for (const { place } of alone) {
    if (place === VOICE) {
      // The engine takes a minute to build the first time.
      if (depth === "Quick" && !existsSync(VOICE.cwd))
        throw new Late("the voice is not built here yet");
      voiceWorkspace();
      continue;
    }
    sources(SOURCES.filter(({ to }) => to === place.under));
    const fetched = sh([compilerPath(), "pkg", "fetch"], { cwd: place.cwd });
    if (fetched.code !== 0) throw new Failure(`blood pkg fetch: ${fetched.stderr}`);
  }
  return [
    ...lintAt(DESK, desk, limit),
    ...alone.flatMap(({ place, own }) => lintAt(place, own, limit)),
  ];
}

/** Those of our Blood files that git names. */
function listed(...args: string[]): string[] {
  const names = output(["git", ...args], { cwd: ROOT }).split("\n");
  return names.filter((file) => isOurs(file) && existsSync(join(ROOT, file)));
}

function allFiles(): string[] {
  return listed("ls-files", "-co", "--exclude-standard", ...PLACES);
}

/** What a push answers for at once: the changed files. A finding that they make in another file is CI's to see. */
export function filesToJudge(): string[] {
  const bases = UPSTREAMS.map((name) => output(["git", "merge-base", name, "HEAD"], { cwd: ROOT }));
  const base = bases.find((commit) => commit !== "");
  if (base === undefined) return [];
  const untracked = listed("ls-files", "-o", "--exclude-standard", ...PLACES);
  return [...listed("diff", "--name-only", base, "--", ...PLACES), ...untracked];
}

function shown(findings: readonly Finding[], known: Counts): string[] {
  return findings.map(({ file, line, rule, text }) => {
    const some = known[file]?.[rule];
    return `${file}:${line}: ${rule}: ${text}${some === undefined ? "" : ` (${some} here are known)`}`;
  });
}

/** What `files` have more of than is known, as lines to print. `Whole` lowers the known counts. */
function lintLines(files: readonly string[], depth: Depth, limit?: number): string[] {
  const { text: old, counts: before } = knownCounts();
  const { over, known } = judge(before, files, findingsIn(files, depth, limit));
  if (depth === "Whole" && written(known) !== old) writeFileSync(KNOWN, written(known));
  return shown(over, before);
}

/** Lints `files`, or all of ours, and prints the findings. Answers the exit status. */
export function lint(files: readonly string[] = allFiles(), depth: Depth = "Whole"): number {
  if (files.length === 0) return 0;
  const lines = exclusively(() => lintLines(files, depth));
  for (const line of lines) console.log(line);
  if (lines.length > 0) status("error", `${lines.length} findings in ${files.length} files`);
  else status("ok", `blood lint: ${files.length} files`);
  return lines.length === 0 ? 0 : 1;
}

/** The paths as a person or an agent gives them. */
export function lintGiven(paths: readonly string[]): number {
  const files = paths.map((path) => relative(ROOT, resolve(path)));
  const other = files.find((file) => !isOurs(file) || !existsSync(join(ROOT, file)));
  if (other !== undefined) throw new Failure(`${other}: no Blood file of our packages`);
  return lint(files);
}

/** The file an agent has just written, out of what its hook gets on stdin. */
export function hookFile(input: string): string | undefined {
  try {
    const said = JSON.parse(input) as { tool_input?: { file_path?: unknown } } | null;
    const path = said?.tool_input?.file_path;
    return typeof path === "string" ? path : undefined;
  } catch {
    return undefined;
  }
}

/** The worktree of this repository that holds PATH. */
function worktreeOf(path: string): string | undefined {
  const common = (cwd: string) =>
    output(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], { cwd });
  const cwd = dirname(path);
  if (!existsSync(cwd) || common(cwd) !== common(ROOT)) return undefined;
  return output(["git", "rev-parse", "--show-toplevel"], { cwd });
}

/**
 * For the hook of an agent that has just written PATH: says only what is wrong with it, on stderr with
 * status 2, and never anything else. Code that does not compile yet is no finding. When the compiler
 * cannot answer soon, only what is seen without it is said, and the store is built in the background.
 */
export function lintWritten(path: string | undefined): number {
  if (path === undefined || !path.endsWith(".blood")) return 0;
  const full = resolve(path);
  const top = worktreeOf(full);
  if (top === undefined) return 0;
  if (top !== ROOT) {
    if (!existsSync(join(top, "tools/src/blood/lint.ts"))) return 0;
    const own = ["bun", join(top, "tools/main.ts"), "blood-lint", "--written", full];
    const ran = sh(own, { cwd: top });
    process.stderr.write(ran.code === 2 ? ran.stderr : "");
    return ran.code === 2 ? 2 : 0;
  }
  const file = relative(ROOT, full);
  if (!isOurs(file) || !existsSync(full) || !existsSync(compilerPath())) return 0;
  const lines = linesSoon(file);
  process.stderr.write(lines.map((line) => `${line}\n`).join(""));
  return lines.length === 0 ? 0 : 2;
}

function linesSoon(file: string): string[] {
  try {
    return exclusively(() => lintLines([file], "Quick", LIMIT), PATIENCE);
  } catch (error) {
    if (!(error instanceof Failure)) throw error;
    if (error instanceof Late) {
      const warm = ["bun", join(ROOT, "tools/main.ts"), "blood-lint", "--warm", join(ROOT, file)];
      Bun.spawn(warm, { cwd: ROOT, stdio: ["ignore", "ignore", "ignore"], detached: true }).unref();
    }
    const { counts } = knownCounts();
    const bare = bareItems(file, readFileSync(join(ROOT, file), "utf8"));
    return shown(judge(counts, [file], bare).over, counts);
  }
}

/** Builds what the next lint of PATH needs, unless something is being built here already. */
export function warmFor(path: string): number {
  exclusively(() => findingsIn([relative(ROOT, resolve(path))], "Quick"), 0);
  return 0;
}
