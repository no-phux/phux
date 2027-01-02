import { expect, test } from "bun:test";
import { commitOf } from "./packed-server.ts";

test("an archive of next can be tried, and one of a numbered release", () => {
  const commit = "a".repeat(40);
  expect(commitOf(`phux-next.${commit}-aarch64-apple-darwin.tar.gz`)).toBe(commit);
  expect(commitOf("phux-v2.0.3-aarch64-apple-darwin.tar.gz")).toBe("");
});
