// Which build a finished phux says it is. Nothing compiled knows the commit, so that a commit with the same Rust
// needs no compiler. crates/phux-config-core/src/build_name.rs lays it out: a mark, then the channel, the commit and
// those before it, a line each, then zeros.
import { chmodSync, readFileSync, renameSync, statSync, writeFileSync } from "node:fs";
import { edgeIn } from "../blood/carried.ts";
import { Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { capture } from "../lib/process.ts";

const MARK = Buffer.from("phux says which build it is here");
const ROOM = 24 * 1024;

const HANDED_OUT = Buffer.from("phux is handed out by packaging:");

/** Say in PROGRAM whose it is. A release only becomes another release, and a developer's build stays away from the phux
 * in use, wherever it is installed. blood/config/place/build.blood reads it. */
export function belong(program: Buffer, whose: "release" | "developer"): void {
  const mark = program.indexOf(HANDED_OUT);
  if (mark < 0 || program.includes(HANDED_OUT, mark + 1)) {
    throw new Failure("phux has no one place that says who hands it out");
  }
  program.write(whose === "release" ? "1" : "2", mark + HANDED_OUT.length);
}

/** Say in the finished FILE that packaging hands it out. */
export function markRelease(file: string): number {
  const program = readFileSync(file);
  belong(program, "release");
  replace(file, program);
  return 0;
}

/** Where PROGRAM has the mark. The edge that it carries is a program too, and has its own. */
function marks(program: Buffer): number[] {
  const edge = edgeIn(program);
  const all: number[] = [];
  for (let at = program.indexOf(MARK); at >= 0; at = program.indexOf(MARK, at + 1)) {
    if (edge === undefined || at < edge.from || at >= edge.to) all.push(at);
  }
  return all;
}

/** The place for the name in PROGRAM. */
function placeIn(program: Buffer): Buffer {
  const [mark, another] = marks(program);
  if (mark === undefined || another !== undefined) {
    throw new Failure("phux has no one place for its build's name");
  }
  const at = mark + MARK.length;
  if (at + ROOM > program.length) throw new Failure("the name's place in phux is cut short");
  return program.subarray(at, at + ROOM);
}

/** Call the build in PROGRAM so. ANCESTORS are the commits before SHA, newest first. */
export function name(
  program: Buffer,
  channel: string,
  sha: string,
  ancestors: readonly string[],
): void {
  if (channel !== "next" && channel !== "blood")
    throw new Failure(`no build of ${channel} has a name`);
  const commits = [sha, ...ancestors];
  const odd = commits.find((commit) => !/^[0-9a-f]{40}$/.test(commit));
  if (odd !== undefined) throw new Failure(`not a commit: ${odd}`);
  const lines = Buffer.from([channel, ...commits, ""].join("\n"));
  const place = placeIn(program);
  // The last byte stays zero.
  if (lines.length >= ROOM) throw new Failure(`${ancestors.length} commits do not fit into phux`);
  place.fill(0);
  lines.copy(place);
}

/** Write PROGRAM in the place of FILE, signed for this Mac alone where that is needed to run it. */
export function replace(file: string, program: Buffer): void {
  // A Mac remembers the signature of a file, so the changed program is another file.
  const next = `${file}.new`;
  writeFileSync(next, program);
  chmodSync(next, statSync(file).mode & 0o777);
  if (process.platform === "darwin") capture(["codesign", "--force", "--sign", "-", next]);
  renameSync(next, file);
}

/** Name the build in FILE after a commit of this checkout. */
export function nameBuild(file: string, channel: string, commit: string): number {
  const [sha = "", ...ancestors] = git(["rev-list", "--first-parent", "--max-count=513", commit])
    .split("\n")
    .filter(Boolean);
  const program = readFileSync(file);
  name(program, channel, sha, ancestors);
  replace(file, program);
  return 0;
}
