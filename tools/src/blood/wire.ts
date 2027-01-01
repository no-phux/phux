// Protocol 2 in Blood, made from docs/spec/wire-schema-2.json: `blood/wire/made`. What no schema says stands beside
// it in `blood/wire`, written by hand.
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { isCopied, key, records } from "./wire-records.ts";
import { docOf, type Field, ident, type Message, pascal, type Schema } from "./wire-schema.ts";

const SCHEMA = join(ROOT, "docs/spec/wire-schema-2.json");
const MADE = join(ROOT, "blood/wire/made");
const COMMAND = "bun tools/main.ts blood-wire";
/** No file of Blood may be larger than 20,000 bytes. */
const LIMIT = 19_000;
/** `Fields` in blood/wire/frame.blood has room for ids below this. */
const IDS = 32;

/** Who sends a message, the enum of all of those, and where the Rust has them. */
const SETS = [
  { from: "client", set: "FromClient", place: "client" },
  { from: "creator", set: "FromCreator", place: "creator" },
  { from: "server, to a client", set: "ToClient", place: "server" },
  { from: "server, to a creator", set: "ToCreator", place: "creator" },
] as const;

/** What the Rust calls a type, where Blood has another name for it. */
const RUST: Readonly<Record<string, string>> = {
  String: "str",
  Text: "str",
  Data: "Vec<u8>",
  "Vec<String>": "Vec<str>",
  CompressionSet: "u8",
  Caller: "u32",
  Scale: "u16",
};

/** The type of Blood that holds a field of a message, without its `Option`. */
function fieldType(field: Field, schema: Schema): string {
  if (schema.records[field.type] !== undefined) {
    const name = pascal(field.type);
    if (field.rust.includes("Open<")) return `Open<${name}>`;
    return field.rust.includes("Written<") ? `Written<${name}>` : name;
  }
  const bare = field.rust.replace(/^Option<(.*)>$/, "$1").replace(/^Box<(.*)>$/, "$1");
  return RUST[bare] ?? bare;
}

/** About what its fields take as values. Blood asks that nothing above 64 bytes is copied in silence. */
const bytesOf = (one: Message, schema: Schema): number =>
  one.fields
    .map((field) => {
      const type = fieldType(field, schema);
      const isKey = type.endsWith("Key") || type.endsWith("Id") || type === "TypedToken";
      const size = type === "BlockRef" || type === "Secret" ? 32 : isKey ? 16 : 8;
      return field.required ? size : size + 8;
    })
    .reduce((sum, size) => sum + size, 0);

function message(one: Message, place: string, schema: Schema): string {
  const name = `${place}.${one.rust}`;
  const answer = one.answer === undefined ? "" : `/// Answered by \`${one.answer}\`.\n`;
  const fields = one.fields.map((field) => {
    if (field.id >= IDS) throw new Failure(`${one.name}.${field.name}: an id of ${IDS} or more`);
    const type = fieldType(field, schema);
    const held = field.required ? type : `Option<${type}> = .None`;
    return `${docOf(field.doc, "    ")}    pub ${ident(field.name)}: ${held},\n`;
  });
  const copied =
    bytesOf(one, schema) <= 64 &&
    one.fields.every((field) => isCopied(fieldType(field, schema), schema));
  const reads = one.fields.map(
    ({ id, name: field, required }) =>
      `            ${ident(field)}: f.${required ? "must" : "may"}(${id}, "${field}")?,\n`,
  );
  const writes = one.fields.map(
    ({ id, name: field, required }) =>
      `        ${required ? "put_field" : "put_if"}(mut out, ${id}, m.${ident(field)})?\n`,
  );
  const body = fields.length === 0 ? "{}" : `{\n${fields.join("")}}`;
  const made = reads.length === 0 ? "{}" : `{\n${reads.join("")}        }`;
  const puts = writes.length === 0 ? "{ }" : `{\n${writes.join("")}    }`;
  return `/// \`${one.name}\`
${docOf(one.doc)}${answer}@derive(${copied ? "Copy, Eq" : "Eq"})
pub struct ${name} ${body}

impl Message for ${name} {
    fn name() -> str { "${one.name}" }
    fn byte() -> u8 { ${one.type_byte} }
    fn from_fields(f: Fields) -> Self fails { Fault } {
        ${name} ${made}
    }
    fn put_fields(m: Self, mut out: std.bytes.Bytes) fails { Fault } ${puts}
}
`;
}

/** All that one side may send. */
function set(name: string, place: string, from: string, all: readonly Message[]): string {
  const row = (line: (one: Message) => string): string =>
    all.map((one) => `${line(one)}\n`).join("");
  return `/// Any message from a ${from}.
@derive(Eq)
pub enum ${name} {
${row(({ rust }) => `    ${rust}(${place}.${rust}),`)}}

/// What the schema calls it: \`VIEW_OPEN\`.
pub fn ${name}.name(m: ${name}) -> str {
    match m {
${row(({ rust, name: wire }) => `        .${rust}(_) => "${wire}",`)}    }
}

/// Appends it to \`out\` as one frame. On a fault \`out\` is as it was.
pub fn ${name}.encode(m: ${name}, mut out: std.bytes.Bytes) fails { Fault } {
    match m {
${row(({ rust }) => `        .${rust}(x) => encode(x, mut out)?,`)}    }
}

/// The \`byte\` message with these fields. \`.None\` when there is no such message here.
pub fn ${name}.from_body(byte: u8, body: [u8]) -> Option<${name}> fails { Fault } {
    .Some(match byte {
${row(({ rust, type_byte }) => `        ${type_byte} => .${rust}(message(body)?),`)}        _ => return .None,
    })
}
`;
}

/** Numbers with names, where one that nobody knows keeps its number. */
function numbers(
  name: string,
  type: string,
  doc: string,
  all: readonly { name: string; byte: number; doc?: string }[],
): string {
  return `${docOf(doc)}@derive(Copy, Eq, Show)
pub enum ${name} {
${all.map((one) => `${docOf(one.doc, "    ")}    ${one.name},\n`).join("")}    /// One that this build does not know.
    Other(${type}),
}

pub fn ${name}.number(x: ${name}) -> ${type} {
    match x {
${all.map((one) => `        .${one.name} => ${one.byte},\n`).join("")}        .Other(n) => n,
    }
}

pub fn ${name}.from_number(n: ${type}) -> ${name} {
    match n {
${all.map((one) => `        ${one.byte} => .${one.name},\n`).join("")}        _ => .Other(n),
    }
}

impl Value for ${name} {
    fn take(bytes: [u8], name: str) -> Self fails { Fault } { ${name}.from_number(taken<${type}>(bytes, name)?) }
    fn put(x: Self, mut out: std.bytes.Bytes) fails { Fault } { x.number().put(mut out)? }
}
`;
}

const byNumber = (all: Readonly<Record<string, number>>): { name: string; byte: number }[] =>
  Object.entries(all)
    .map(([name, byte]) => ({ name, byte }))
    .toSorted((left, right) => left.byte - right.byte);

/** Files of at most `LIMIT` bytes, called `name_1` and on. */
function files(name: string, items: readonly string[]): [string, string][] {
  const head = `/// Made by \`${COMMAND}\` from docs/spec/wire-schema-2.json. Do not change it by hand.\nnamespace wire\n`;
  const all: string[] = [];
  let now = head;
  for (const item of items) {
    if (Buffer.byteLength(now) + Buffer.byteLength(item) + 1 > LIMIT && now !== head) {
      all.push(now);
      now = head;
    }
    now += `\n${item}`;
  }
  return [...all, now].map((text, i) => [`${name}_${i + 1}.blood`, text]);
}

/** Every file of `blood/wire/made` by its name. */
export function make(schema: Schema): Map<string, string> {
  const { scalars, records: rows } = records(schema);
  const keys = new Set(
    schema.messages
      .flatMap(({ fields }) => fields)
      .filter(({ type, rust }) => type === "key" && !rust.includes("TypedToken"))
      .map((field) => fieldType(field, schema)),
  );
  for (const name of keys) {
    if (schema.records[name] === undefined)
      scalars.push(key(name, `A key that only messages have. See \`${name}\` in the Rust.`));
  }
  const words = Object.entries(schema.choices).map(([name, all]) =>
    numbers(name, "u8", `A choice of one byte.`, all),
  );
  words.push(
    numbers(
      "ErrorCode",
      "u16",
      "What kind of failure an `ERROR` is.",
      byNumber(schema.error_codes),
    ),
    numbers("DetachReason", "u8", "Why a `DETACHED` ends it.", byNumber(schema.detach_reasons)),
  );
  const sets = SETS.flatMap(({ from, set: name, place }) => {
    const all = schema.messages.filter((one) => one.from === from);
    const side = name.replace(/^(From|To)/, (way) => `${way.toLowerCase()}_`).toLowerCase();
    return files(side, [
      set(name, place, from, all),
      ...all.map((one) => message(one, place, schema)),
    ]);
  });
  const made = [
    ...files("scalars", scalars),
    ...files("choices", words),
    ...files("records", rows),
    ...sets,
  ];
  for (const [name, text] of made)
    if (Buffer.byteLength(text) > 20_000) throw new Failure(`${name} is over 20,000 bytes`);
  return new Map(made);
}

const schemaNow = (): Schema => JSON.parse(readFileSync(SCHEMA, "utf8")) as Schema;

/** The names of files that are not what the schema gives. */
export function stale(): string[] {
  const made = make(schemaNow());
  const there = existsSync(MADE) ? readdirSync(MADE) : [];
  const gone = there.filter((name) => !made.has(name));
  const other = [...made].filter(
    ([name, text]) => !there.includes(name) || readFileSync(join(MADE, name), "utf8") !== text,
  );
  return [...gone, ...other.map(([name]) => name)];
}

export function wire(isCheck: boolean): number {
  const old = stale();
  if (isCheck) {
    if (old.length === 0) return 0;
    throw new Failure(
      `blood/wire/made is not what the schema gives (${old.join(", ")}): run \`${COMMAND}\``,
    );
  }
  const made = make(schemaNow());
  mkdirSync(MADE, { recursive: true });
  for (const name of old) {
    const text = made.get(name);
    if (text === undefined) rmSync(join(MADE, name));
    else writeFileSync(join(MADE, name), text);
  }
  status("ok", `blood/wire/made: ${made.size} files, ${old.length} of them new`);
  return 0;
}
