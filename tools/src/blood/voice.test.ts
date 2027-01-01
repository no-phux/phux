import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { HOST_FILES, parseHexPin } from "./voice.ts";

const COMMIT = "f4bc07ab94ece0a5987a44f877b0221257cfa4b5";
const MAC = "https://github.com/anomalyco/hex/releases/download/x";

test("the pin of Hex names a whole commit and a release of its makers", () => {
  expect(parseHexPin(JSON.stringify({ commit: COMMIT, mac: MAC }))).toEqual({
    commit: COMMIT,
    mac: MAC,
  });
  expect(() => parseHexPin(JSON.stringify({ commit: "f4bc07ab94", mac: MAC }))).toThrow(
    "full commit",
  );
  expect(() =>
    parseHexPin(JSON.stringify({ commit: COMMIT, mac: "https://example.com/x" })),
  ).toThrow("anomalyco");
  expect(parseHexPin(readFileSync(join(ROOT, ".config/hex.json"), "utf8")).commit).toHaveLength(40);
});

test("every C file that our package compiles is Hex's or ours", () => {
  const text = readFileSync(join(ROOT, "blood/voice/host/package.blood"), "utf8");
  const named = [...text.matchAll(/"([^"]+\.[cm])"/g)].map(([, file]) => file ?? "");
  expect(named.length).toBeGreaterThan(0);
  for (const file of named) expect(["wake.c", ...HOST_FILES]).toContain(file);
});
