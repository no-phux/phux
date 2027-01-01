// Whether a document is what a JSON Schema says: the part of it that `@derive(std.JsonSchema)` writes.
import { deepEqual, isTable, list, strings, table, type Table } from "../lib/value.ts";

const IS: Readonly<Record<string, (value: unknown) => boolean>> = {
  array: Array.isArray,
  boolean: (value) => typeof value === "boolean",
  integer: Number.isInteger,
  null: (value) => value === null,
  number: (value) => typeof value === "number",
  object: isTable,
  string: (value) => typeof value === "string",
};
/** What does not say what fits. */
const WORDS = new Set(["default", "description"]);
const RULES = new Set(
  "additionalProperties anyOf const enum items maximum minimum oneOf properties required type".split(
    " ",
  ),
);

/** What of `value` is not as `schema` says, and each field that it does not name. */
export function misfits(schema: Table, value: unknown, at = "$"): string[] {
  const strange = Object.keys(schema).filter((word) => !RULES.has(word) && !WORDS.has(word));
  if (strange.length > 0) return [`${at}: this check does not know ${strange.join(", ")}`];
  const types = typeof schema["type"] === "string" ? [schema["type"]] : strings(schema["type"]);
  if (types.length > 0 && !types.some((type) => IS[type]?.(value) === true))
    return [`${at} is ${JSON.stringify(value).slice(0, 60)}, not ${types.join(" or ")}`];
  return [...amiss(schema, value, at), ...inside(schema, value, at)];
}

function amiss(schema: Table, value: unknown, at: string): string[] {
  const out: string[] = [];
  const said = JSON.stringify(value);
  if ("const" in schema && !deepEqual(schema["const"], value)) out.push(`${at}: ${said}`);
  if ("enum" in schema && !list(schema["enum"]).some((one) => deepEqual(one, value)))
    out.push(`${at}: ${said} is none of those that are named`);
  if (typeof value === "number") {
    const { minimum, maximum } = schema;
    if (typeof minimum === "number" && value < minimum) out.push(`${at}: ${said} < ${minimum}`);
    if (typeof maximum === "number" && value > maximum) out.push(`${at}: ${said} > ${maximum}`);
  }
  const either = list(schema["anyOf"] ?? schema["oneOf"]).map((one) =>
    misfits(table(one), value, at),
  );
  if (either.length > 0 && either.every((one) => one.length > 0)) out.push(...(either[0] ?? []));
  return out;
}

function inside(schema: Table, value: unknown, at: string): string[] {
  if (Array.isArray(value) && "items" in schema)
    return value.flatMap((one, n) => misfits(table(schema["items"]), one, `${at}[${n}]`));
  if (!isTable(value) || !("properties" in schema)) return [];
  const named = table(schema["properties"]);
  const lacks = strings(schema["required"]).filter((name) => !(name in value));
  return [
    ...lacks.map((name) => `${at}.${name} is missing`),
    ...Object.entries(value).flatMap(([name, one]) =>
      name in named
        ? misfits(table(named[name]), one, `${at}.${name}`)
        : [`${at}.${name} is not in the schema`],
    ),
  ];
}
