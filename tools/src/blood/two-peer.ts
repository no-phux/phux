// A client of protocol 2.0 without a screen: it asks a server for what no client here can yet, so
// that a live check can see how the others take it.
import { createHash } from "node:crypto";
import { connect, type Socket } from "node:net";
import { Failure } from "../lib/command.ts";

const HELLO = 0x01;
const HELLO_OK = 0x80;
const ERROR = 0xc1;
const APPLY = 0x57;
const SESSION_READ = 0x5a;
const APPLIED = 0xd6;
const SESSION_VIEW = 0xd8;
const LETTERS = "abcdefghijklmnopqrstuvwxyz234567";
const LEGACY_CAPS = "00010000000000000000000000000000000000000004000000100000";

interface Row {
  readonly block: { readonly key: string; readonly alias: number };
}
export interface View {
  readonly tabs: readonly { readonly key: string }[];
  readonly blocks: readonly Row[];
}

export const number = (value: number, width: number): Buffer => {
  const out = Buffer.alloc(width);
  out.writeUIntBE(value, Math.max(0, width - 6), Math.min(width, 6));
  return out;
};

const varint = (value: number): number[] =>
  value < 128 ? [value] : [(value & 127) | 128, ...varint(value >> 7)];

export const field = (id: number, value: Uint8Array): Buffer =>
  Buffer.concat([Buffer.from([...varint(id), 4, ...varint(value.length)]), value]);

function fields(body: Buffer): Map<number, Buffer> {
  const out = new Map<number, Buffer>();
  let at = 0;
  const next = (): number => {
    let value = 0;
    for (let shift = 0; ; shift += 7) {
      const byte = body[at++] ?? 0;
      value |= (byte & 127) << shift;
      if (byte < 128) return value;
    }
  };
  while (at < body.length) {
    const id = next();
    at++;
    const length = next();
    out.set(id, body.subarray(at, at + length));
    at += length;
  }
  return out;
}

/** Bytes as JSON has keys and digests: base32 in lower case, without padding. */
function base32(bytes: Buffer): string {
  const bits = [...bytes].map((byte) => byte.toString(2).padStart(8, "0")).join("");
  const letters = bits.match(/.{1,5}/g) ?? [];
  return letters.map((five) => LETTERS[Number.parseInt(five.padEnd(5, "0"), 2)]).join("");
}

/** A shell as the server's own terminals are asked for, with no options. */
export const shell = {
  made_by: { creator: "phux.terminal", flavor: "shell" },
  options_digest: base32(createHash("sha256").digest()),
  on_end: "remove",
  reach: "granted",
  borrow: false,
  start: "yes",
};

export class Peer {
  #had: Buffer = Buffer.alloc(0);
  #requests = 0;
  readonly #waiting = new Map<number, (kind: number, got: Map<number, Buffer>) => void>();

  private constructor(readonly socket: Socket) {
    socket.on("data", (bytes) => {
      this.#hear(Buffer.from(bytes));
    });
  }

  /** Greets the server at `path`. `number` is what it calls this client. */
  static async greet(path: string): Promise<{ peer: Peer; number: number }> {
    const peer = new Peer(connect(path));
    const [kind, got] = await peer.#ask(0, HELLO, [
      field(1, Buffer.from("live-check")),
      field(2, number(2, 2)),
      field(3, number(0, 2)),
      field(4, number(0, 2)),
      field(5, Buffer.from(LEGACY_CAPS, "hex")),
    ]);
    if (kind !== HELLO_OK) throw new Failure(`the server refused: ${String(got.get(3))}`);
    return { peer, number: got.get(13)?.readUInt32BE() ?? 0 };
  }

  async view(session: string): Promise<View> {
    const got = await this.#want(SESSION_VIEW, SESSION_READ, [field(4, key(session))]);
    return JSON.parse(String(got.get(4))) as View;
  }

  /** Asks for one change. `terminal` says that it makes one, with no options. */
  async apply(op: object, terminal = false): Promise<{ session?: string }> {
    const name = Buffer.from("v1.launch/1");
    const options = Buffer.concat([number(name.length + 2, 4), number(name.length, 2), name]);
    const got = await this.#want(APPLIED, APPLY, [
      field(4, crypto.getRandomValues(new Uint8Array(16))),
      field(5, Buffer.from(JSON.stringify(op))),
      ...(terminal ? [field(6, options)] : []),
    ]);
    return JSON.parse(String(got.get(4))) as { session?: string };
  }

  close(): void {
    this.socket.destroy();
  }

  async #want(answer: number, kind: number, body: Buffer[]): Promise<Map<number, Buffer>> {
    const request = ++this.#requests;
    const [came, got] = await this.#ask(request, kind, [field(1, number(request, 4)), ...body]);
    if (came !== answer) throw new Failure(`the server refused: ${String(got.get(3))}`);
    return got;
  }

  async #ask(
    request: number,
    kind: number,
    body: Buffer[],
  ): Promise<[number, Map<number, Buffer>]> {
    const all = Buffer.concat(body);
    this.socket.write(Buffer.concat([number(all.length + 1, 4), Buffer.from([kind]), all]));
    return await new Promise((resolve, reject) => {
      const late = setTimeout(() => {
        reject(new Failure("the server of 2.0 did not answer"));
      }, 5000);
      this.#waiting.set(request, (came, got) => {
        clearTimeout(late);
        resolve([came, got]);
      });
    });
  }

  #hear(bytes: Buffer): void {
    this.#had = Buffer.concat([this.#had, bytes]);
    while (this.#had.length >= 4 && this.#had.length >= 4 + this.#had.readUInt32BE()) {
      const end = 4 + this.#had.readUInt32BE();
      const kind = this.#had[4] ?? 0;
      const got = fields(this.#had.subarray(5, end));
      this.#had = this.#had.subarray(end);
      const request = [ERROR, APPLIED, SESSION_VIEW].includes(kind)
        ? (got.get(1)?.readUInt32BE() ?? 0)
        : 0;
      if (request === 0 && kind !== HELLO_OK && kind !== ERROR) continue;
      this.#waiting.get(request)?.(kind, got);
      this.#waiting.delete(request);
    }
  }
}

/** The 16 bytes of a key, which JSON has as base32. */
function key(text: string): Buffer {
  let bits = 0n;
  for (const letter of text) bits = (bits << 5n) | BigInt(LETTERS.indexOf(letter));
  return Buffer.from((bits >> 2n).toString(16).padStart(32, "0"), "hex");
}
