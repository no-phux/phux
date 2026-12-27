import { expect, test } from "bun:test";
import { keyOf } from "./same-rust.ts";

const file = (path: string, blob: string): string => `100644 blob ${blob}\t${path}`;
const key = (path: string, blob: string, ...others: string[]): string =>
  keyOf([file("Cargo.lock", "1"), file(path, blob)].join("\n"), others);

test("what cargo does not see makes no other phux", () => {
  for (const path of ["blood/desktop/desk.blood", ".github/workflows/blood.yml", "tools/main.ts"]) {
    expect(key(path, "1")).toBe(key(path, "2"));
  }
});

test("all else does, and so do the engine and the compiler", () => {
  for (const path of ["crates/phux/src/lib.rs", "docs/building.md", "bloodless/new", "new.toml"]) {
    expect(key(path, "1")).not.toBe(key(path, "2"));
  }
  expect(key("a", "1", "engine-1")).not.toBe(key("a", "1", "engine-2"));
});
