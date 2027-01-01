// What a release says that is in phux.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { repoPath } from "../lib/repo.ts";
import { list, str, table } from "../lib/value.ts";
import { completed, FONTS } from "./sbom.ts";

const CRATES = {
  metadata: { component: { "bom-ref": "edge", name: "phux-pairing" } },
  components: [{ "bom-ref": "tokio", name: "tokio" }],
  dependencies: [{ ref: "edge", dependsOn: ["tokio"] }, { ref: "tokio" }],
};
const whole = completed(CRATES, "2.0.3");
const parts = list(whole["components"]).map(table);
const names = parts.map((part) => str(part["name"]));

test("it is of phux, and names its packages, the edge with its crates, what is in C, Blood and the fonts", () => {
  const wanted = [
    "phux-edge",
    "tokio",
    "phuxd",
    "engine",
    "bphux",
    "web",
    "SQLite",
    "Lua",
    "blood",
    "vt",
  ];
  expect(table(whole["metadata"])["component"]).toMatchObject({ name: "phux", version: "2.0.3" });
  for (const name of [...wanted, ...FONTS.map((font) => font.name)]) expect(names).toContain(name);
});

test("each part has a licence, and a name of its own that something needs", () => {
  const refs = parts.map((part) => part["bom-ref"]);
  expect(new Set(refs).size).toBe(refs.length);
  for (const part of parts.slice(2)) expect(part["licenses"]).not.toBeEmpty();
  const needed = list(whole["dependencies"]).flatMap((one) => list(table(one)["dependsOn"]));
  expect(new Set(needed)).toEqual(new Set(refs));
});

test("no font is in the page that is not in the list", () => {
  const page = readFileSync(repoPath("tools/src/blood/web-app.ts"), "utf8");
  const packed = [...page.matchAll(/"([\w-]+-\w+\.(?:woff2|ttf))"/g)].map((font) => font[1] ?? "");
  expect(packed.length).toBeGreaterThan(1);
  const known: string[] = FONTS.map((font) => basename(font.file));
  expect(packed.filter((font) => !known.includes(font))).toEqual([]);
});

test("the release publishes the whole list", () => {
  const release = readFileSync(repoPath(".github/workflows/release.yml"), "utf8");
  expect(release).toContain('release-sbom crates/phux-pairing/sbom.json "$TAG"');
});
