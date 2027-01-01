// What a built phux carries, put in and taken out again: its edge and the page of `phux web`, and in the phux in Rust
// its terminal client. Each is built apart from phux. A program must have Apple's signature before phux gets its own,
// and phux is not built anew for it. blood/inside/inside.c and crates/phux/build.rs lay each place out: a mark, the id,
// the length and the length of the place, then the place.
import { createHash } from "node:crypto";
import { chmodSync, readFileSync, renameSync, statSync, writeFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";

const MARKS = {
  client: Buffer.from("phux carries its Blood UI here:\n"),
  edge: Buffer.from("phux carries its own edge here:\n"),
  page: Buffer.from("phux carries its web page here:\n"),
};
export type What = keyof typeof MARKS;
export const isCarried = (word: string): word is What => Object.hasOwn(MARKS, word);

interface Place {
  /** Of the id, in the file. */
  readonly at: number;
  readonly file: Buffer;
  readonly room: number;
}

function placeIn(phux: Buffer, what: What): Place {
  const sign = MARKS[what];
  const mark = phux.indexOf(sign);
  if (mark < 0 || phux.includes(sign, mark + 1)) {
    throw new Failure(`phux has no one place for its ${what}`);
  }
  const at = mark + sign.length;
  const start = at + 24;
  const short = `the ${what} in phux is cut short`;
  if (start > phux.length) throw new Failure(short);
  const [length, room] = [phux.readBigUInt64LE(at + 8), phux.readBigUInt64LE(at + 16)];
  if (length > room || BigInt(start) + room > BigInt(phux.length)) {
    throw new Failure(short);
  }
  return { at, file: phux.subarray(start, start + Number(length)), room: Number(room) };
}

/** Whether PHUX carries WHAT, and undefined when it has no place for it. */
export function carries(what: What, phux: string): boolean | undefined {
  const program = readFileSync(phux);
  return program.includes(MARKS[what]) ? placeIn(program, what).file.length > 0 : undefined;
}

/** Whether PROGRAM is the phux in Blood. The one in Rust has no place for an edge. */
export const isInBlood = (program: Buffer): boolean => program.includes(MARKS.edge);

/** Where the edge begins and ends that PROGRAM carries. An edge itself has no place for one. */
export function edgeIn(program: Buffer): { from: number; to: number } | undefined {
  if (!isInBlood(program)) return undefined;
  const { at, file } = placeIn(program, "edge");
  return { from: at + 24, to: at + 24 + file.length };
}

/** Write WHAT the program PHUX carries to FILE. */
export function take(what: What, phux: string, file: string): number {
  const carried = placeIn(readFileSync(phux), what).file;
  if (carried.length === 0) throw new Failure(`phux carries no ${what}`);
  writeFileSync(file, carried);
  chmodSync(file, what === "page" ? 0o644 : 0o755);
  return 0;
}

/** Make FILE what PHUX carries as WHAT, also when it had none. phux's own signature does not hold after it. */
export function put(what: What, phux: string, file: string): number {
  const program = readFileSync(phux);
  const { at, room } = placeIn(program, what);
  const next = readFileSync(file);
  if (next.length === 0 || next.length > room) {
    throw new Failure(`${file} has ${next.length} bytes, and phux has room for ${room}`);
  }
  createHash("sha256").update(next).digest().copy(program, at, 0, 8);
  program.writeBigUInt64LE(BigInt(next.length), at + 8);
  program.fill(0, at + 24, at + 24 + room);
  next.copy(program, at + 24);
  // A Mac remembers the signature of a file, so the changed program is another file.
  writeFileSync(`${phux}.new`, program);
  chmodSync(`${phux}.new`, statSync(phux).mode & 0o777);
  renameSync(`${phux}.new`, phux);
  return 0;
}
