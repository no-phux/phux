// The records of protocol 2 in Blood: what each holds, and how it is read and written as JSON.
import { Failure } from "../lib/command.ts";
import {
  docOf,
  ident,
  inOpen,
  inOption,
  isKept,
  KEY,
  pascal,
  refOf,
  type Schema,
  type Shape,
  snake,
  typeOf,
} from "./wire-schema.ts";

/** Records with a rule that no shape shows: `check_stack` and such in blood/wire/names.blood. */
const CHECKED = new Set(["Share", "Stack"]);
/** Of these, `several` may not be in itself again. */
const SEVERAL = new Set(["AskForm", "Reply"]);

/** Every record that stands somewhere as a choice nobody may know. */
export function openedIn(schema: Schema): Set<string> {
  const opened = new Set<string>();
  const walk = (node: unknown): void => {
    if (typeof node !== "object" || node === null) return;
    const open = inOpen(node as Shape);
    const name = open === undefined ? undefined : refOf(open);
    if (name !== undefined) opened.add(name);
    Object.values(node).forEach(walk);
  };
  walk(schema.records);
  for (const field of schema.messages.flatMap((one) => one.fields))
    if (field.rust.includes("Open<")) opened.add(field.type);
  return opened;
}

/** `value` of the schema as Blood. */
function literal(shape: Shape, value: unknown, schema: Schema): string {
  const open = inOpen(shape);
  if (open !== undefined) return `.Known(${literal(open, value, schema)})`;
  if (value === null) return ".None";
  const option = inOption(shape);
  if (option !== undefined) return `.Some(${literal(option, value, schema)})`;
  const ref = refOf(shape);
  const target = ref === undefined ? undefined : schema.records[ref];
  if (target !== undefined) {
    if (typeof value === "string") return `.${pascal(value)}`;
    if (typeof value !== "object") throw new Failure(`no literal for ${JSON.stringify(value)}`);
    const members = Object.entries(value as Record<string, unknown>).map(
      ([name, one]) => `${ident(name)}: ${literal(target.properties?.[name] ?? {}, one, schema)}`,
    );
    return `${pascal(ref ?? "")} { ${members.join(", ")} }`;
  }
  if (Array.isArray(value)) {
    const items = value.map((one) => literal(shape.items ?? {}, one, schema));
    return `[${items.join(", ")}]`;
  }
  if (typeof value === "object") return "std.BTreeMap.new()";
  return JSON.stringify(value);
}

/** Types of Blood that are copied, not moved. Those of the records are in `isCopied`. */
const COPIED = new Set(
  "u8 u16 u32 i32 u64 bool Digest Secret StreamId TypedToken ErrorCode DetachReason".split(" "),
);

/** Whether all of it is values that are copied. */
export function isCopied(type: string, schema: Schema): boolean {
  const option = /^(?:Option|Open)<(.*)>$/.exec(type)?.[1];
  // An `Open` one may hold text.
  if (option !== undefined) return type.startsWith("Option<") && isCopied(option, schema);
  if (COPIED.has(type) || schema.choices[type] !== undefined) return true;
  const row = Object.entries(schema.records).find(([name]) => pascal(name) === type)?.[1];
  if (row === undefined) return false;
  if (row.type === "string") return row.pattern === KEY;
  if (row.type === "integer") return true;
  if (row.oneOf === undefined) return isCopiedStruct(row, schema);
  return row.oneOf.every((one) => {
    const inside = Object.values(one.properties ?? {})[0];
    if (one.const !== undefined || inside === undefined) return one.const !== undefined;
    if (inside.properties !== undefined) return isCopiedStruct(inside, schema);
    return isCopied(typeOf(inside), schema);
  });
}

/** One that keeps unknown fields holds text. */
const isCopiedStruct = (owner: Shape, schema: Schema): boolean =>
  owner.additionalProperties === false &&
  partsOf(owner, schema).every((part) => isCopied(part.type, schema));

/** What a field that is not there stands for. `undefined` when it has to be there. */
function absent(name: string, shape: Shape, owner: Shape, schema: Schema): string | undefined {
  if (owner.required?.includes(name)) return undefined;
  if (inOption(shape) !== undefined) return ".None";
  if (shape.default !== undefined) return literal(shape, shape.default, schema);
  if (shape.type === "array") return "[]";
  if (shape.type === "boolean") return "false";
  if (typeOf(shape) === "Raw") return ".None";
  throw new Failure(`${name} may be absent, and the schema does not say what it is then`);
}

interface Part {
  readonly name: string;
  readonly shape: Shape;
  readonly type: string;
  readonly absent: string | undefined;
  readonly isLeftOut: boolean;
}

function partsOf(owner: Shape, schema: Schema): Part[] {
  const properties = owner.properties ?? {};
  const names = owner["x-order"] ?? Object.keys(properties);
  return names.map((name) => {
    const shape = properties[name];
    if (shape === undefined) throw new Failure(`x-order names ${name}, which is no property`);
    if (name === "extra") throw new Failure("a field is called `extra`, as the unknown ones are");
    const without = absent(name, shape, owner, schema);
    const type = typeOf(shape);
    return {
      name,
      shape,
      type: without === ".None" && !type.startsWith("Option<") ? `Option<${type}>` : type,
      absent: without,
      isLeftOut: owner["x-left-out"]?.includes(name) ?? false,
    };
  });
}

function readPart({ name, shape, type, absent: without }: Part): string {
  const key = JSON.stringify(name);
  const keeps = isKept(shape) ? "_kept" : "";
  const way = (): string => {
    if (without === undefined) return `must${keeps}(${key}, mut r)`;
    if (type.startsWith("Option<")) return `may${keeps}(${key}, mut r)`;
    return `or${keeps}(${key}, ${without}, mut r)`;
  };
  const read = `o.${way()}?`;
  return shape.uniqueItems === true ? `sorted(${read})` : read;
}

function writePart({ name, type, absent: without, isLeftOut }: Part): string {
  const [key, value] = [JSON.stringify(name), `x.${ident(name)}`];
  const plain = `member(mut out, ${key}, ${value})`;
  if (!isLeftOut) return plain;
  if (type.startsWith("Option<")) return `member_if(mut out, ${key}, ${value})`;
  if (without === "[]") return `if !${value}.is_empty() { ${plain} }`;
  if (without === "false") return `if ${value} { ${plain} }`;
  return `if ${value} != ${without} { ${plain} }`;
}

/** An object as a struct. `doc` has its lines already. */
function struct(name: string, owner: Shape, doc: string, schema: Schema): string {
  const parts = partsOf(owner, schema);
  const isClosed = owner.additionalProperties === false;
  const fields = parts.map(({ name: field, shape, type, absent: without }) => {
    const value = without === undefined ? "" : ` = ${without}`;
    return `${docOf(shape.description, "    ")}    pub ${ident(field)}: ${type}${value},\n`;
  });
  if (!isClosed)
    fields.push("    /// Fields that this build does not know.\n    pub extra: Vec<Extra> = [],\n");
  const known = `[${parts.map((part) => JSON.stringify(part.name)).join(", ")}]`;
  const others =
    owner.additionalProperties === true ? `o.others(${known})` : `o.odd(${known}, mut r)`;
  const reads = parts.map((part) => `            ${ident(part.name)}: ${readPart(part)},\n`);
  if (!isClosed) reads.push(`            extra: ${others},\n`);
  const writes = parts.map((part) => `        ${writePart(part)}\n`);
  if (!isClosed) writes.push("        others(mut out, x.extra)\n");
  const made = `${name} {\n${reads.join("")}        }\n`;
  const checked = CHECKED.has(name)
    ? `let made = ${made}        if check_${snake(name)}(made) is .Some(why) { fail no("${name}", why) }\n        made\n`
    : made;
  return `${doc}@derive(${isCopiedStruct(owner, schema) ? "Copy, Eq" : "Eq"})
pub struct ${name} {
${fields.join("")}}

impl Part for ${name} {
    fn read(n: std.json.DocNode, mut r: Reader) -> Self fails { Fault } {
        let o = object(n, "${name}")?
${isClosed ? `        o.closed(${known})?\n` : ""}        ${checked}    }
    fn write(x: Self, mut out: std.bytes.Bytes) {
        out.push_byte('{')
${writes.join("")}        out.push_byte('}')
    }
}
`;
}

/** A list of choices as an enum. What a choice holds gets a struct of its own. */
function choices(name: string, owner: Shape, isOpened: boolean, schema: Schema): string[] {
  const structs: string[] = [];
  const all = (owner.oneOf ?? []).map((one) => {
    const doc = docOf(one.description, "    ");
    if (one.const !== undefined) return { tag: one.const, doc, type: undefined, isKept: false };
    const [tag, inside] = Object.entries(one.properties ?? {})[0] ?? [];
    if (tag === undefined || inside === undefined)
      throw new Failure(`${name} has a choice that is neither a word nor an object`);
    if ((inside as Shape | true) !== true && inside.properties !== undefined) {
      const type = name + pascal(tag);
      if (schema.records[type] !== undefined) throw new Failure(`two records are called ${type}`);
      structs.push(struct(type, inside, `/// What is in \`${name}.${pascal(tag)}\`.\n`, schema));
      return { tag, doc, type, isKept: false };
    }
    return { tag, doc, type: typeOf(inside), isKept: isKept(inside) };
  });
  const isPlain = all.every((one) => one.type === undefined);
  const cases = all.map(
    ({ tag, doc, type }) => `${doc}    ${pascal(tag)}${type === undefined ? "" : `(${type})`},\n`,
  );
  const reads = all.map(({ tag, type, isKept: keeps }) => {
    if (type === undefined) return `            "${tag}" => { t.alone()?; .${pascal(tag)} },\n`;
    const isSeveral = tag === "several" && SEVERAL.has(name);
    const way = keeps ? "inside_kept" : isSeveral ? "several" : "inside";
    const got = `t.${way}(mut r)?`;
    return `            "${tag}" => .${pascal(tag)}(${got}),\n`;
  });
  const writes = all.map(({ tag, type }) =>
    type === undefined
      ? `            .${pascal(tag)} => std.json.push_str(mut out, "${tag}"),\n`
      : `            .${pascal(tag)}(v) => choice(mut out, "${tag}", v),\n`,
  );
  const knows = `
impl Choice for ${name} {
    fn knows(tag: str) -> bool {
        match tag {
            ${all.map(({ tag }) => `"${tag}"`).join(" | ")} => true,
            _ => false,
        }
    }
}
`;
  const made = `${docOf(owner.description)}@derive(${isPlain ? "Copy, Eq, Show" : isCopied(name, schema) ? "Copy, Eq" : "Eq"})
pub enum ${name} {
${cases.join("")}}

impl Part for ${name} {
    fn read(n: std.json.DocNode, mut r: Reader) -> Self fails { Fault } {
        let t = tagged(n, "${name}")?
        match t.tag {
${reads.join("")}            _ => fail t.unknown(),
        }
    }
    fn write(x: Self, mut out: std.bytes.Bytes) {
        match x {
${writes.join("")}        }
    }
}
${isOpened ? knows : ""}`;
  return [made, ...structs];
}

export function key(name: string, doc: string | undefined): string {
  return `${docOf(doc)}@derive(Copy, Eq, Ord, Hash)
pub struct ${name} { pub hi: u64 = 0, pub lo: u64 = 0 }

/// As records and people write it.
pub fn ${name}.text(k: ${name}) -> str { halves_text(k.hi, k.lo) }

pub fn ${name}.from_text(text: str) -> ${name} fails { Fault } {
    let (hi, lo) = halves_of_text(text, "${name}")?
    ${name} { hi, lo }
}

impl Show for ${name} {
    fn show(x: Self, mut s: str) { s.push(x.text()) }
}

impl Value for ${name} {
    fn take(bytes: [u8], name: str) -> Self fails { Fault } {
        let (hi, lo) = halves(bytes, name)?
        ${name} { hi, lo }
    }
    fn put(x: Self, mut out: std.bytes.Bytes) fails { Fault } { put_halves(mut out, x.hi, x.lo) }
}

impl Part for ${name} {
    fn read(n: std.json.DocNode, mut r: Reader) -> Self fails { Fault } { ${name}.from_text(part(n, mut r)?)? }
    fn write(x: Self, mut out: std.bytes.Bytes) { std.json.push_str(mut out, x.text()) }
}
`;
}

/** A number with a meaning of its own. */
function number(name: string, shape: Shape): string {
  const type = typeOf({ type: "integer", format: shape.format ?? "" });
  const check = CHECKED.has(name)
    ? `        if check_${snake(name)}(number) is .Some(why) { fail no("${name}", why) }\n`
    : "";
  const body = (read: string): string =>
    `{\n        let number = ${read}?\n${check}        ${name} { n: number }\n    }`;
  return `${docOf(shape.description)}@derive(Copy, Eq, Ord, Hash, Show)
pub struct ${name} { pub n: ${type} }

impl Value for ${name} {
    fn take(bytes: [u8], name: str) -> Self fails { Fault } ${body(`taken<${type}>(bytes, name)`)}
    fn put(x: Self, mut out: std.bytes.Bytes) fails { Fault } { x.n.put(mut out)? }
}

impl Part for ${name} {
    fn read(n: std.json.DocNode, mut r: Reader) -> Self fails { Fault } ${body(`part<${type}>(n, mut r)`)}
    fn write(x: Self, mut out: std.bytes.Bytes) { x.n.write(mut out) }
}
`;
}

/** Text that follows a rule. */
function text(name: string, shape: Shape): string {
  return `${docOf(shape.description ?? `A name: see \`check_${snake(name)}\`.`)}@derive(Eq, Ord, Hash, Show)
pub struct ${name} { priv text: str }

pub fn ${name}.new(text: str) -> ${name} fails { Fault } {
    if check_${snake(name)}(text) is .Some(why) { fail no("${name}", why) }
    ${name} { text: text.clone() }
}

pub fn ${name}.text(x: ${name}) -> str { x.text.clone() }

impl Value for ${name} {
    fn take(bytes: [u8], name: str) -> Self fails { Fault } { ${name}.new(taken<str>(bytes, name)?)? }
    fn put(x: Self, mut out: std.bytes.Bytes) fails { Fault } { out.push_str(x.text) }
}

impl Part for ${name} {
    fn read(n: std.json.DocNode, mut r: Reader) -> Self fails { Fault } { ${name}.new(part(n, mut r)?)? }
    fn write(x: Self, mut out: std.bytes.Bytes) { std.json.push_str(mut out, x.text) }
}
`;
}

/** What makes a record a whole field of a message. */
function whole(name: string, schema: Schema): string {
  const limit = schema.record_limits[name];
  if (limit === undefined) return "";
  return `
impl Record for ${name} {
    fn name() -> str { "${name}" }
    fn max_bytes() -> u64 { ${limit} }
    fn is_request() -> bool { ${schema.requests.includes(name)} }
}

impl Value for ${name} {
    fn take(bytes: [u8], name: str) -> Self fails { Fault } { take_record<${name}, ${name}>(bytes)? }
    fn put(x: Self, mut out: std.bytes.Bytes) fails { Fault } { put_record<${name}, ${name}>(x, mut out)? }
}
`;
}

/** Every record, each with what belongs to it. */
export function records(schema: Schema): { scalars: string[]; records: string[] } {
  const opened = openedIn(schema);
  const made: { scalars: string[]; records: string[] } = { scalars: [], records: [] };
  for (const [row, shape] of Object.entries(schema.records)) {
    const name = pascal(row);
    if (shape.type === "string")
      made.scalars.push(shape.pattern === KEY ? key(name, shape.description) : text(name, shape));
    else if (shape.type === "integer") made.scalars.push(number(name, shape));
    else if (shape.oneOf === undefined)
      made.records.push(
        struct(name, shape, docOf(shape.description), schema) + whole(name, schema),
      );
    else {
      const [first = "", ...structs] = choices(name, shape, opened.has(row), schema);
      made.records.push(first + whole(name, schema), ...structs);
    }
  }
  return made;
}
