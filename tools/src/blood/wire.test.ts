import { expect, test } from "bun:test";
import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { make, stale } from "./wire.ts";
import { docOf, type Schema, typeOf } from "./wire-schema.ts";

const MADE = join(ROOT, "blood/wire/made");

test("the files of protocol 2 in Blood are what its schema gives", () => {
  expect(stale()).toEqual([]);
});

test("none of them is over 20,000 bytes", () => {
  const large = readdirSync(MADE).filter((name) => statSync(join(MADE, name)).size > 20_000);
  expect(large).toEqual([]);
});

const field = { name: "late", type: "u8", rust: "u8", required: true, doc: "Late." };
const schema = (id: number): Schema => ({
  choices: {},
  error_codes: {},
  detach_reasons: {},
  messages: [
    {
      name: "PING",
      rust: "Ping",
      type_byte: "0x61",
      from: "client",
      doc: "A.",
      fields: [{ id, ...field }],
    },
  ],
  record_limits: {},
  requests: [],
  records: {},
});

test("a field that the Blood side has no room for stops it", () => {
  expect(make(schema(31)).get("from_client_1.blood")).toContain('f.must(31, "late")');
  expect(() => make(schema(32))).toThrow("an id of 32 or more");
});

test("a shape that nobody taught it stops it", () => {
  expect(typeOf({ type: ["integer", "null"], format: "uint32" })).toBe("Option<u32>");
  expect(typeOf({ type: "array", items: { $ref: "#/$defs/BlockKey" } })).toBe("Vec<BlockKey>");
  expect(() => typeOf({ type: "number", format: "double" })).toThrow("does not know");
});

test("documentation loses only its links", () => {
  expect(docOf("See [`Block`](super::Block)\nand [the plan](docs/plan.md).")).toBe(
    "/// See `Block`\n/// and the plan.\n",
  );
});
