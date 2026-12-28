/**
 * A dependency-free JSON Schema 2020-12 validator for the keywords phux.tokens.schema.json uses:
 * type, const, enum, pattern, minimum, maximum, minItems, maxItems, items, properties, required,
 * additionalProperties, propertyNames, anyOf, $ref (local #/$defs/...). Anything else throws, so the
 * schema can't silently rely on an unchecked keyword.
 */
const KNOWN = new Set([
  "$schema",
  "$id",
  "$defs",
  "$ref",
  "title",
  "description",
  "type",
  "const",
  "enum",
  "pattern",
  "minimum",
  "maximum",
  "minItems",
  "maxItems",
  "items",
  "properties",
  "required",
  "additionalProperties",
  "propertyNames",
  "anyOf",
]);

type Schema = Record<string, any> | boolean;

function typeOf(v: unknown): string {
  if (v === null) return "null";
  if (Array.isArray(v)) return "array";
  if (typeof v === "number") return Number.isInteger(v) ? "integer" : "number";
  return typeof v;
}

type Keywords = Exclude<Schema, boolean>;

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);

function refuseUnknown(schema: Keywords, path: string): void {
  for (const k of Object.keys(schema))
    if (!KNOWN.has(k)) throw Error(`schema: unsupported keyword ${k} at ${path}`);
}

function typeProblems(schema: Keywords, v: unknown): string[] {
  if (!schema.type) return [];
  const types = ([] as string[]).concat(schema.type);
  const t = typeOf(v);
  if (types.includes(t) || (t === "integer" && types.includes("number"))) return [];
  return [`expected ${types.join("|")}, got ${t}`];
}

function valueProblems(schema: Keywords, v: unknown): string[] {
  const problems: string[] = [];
  if ("const" in schema && !same(schema.const, v))
    problems.push(`expected ${JSON.stringify(schema.const)}`);
  if (schema.enum && !schema.enum.some((e: unknown) => same(e, v)))
    problems.push(`${JSON.stringify(v)} not in enum`);
  return problems;
}

function stringProblems(schema: Keywords, v: string): string[] {
  if (!schema.pattern || new RegExp(schema.pattern, "u").test(v)) return [];
  return [`${JSON.stringify(v)} does not match ${schema.pattern}`];
}

function numberProblems({ minimum, maximum }: Keywords, v: number): string[] {
  const problems: string[] = [];
  if (minimum !== undefined && v < minimum) problems.push(`${v} < ${minimum}`);
  if (maximum !== undefined && v > maximum) problems.push(`${v} > ${maximum}`);
  return problems;
}

function lengthProblems({ minItems, maxItems }: Keywords, v: unknown[]): string[] {
  const problems: string[] = [];
  if (minItems !== undefined && v.length < minItems) problems.push(`fewer than ${minItems} items`);
  if (maxItems !== undefined && v.length > maxItems) problems.push(`more than ${maxItems} items`);
  return problems;
}

/** What `schema` says of `v` itself, without what is inside it. */
function ownProblems(schema: Keywords, v: unknown): string[] {
  const problems = [...typeProblems(schema, v), ...valueProblems(schema, v)];
  if (typeof v === "string") problems.push(...stringProblems(schema, v));
  if (typeof v === "number") problems.push(...numberProblems(schema, v));
  if (Array.isArray(v)) problems.push(...lengthProblems(schema, v));
  return problems;
}

export function validate(root: Record<string, any>, value: unknown): string[] {
  const resolveRef = (ref: string): Schema => {
    const m = /^#\/\$defs\/([\w-]+)$/.exec(ref);
    if (!m || !(m[1]! in (root.$defs ?? {}))) throw Error(`schema: unresolved $ref ${ref}`);
    return root.$defs[m[1]!];
  };

  function objectErrors(schema: Keywords, o: Record<string, unknown>, path: string): string[] {
    const props = schema.properties ?? {};
    const required: string[] = schema.required ?? [];
    const missing = required.filter((k) => !(k in o)).map((k) => `${path}: missing ${k}`);
    const inside = Object.entries(o).flatMap(([k, x]) => [
      ...check(schema.propertyNames ?? true, k, `${path}{${k}}`),
      ...check(k in props ? props[k] : (schema.additionalProperties ?? true), x, `${path}.${k}`),
    ]);
    return [...missing, ...inside];
  }

  function insideErrors(schema: Keywords, v: unknown, path: string): string[] {
    if (Array.isArray(v))
      return v.flatMap((x, i) => check(schema.items ?? true, x, `${path}[${i}]`));
    if (v === null || typeof v !== "object") return [];
    return objectErrors(schema, v as Record<string, unknown>, path);
  }

  function check(schema: Schema, v: unknown, path: string): string[] {
    if (schema === true) return [];
    if (schema === false) return [`${path}: not allowed`];
    refuseUnknown(schema, path);
    const errors = schema.$ref ? check(resolveRef(schema.$ref), v, path) : [];
    errors.push(...ownProblems(schema, v).map((problem) => `${path}: ${problem}`));
    errors.push(...insideErrors(schema, v, path));
    const fits = (s: Schema): boolean => check(s, v, path).length === 0;
    if (schema.anyOf && !schema.anyOf.some(fits)) errors.push(`${path}: matches none of anyOf`);
    return errors;
  }

  return check(root, value, "$");
}
