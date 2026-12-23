// The Rust CLI documents as TypeScript types, for the integration runtime's
// conformance test (integrations/runtime/test/wire.test.ts).
//
// The source is the MCP catalog golden: every tool's output schema, generated
// from the typed Rust document and byte-checked against `phux-mcp --schema`.
// The runtime's parsers stay hand-written projections (narrower, version-gated,
// tolerant of older servers); the test holds each projection to these types,
// so a renamed, retyped or widened Rust field fails `tsc` instead of a user.
//
// The same golden supplies the input schemas of the runtime's native tools
// (integrations/runtime/src/tools.ts), so they keep MCP's argument names.
import { readFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { repoPath } from "../lib/repo.ts";

const CATALOG = "crates/phux-mcp/tests/golden/catalog.json";
export const WIRE_TYPES = "integrations/runtime/test/wire.generated.ts";
export const MCP_INPUTS = "integrations/runtime/src/mcp-inputs.generated.ts";
/** The tools whose output documents the runtime parses. */
const TOOLS = [
  "phux_agent_emit",
  "phux_agent_session_close",
  "phux_agent_session_open",
  "phux_ask",
  "phux_documents",
  "phux_insert_pane",
  "phux_launch",
  "phux_ls",
  "phux_move_pane",
  "phux_new",
  "phux_resource_wait",
  "phux_run",
  "phux_snapshot",
  "phux_spawn",
  "phux_surface_snapshot",
  "phux_swap_pane",
  "phux_tree_snapshot",
  "phux_tree_wait",
];
/** The keywords schemars writes for these documents; any other is refused, not ignored. */
const KEYWORDS = new Set([
  "$ref",
  "const",
  "enum",
  "oneOf",
  "anyOf",
  "type",
  "items",
  "properties",
  "required",
  "$schema",
  "title",
  "description",
  "default",
  "minimum",
  "maximum",
  "format",
]);

type Schema = Record<string, unknown>;

/** The TypeScript type a schemars-generated JSON Schema describes. */
export function typeOf(schema: Schema): string {
  const unknown = Object.keys(schema).find((key) => !KEYWORDS.has(key));
  if (unknown !== undefined) throw new Failure(`unsupported JSON Schema keyword ${unknown}`);
  const ref = schema["$ref"];
  if (typeof ref === "string") return ref.replace(/^#\/\$defs\//, "");
  if ("const" in schema) return JSON.stringify(schema["const"]);
  if (Array.isArray(schema["enum"]))
    return schema["enum"].map((value) => JSON.stringify(value)).join(" | ");
  const variants = schema["oneOf"] ?? schema["anyOf"];
  if (Array.isArray(variants))
    return variants.map((variant) => typeOf(variant as Schema)).join(" | ");
  const types = [schema["type"] ?? []].flat() as string[];
  if (types.length === 0) return "unknown";
  return types
    .map((type) => {
      switch (type) {
        case "string":
        case "boolean":
        case "null":
          return type;
        case "integer":
        case "number":
          return "number";
        case "array": {
          const item = typeOf((schema["items"] ?? {}) as Schema);
          return `readonly ${/[ |]/.test(item) ? `(${item})` : item}[]`;
        }
        case "object":
          return objectOf(schema);
        default:
          throw new Failure(`unsupported JSON Schema type ${type}`);
      }
    })
    .join(" | ");
}

function objectOf(schema: Schema): string {
  const properties = schema["properties"] as Record<string, Schema> | undefined;
  if (properties === undefined) return "Record<string, unknown>";
  const required = new Set(schema["required"] as string[] | undefined);
  const fields = Object.entries(properties).map(
    ([name, property]) =>
      `  readonly ${name}${required.has(name) ? "" : "?"}: ${typeOf(property)};`,
  );
  return `{\n${fields.join("\n")}\n}`;
}

/**
 * A mutating tool's output is `anyOf [document, adapter receipt]`; the document is the titled one.
 * The definitions it references stay on the wrapper.
 */
function document(output: Schema): Schema {
  const variants = output["anyOf"] as Schema[] | undefined;
  const titled = variants?.find((variant) => typeof variant["title"] === "string");
  if (titled === undefined) return output;
  return output["$defs"] === undefined ? titled : { ...titled, $defs: output["$defs"] };
}

function catalogTools(catalog: string): Map<unknown, Schema> {
  return new Map(
    catalog
      .trim()
      .split("\n")
      .map((line) => {
        const tool = JSON.parse(line) as Schema;
        return [tool["name"], tool] as const;
      }),
  );
}

/** The generated module: each tool's document and its definitions. */
export function renderWireTypes(catalog = readFileSync(repoPath(CATALOG), "utf8")): string {
  const tools = new Map(
    [...catalogTools(catalog)].map(([name, tool]) => [
      name,
      document(tool["outputSchema"] as Schema),
    ]),
  );
  const declarations = new Map<string, string>();
  const declare = (name: string, schema: Schema) => {
    const declaration = `export type ${name} = ${typeOf(schema)};`;
    if ((declarations.get(name) ?? declaration) !== declaration) {
      throw new Failure(`two documents define ${name} differently`);
    }
    declarations.set(name, declaration);
  };
  for (const tool of TOOLS) {
    const { $defs, title, ...document } = tools.get(tool) ?? {};
    if (typeof title !== "string") throw new Failure(`${CATALOG} has no titled ${tool} output`);
    declare(title, document);
    for (const [name, schema] of Object.entries(($defs ?? {}) as Record<string, Schema>))
      declare(name, schema);
  }
  return [
    `// @generated by \`bun tools/main.ts runtime-wire-gen\` from ${CATALOG}. Do not edit.`,
    "",
    ...[...declarations.keys()].sort().map((name) => `${declarations.get(name)}\n`),
  ].join("\n");
}

/** The MCP tools the runtime's native tools mirror; each picks a subset of the arguments. */
const INPUT_TOOLS = [
  "phux_agent_list",
  "phux_agent_prompt",
  "phux_agent_wait",
  "phux_documents",
  "phux_ls",
  "phux_new",
  "phux_paste",
  "phux_resource_wait",
  "phux_run",
  "phux_send_keys",
  "phux_snapshot",
  "phux_spawn",
  "phux_status",
  "phux_surface_snapshot",
  "phux_tree_snapshot",
  "phux_tree_wait",
  "phux_wait",
];

/** The generated module: each mirrored tool's MCP argument schemas, by name. */
export function renderMcpInputs(catalog = readFileSync(repoPath(CATALOG), "utf8")): string {
  const tools = catalogTools(catalog);
  const inputs = Object.fromEntries(
    INPUT_TOOLS.map((name) => {
      const properties = (tools.get(name)?.["inputSchema"] as Schema | undefined)?.["properties"];
      if (properties === undefined) throw new Failure(`${CATALOG} has no ${name} input properties`);
      return [name, properties];
    }),
  );
  return [
    `// @generated by \`bun tools/main.ts runtime-wire-gen\` from ${CATALOG}. Do not edit.`,
    "",
    `export const MCP_INPUTS = ${JSON.stringify(inputs, null, 2)} as const;`,
    "",
  ].join("\n");
}
