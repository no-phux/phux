import { expect, test } from "bun:test";
import { renderWireTypes, TOOLS, typeOf } from "./wire-types.ts";

test("schemars shapes become TypeScript types", () => {
  const cursor = { anyOf: [{ $ref: "#/$defs/Cursor" }, { type: "null" }] };
  expect(typeOf(cursor, { Cursor: { type: "string" } })).toBe("string | null");
  expect(() => typeOf(cursor)).toThrow("#/$defs/Cursor");
  expect(typeOf({ type: ["array", "null"], items: { type: "integer", minimum: 0 } })).toBe(
    "readonly number[] | null",
  );
  expect(
    typeOf({ type: "object", properties: { kind: { const: "rgb" } }, required: ["kind"] }),
  ).toBe('{\n  readonly kind: "rgb";\n}');
});

test("a tool's type is its document, without the receipt of a call in the background", () => {
  const receipt = { type: "object", required: ["operation_id"] };
  const all = (outputSchema: object): string =>
    TOOLS.map((name) => JSON.stringify({ name, outputSchema })).join("\n");
  const types = renderWireTypes(all({ anyOf: [{ type: "string" }, receipt] }));
  expect(types).toContain("export type TreeWait = string;");
  expect(() => renderWireTypes(all({ anyOf: [receipt] }))).toThrow("does not say");
  expect(() => renderWireTypes("{}")).toThrow("does not say");
});

test("an unknown keyword refuses rather than loosening the type", () => {
  expect(() => typeOf({ type: "object", additionalProperties: { type: "string" } })).toThrow(
    "additionalProperties",
  );
});
