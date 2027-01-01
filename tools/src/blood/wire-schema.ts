// The parts of docs/spec/wire-schema-2.json that `wire.ts` reads, and what each is called in Blood.
import { Failure } from "../lib/command.ts";

/** A node of a record's JSON Schema. `x-` names are phux's own: the file says what they mean. */
export interface Shape {
  readonly $ref?: string;
  readonly description?: string;
  readonly type?: string | readonly string[];
  readonly format?: string;
  readonly pattern?: string;
  readonly const?: string;
  readonly default?: unknown;
  readonly items?: Shape;
  readonly prefixItems?: readonly Shape[];
  readonly minItems?: number;
  readonly uniqueItems?: boolean;
  readonly anyOf?: readonly Shape[];
  readonly oneOf?: readonly Shape[];
  readonly properties?: Readonly<Record<string, Shape>>;
  readonly additionalProperties?: boolean | Shape;
  readonly required?: readonly string[];
  readonly "x-open"?: boolean;
  readonly "x-kept"?: boolean;
  readonly "x-order"?: readonly string[];
  readonly "x-left-out"?: readonly string[];
}

export interface Field {
  readonly id: number;
  readonly name: string;
  readonly type: string;
  readonly rust: string;
  readonly required: boolean;
  readonly doc: string;
}

export interface Message {
  readonly name: string;
  readonly rust: string;
  readonly type_byte: string;
  readonly from: string;
  readonly answer?: string;
  readonly doc: string;
  readonly fields: readonly Field[];
}

export interface Schema {
  readonly choices: Readonly<
    Record<
      string,
      readonly { readonly name: string; readonly byte: number; readonly doc: string }[]
    >
  >;
  readonly error_codes: Readonly<Record<string, number>>;
  readonly detach_reasons: Readonly<Record<string, number>>;
  readonly messages: readonly Message[];
  readonly record_limits: Readonly<Record<string, number>>;
  readonly requests: readonly string[];
  readonly records: Readonly<Record<string, Shape>>;
}

/** `session_create` and `LayoutNode_Stack` as names of types. */
export const pascal = (name: string): string =>
  name
    .split(/[_-]/)
    .map((word) => word.slice(0, 1).toUpperCase() + word.slice(1))
    .join("");

export const snake = (name: string): string =>
  name.replaceAll(/(?<=[a-z])(?=[A-Z])/g, "_").toLowerCase();

/** Words of Blood that are also names of fields. */
const KEYWORDS = new Set(["view", "requires"]);
export const ident = (name: string): string => (KEYWORDS.has(name) ? `r#${name}` : name);

export const refOf = (shape: Shape): string | undefined => shape.$ref?.replace("#/$defs/", "");

const isNull = (shape: Shape): boolean => shape.type === "null";

/** What is there when it is not null, if it may be null. */
export function inOption(shape: Shape): Shape | undefined {
  if (Array.isArray(shape.type)) {
    const rest = (shape.type as readonly string[]).filter((one) => one !== "null");
    return { ...shape, type: rest[0] ?? "null" };
  }
  return shape.anyOf?.some(isNull) ? shape.anyOf.find((one) => !isNull(one)) : undefined;
}

/** What is in a choice from a list that may grow. */
export const inOpen = (shape: Shape): Shape | undefined =>
  shape["x-open"] === true ? shape.anyOf?.[0] : undefined;

/** Whether what is there keeps unknown fields of its own. */
export function isKept(shape: Shape): boolean {
  const inside = inOption(shape) ?? shape.items;
  return shape["x-kept"] === true || (inside !== undefined && isKept(inside));
}

const INTEGERS: Readonly<Record<string, string>> = {
  uint8: "u8",
  uint16: "u16",
  uint32: "u32",
  uint64: "u64",
  int32: "i32",
};

const DIGEST = "^[a-z2-7]{52}$";
export const KEY = "^[a-z2-7]{26}$";

const isObject = (shape: Shape | boolean | undefined): shape is Shape => typeof shape === "object";

/** The type of Blood that holds it. */
export function typeOf(shape: Shape | true): string {
  if (shape === true || Object.keys(shape).every((key) => key === "description")) return "Raw";
  const ref = refOf(shape);
  if (ref !== undefined) return pascal(ref);
  const open = inOpen(shape);
  if (open !== undefined) return `Open<${typeOf(open)}>`;
  const option = inOption(shape);
  if (option !== undefined) return `Option<${typeOf(option)}>`;
  if (shape.type === "array") return listOf(shape);
  if (shape.type === "object" && isObject(shape.additionalProperties))
    return `std.BTreeMap<str, ${typeOf(shape.additionalProperties)}>`;
  if (shape.type === "string") return shape.pattern === DIGEST ? "Digest" : "str";
  if (shape.type === "boolean") return "bool";
  const integer = INTEGERS[shape.format ?? ""];
  if (shape.type === "integer" && integer !== undefined) return integer;
  throw new Failure(
    `the schema has a shape that wire-schema.ts does not know: ${JSON.stringify(shape)}`,
  );
}

function listOf(shape: Shape): string {
  if (shape.prefixItems !== undefined) return `(${shape.prefixItems.map(typeOf).join(", ")})`;
  const item = typeOf(shape.items ?? {});
  return shape.minItems === undefined ? `Vec<${item}>` : `[${item}; ${shape.minItems}]`;
}

/** `///` lines, without the links that only Rust's documentation has. */
export function docOf(text: string | undefined, indent = ""): string {
  if (text === undefined) return "";
  const plain = text
    .replaceAll(/\[(`[^`]+`)\](?:\([^)]*\))?/g, "$1")
    .replaceAll(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replaceAll("super::", "")
    .replaceAll("::", ".");
  const lines = plain.trim().split("\n");
  return lines.map((line) => `${indent}/// ${line.trim()}`.trimEnd() + "\n").join("");
}
