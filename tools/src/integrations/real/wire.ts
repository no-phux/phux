// A client of protocol 2 on a socket, made from the published schema alone: a
// message is an object with the fields that the schema names.
import { once } from "node:events";
import { readFileSync } from "node:fs";
import { connect, type Socket } from "node:net";
import { repoPath } from "../../lib/repo.ts";

interface Field {
  readonly id: number;
  readonly name: string;
  readonly type: string;
}
interface Shape {
  readonly name: string;
  readonly type_byte: string;
  readonly from: string;
  readonly fields: readonly Field[];
}
interface Schema {
  readonly version: string;
  readonly messages: readonly Shape[];
  readonly choices: Readonly<Record<string, readonly { byte: number; name: string }[]>>;
}
/** What a creator says in a format of its own. */
export interface Opaque {
  readonly format: string;
  readonly text: string;
}
/** The fields of a message, by their names. */
export type Fields = Readonly<Record<string, unknown>>;
export interface Message extends Fields {
  readonly name: string;
}

const schema = JSON.parse(readFileSync(repoPath("docs/spec/wire-schema-2.json"), "utf8")) as Schema;
const sent = new Map(
  schema.messages.filter((one) => one.from === "client").map((one) => [one.name, one]),
);
const heard = new Map(
  schema.messages
    .filter((one) => one.from.startsWith("server, to a client"))
    .map((one) => [Number(one.type_byte), one]),
);

/** Of a value: always in this wire form, its length before it. */
const SIZED = 4;
/** What a 1.x client that can do nothing special sent; each `HELLO` still has it. */
const LEGACY = Buffer.from("00010000000000000000000000000000000000000004000000100000", "hex");
const LETTERS = "abcdefghijklmnopqrstuvwxyz234567";

/** The 16 bytes of a key that is written in 26 letters. */
function keyBytes(key: string): Buffer {
  const bits = Array.from(key, (letter) => LETTERS.indexOf(letter).toString(2).padStart(5, "0"));
  const bytes = bits.join("").match(/.{8}/g) ?? [];
  return Buffer.from(bytes.map((byte) => Number.parseInt(byte, 2)));
}

function numberBytes(value: number, size: number): Buffer {
  const bytes = Buffer.alloc(size);
  bytes.writeUIntBE(value, Math.max(0, size - 6), Math.min(size, 6));
  return bytes;
}

const short = (text: string) =>
  Buffer.concat([numberBytes(Buffer.byteLength(text), 2), Buffer.from(text)]);

const NUMBERS: Readonly<Record<string, number>> = { u8: 1, flag: 1, u16: 2, u32: 4, u64: 8 };
const WRITES: Readonly<Record<string, (value: never) => Buffer>> = {
  text: (value: string) => Buffer.from(value),
  data: (value: Buffer) => value,
  key: (value: string | Buffer) => (typeof value === "string" ? keyBytes(value) : value),
  block: ({ host, block }: { host: string; block: string }) =>
    Buffer.concat([keyBytes(host), keyBytes(block)]),
  stream: (value: Buffer) => value,
  list: (value: readonly string[]) => Buffer.concat(value.map(short)),
  opaque: ({ format, text }: Opaque) => Buffer.concat([short(format), Buffer.from(text)]),
};

function write(type: string, value: unknown): Buffer {
  const size = NUMBERS[type];
  if (size !== undefined) return numberBytes(Number(value), size);
  const choice = schema.choices[type]?.find((one) => one.name === value);
  if (choice !== undefined) return Buffer.from([choice.byte]);
  const writes = WRITES[type];
  return writes === undefined ? Buffer.from(JSON.stringify(value)) : writes(value as never);
}

function read(type: string, bytes: Buffer): unknown {
  const size = NUMBERS[type];
  if (size !== undefined) return Number(`0x${bytes.toString("hex")}`);
  const choices = schema.choices[type];
  if (choices !== undefined) return choices.find((one) => one.byte === bytes[0])?.name;
  if (type === "text") return bytes.toString();
  if (type === "opaque") {
    const end = 2 + bytes.readUInt16BE();
    return { format: bytes.toString("utf8", 2, end), text: bytes.toString("utf8", end) };
  }
  // Those that no step looks into stay as they are.
  if (type in WRITES || type === "size" || type === "ErrorCode") return bytes;
  return JSON.parse(bytes.toString());
}

function varint(value: number): Buffer {
  const bytes: number[] = [];
  for (let rest = value; ; rest >>>= 7) {
    if (rest < 0x80) return Buffer.from([...bytes, rest]);
    bytes.push((rest & 0x7f) | 0x80);
  }
}

/** The number at `at`, and where the next thing is. */
function varintAt(bytes: Buffer, at: number): [number, number] {
  let value = 0;
  for (let next = at, shift = 0; ; next += 1, shift += 7) {
    const byte = bytes[next] ?? 0;
    value |= (byte & 0x7f) << shift;
    if (byte < 0x80) return [value, next + 1];
  }
}

export function encode(name: string, fields: Fields): Buffer {
  const shape = sent.get(name);
  if (shape === undefined) throw new Error(`no client sends ${name}`);
  const parts = shape.fields.flatMap((field) => {
    if (fields[field.name] === undefined) return [];
    const value = write(field.type, fields[field.name]);
    return [varint(field.id), Buffer.from([SIZED]), varint(value.length), value];
  });
  const body = Buffer.concat([Buffer.from([Number(shape.type_byte)]), ...parts]);
  return Buffer.concat([numberBytes(body.length, 4), body]);
}

function decode(body: Buffer): Message {
  const shape = heard.get(body[0] ?? 0);
  if (shape === undefined) return { name: `message ${body[0]}` };
  const message: Record<string, unknown> & { name: string } = { name: shape.name };
  for (let at = 1; at < body.length;) {
    const [id, form] = varintAt(body, at);
    const [length, begin] = varintAt(body, form + 1);
    at = begin + length;
    const field = shape.fields.find((one) => one.id === id);
    if (field !== undefined) message[field.name] = read(field.type, body.subarray(begin, at));
  }
  return message;
}

/** What the server said instead of an answer. */
export class Refused extends Error {
  /** The stable word for why, such as `not_allowed`. */
  readonly reason: string | undefined;
  constructor(readonly said: Message) {
    super(String(said["message"]));
    this.reason = (said["refusal"] as { reason?: string } | undefined)?.reason;
  }
}

interface Asked {
  readonly parts: Message[];
  readonly resolve: (parts: Message[]) => void;
  readonly reject: (why: Error) => void;
}

/** One client. */
export class Wire {
  /** All that came, as it came. */
  readonly bytes: Buffer[] = [];
  /** Hears each message that answers nothing it asked, in order. */
  onMessage: (message: Message) => void = () => {};
  host = "";
  private rest: Buffer = Buffer.alloc(0);
  private readonly asked = new Map<number, Asked>();
  private last = 0;

  private constructor(private readonly socket: Socket) {
    socket.on("data", (some: Buffer) => this.take(some));
    // Hanging up is the server's right; who waits for an answer is told.
    socket.on("error", () => {});
    socket.on("close", () => {
      for (const { reject } of this.asked.values()) reject(new Error("the server hung up"));
      this.asked.clear();
    });
  }

  static async open(path: string, onlyLooks = false): Promise<Wire> {
    const socket = connect(path);
    await once(socket, "connect");
    const wire = new Wire(socket);
    const [major, minor, patch] = schema.version.split(".").map(Number);
    const welcome = new Promise<Message>((resolve) => {
      wire.onMessage = resolve;
    });
    const hello = { client_name: "the chat's proof", major, minor, patch, legacy: LEGACY };
    wire.send("HELLO", { ...hello, ...(onlyLooks && { only_looks: true }) });
    const { name } = await welcome;
    if (name !== "HELLO_OK") throw new Error(`no welcome: ${name}`);
    wire.onMessage = () => {};
    const [view] = await wire.ask("HOST_READ", {});
    wire.host = (view!["view"] as { host: string }).host;
    return wire;
  }

  get isOpen(): boolean {
    return !this.socket.destroyed;
  }

  close(): void {
    this.socket.destroy();
  }

  send(name: string, fields: Fields): void {
    this.socket.write(encode(name, fields));
  }

  /** Ask, and get all parts of the answer. Throws {@link Refused}. */
  ask(name: string, fields: Fields): Promise<Message[]> {
    const request_id = ++this.last;
    return new Promise((resolve, reject) => {
      this.asked.set(request_id, { parts: [], resolve, reject });
      this.send(name, { request_id, ...fields });
    });
  }

  private take(some: Buffer): void {
    this.bytes.push(some);
    this.rest = Buffer.concat([this.rest, some]);
    while (this.rest.length >= 4) {
      const end = 4 + this.rest.readUInt32BE();
      if (this.rest.length < end) return;
      const body = this.rest.subarray(4, end);
      this.rest = this.rest.subarray(end);
      this.hear(decode(body));
    }
  }

  private hear(message: Message): void {
    const id = Number(message["request_id"]);
    const asked = this.asked.get(id);
    // An answer is told too: the first part of a view comes right behind it.
    this.onMessage(message);
    if (asked === undefined) return;
    asked.parts.push(message);
    if (message["more"] === 1) return;
    this.asked.delete(id);
    if (message.name === "ERROR") asked.reject(new Refused(message));
    else asked.resolve(asked.parts);
  }
}
