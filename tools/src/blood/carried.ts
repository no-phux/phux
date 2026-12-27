// The terminal client that a built phux carries, taken out and put back. The client must have Apple's
// signature before phux gets its own, and phux need not be compiled for that. crates/phux/build.rs lays
// it out: a mark, the client's id, its length and the length of its place, then the place.
import { createHash } from "node:crypto";
import { chmodSync, readFileSync, renameSync, statSync, writeFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";

const MARK = Buffer.from("phux carries its Blood UI here:\n");

interface Place {
  /** Of the id, in the file. */
  readonly at: number;
  readonly client: Buffer;
  readonly room: number;
}

function placeIn(phux: Buffer): Place {
  const mark = phux.indexOf(MARK);
  if (mark < 0 || phux.includes(MARK, mark + 1)) {
    throw new Failure("phux has no one place for a client");
  }
  const at = mark + MARK.length;
  const start = at + 24;
  if (start > phux.length) throw new Failure("the client in phux is cut short");
  const [length, room] = [phux.readBigUInt64LE(at + 8), phux.readBigUInt64LE(at + 16)];
  if (length === 0n || length > room || BigInt(start) + room > BigInt(phux.length)) {
    throw new Failure("the client in phux is cut short");
  }
  const client = phux.subarray(start, start + Number(length));
  return { at, client, room: Number(room) };
}

/** Write the client that the program PHUX carries to FILE. */
export function take(phux: string, file: string): number {
  writeFileSync(file, placeIn(readFileSync(phux)).client);
  chmodSync(file, 0o755);
  return 0;
}

/**
 * Make the program FILE the client that PHUX carries, with SPARE bytes or more left in its place. phux's own
 * signature does not hold after it.
 */
export function put(phux: string, file: string, spare = 0): number {
  const program = readFileSync(phux);
  const { at, room } = placeIn(program);
  const client = readFileSync(file);
  if (client.length === 0 || client.length + spare > room) {
    throw new Failure(`${file} has ${client.length} bytes, and phux has room for ${room - spare}`);
  }
  createHash("sha256").update(client).digest().copy(program, at, 0, 8);
  program.writeBigUInt64LE(BigInt(client.length), at + 8);
  program.fill(0, at + 24, at + 24 + room);
  client.copy(program, at + 24);
  // A Mac remembers the signature of a file, so the changed program is another file.
  writeFileSync(`${phux}.new`, program);
  chmodSync(`${phux}.new`, statSync(phux).mode & 0o777);
  renameSync(`${phux}.new`, phux);
  return 0;
}
