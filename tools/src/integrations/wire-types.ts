// The Rust CLI documents as TypeScript types, for the integration runtime's
// conformance test (integrations/runtime/test/wire.test.ts).
//
// The source is the MCP catalog golden: the output schemas of these tools, made from
// the types of the documents and checked against `phux mcp --schema`. Each tool's
// document is one type, whole, so it does not matter how a schema is divided.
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
export const TOOLS = [
  "phux_agent_emit",
  "phux_agent_session_close",
  "phux_agent_session_open",
  "phux_ask",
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
/** What a schema of these documents may say; any other word is refused, not ignored. */
const KEYWORDS = new Set([
  "$ref",
  "$defs",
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

/** The TypeScript type that a JSON Schema describes. `defs` are those that it may refer to. */
export function typeOf(schema: Schema, defs: Schema = {}): string {
  const unknown = Object.keys(schema).find((key) => !KEYWORDS.has(key));
  if (unknown !== undefined) throw new Failure(`unsupported JSON Schema keyword ${unknown}`);
  const ref = schema["$ref"];
  if (typeof ref === "string") {
    const { [ref.replace(/^#\/\$defs\//, "")]: one, ...others } = defs;
    // One that refers to itself is found here too.
    if (one === undefined) throw new Failure(`nothing is called ${ref}`);
    return typeOf(one as Schema, others);
  }
  if ("const" in schema) return JSON.stringify(schema["const"]);
  if (Array.isArray(schema["enum"]))
    return schema["enum"].map((value) => JSON.stringify(value)).join(" | ");
  const variants = schema["oneOf"] ?? schema["anyOf"];
  if (Array.isArray(variants))
    return variants.map((variant) => typeOf(variant as Schema, defs)).join(" | ");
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
          const item = typeOf((schema["items"] ?? {}) as Schema, defs);
          return `readonly ${/[ |]/.test(item) ? `(${item})` : item}[]`;
        }
        case "object":
          return objectOf(schema, defs);
        default:
          throw new Failure(`unsupported JSON Schema type ${type}`);
      }
    })
    .join(" | ");
}

function objectOf(schema: Schema, defs: Schema): string {
  const properties = schema["properties"] as Record<string, Schema> | undefined;
  if (properties === undefined) return "Record<string, unknown>";
  const required = new Set(schema["required"] as string[] | undefined);
  const fields = Object.entries(properties).map(
    ([name, property]) =>
      `  readonly ${name}${required.has(name) ? "" : "?"}: ${typeOf(property, defs).replaceAll("\n", "\n  ")};`,
  );
  return `{\n${fields.join("\n")}\n}`;
}

/** What a tool that changes something may answer besides its document, for a call in the background. */
const isReceipt = (schema: Schema): boolean =>
  Array.isArray(schema["required"]) && schema["required"].includes("operation_id");

/** The type of what the tool's command prints. */
function document(tool: string, output: Schema): string {
  const variants = (output["anyOf"] as Schema[] | undefined) ?? [output];
  const documents = variants.filter((variant) => !isReceipt(variant));
  if (!documents.some((one) => "type" in one || "anyOf" in one))
    throw new Failure(`${CATALOG} does not say what ${tool} answers`);
  return documents.map((one) => typeOf(one, (output["$defs"] ?? {}) as Schema)).join(" | ");
}

/** `phux_tree_wait` as `TreeWait`. */
const nameOf = (tool: string): string =>
  tool.replace(/^phux/, "").replace(/_(.)/g, (_, letter: string) => letter.toUpperCase());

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

/** The generated module: the document of each tool. */
export function renderWireTypes(catalog = readFileSync(repoPath(CATALOG), "utf8")): string {
  const tools = catalogTools(catalog);
  return [
    `// @generated by \`bun tools/main.ts runtime-wire-gen\` from ${CATALOG}. Do not edit.`,
    "",
    ...TOOLS.map((tool) => {
      const output = (tools.get(tool)?.["outputSchema"] ?? {}) as Schema;
      return `export type ${nameOf(tool)} = ${document(tool, output)};\n`;
    }),
  ].join("\n");
}

/** The MCP tools the runtime's native tools mirror; each picks a subset of the arguments. */
const INPUT_TOOLS = [
  "phux_agent_list",
  "phux_agent_prompt",
  "phux_agent_wait",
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
