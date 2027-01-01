// The edge that a built phux carries, put in and taken out again. It must have Apple's signature before phux gets its
// own, and phux is not built anew for it.
// blood/inside/inside.c lays the place out: a mark, the edge's id, its length and the length of the place, then the place.
import { createHash } from "node:crypto";
import { chmodSync, readFileSync, renameSync, statSync, writeFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";

const MARK = Buffer.from("phux carries its own edge here:\n");

interface Place {
  /** Of the id, in the file. */
  readonly at: number;
  readonly file: Buffer;
  readonly room: number;
}

function placeIn(phux: Buffer): Place {
  const mark = phux.indexOf(MARK);
  if (mark < 0 || phux.includes(MARK, mark + 1)) {
    throw new Failure(`phux has no one place for an edge`);
  }
  const at = mark + MARK.length;
  const start = at + 24;
  const short = "the edge in phux is cut short";
  if (start > phux.length) throw new Failure(short);
  const [length, room] = [phux.readBigUInt64LE(at + 8), phux.readBigUInt64LE(at + 16)];
  if (length > room || BigInt(start) + room > BigInt(phux.length)) {
    throw new Failure(short);
  }
  return { at, file: phux.subarray(start, start + Number(length)), room: Number(room) };
}

/** Write the edge that PHUX carries to FILE. */
export function take(phux: string, file: string): number {
  const edge = placeIn(readFileSync(phux)).file;
  if (edge.length === 0) throw new Failure("phux carries no edge");
  writeFileSync(file, edge);
  chmodSync(file, 0o755);
  return 0;
}

/** Make FILE the edge that PHUX carries, also when it had none. phux's own signature does not hold after it. */
export function put(phux: string, file: string): number {
  const program = readFileSync(phux);
  const { at, room } = placeIn(program);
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
