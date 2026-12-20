import { expect, test } from "bun:test";
import { typeOf } from "./wire-types.ts";

test("schemars shapes become TypeScript types", () => {
  expect(typeOf({ anyOf: [{ $ref: "#/$defs/Cursor" }, { type: "null" }] })).toBe("Cursor | null");
  expect(typeOf({ type: ["array", "null"], items: { type: "integer", minimum: 0 } })).toBe(
    "readonly number[] | null",
  );
  expect(
    typeOf({ type: "object", properties: { kind: { const: "rgb" } }, required: ["kind"] }),
  ).toBe('{\n  readonly kind: "rgb";\n}');
});

test("an unknown keyword refuses rather than loosening the type", () => {
  expect(() => typeOf({ type: "object", additionalProperties: { type: "string" } })).toThrow(
    "additionalProperties",
  );
});
