import { afterEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { canonicalLicenses, type Crate, electedLicense, renderNotices } from "./third-party.ts";
import { engineNotice, identityNotices, runeNoticeReader } from "./notice-texts.ts";

const dirs: string[] = [];
afterEach(() => dirs.splice(0).forEach((dir) => rmSync(dir, { recursive: true, force: true })));

function fixture() {
  const root = mkdtempSync(join(tmpdir(), "rune-notices-"));
  dirs.push(root);
  const crate = (name: string, dir = join(root, "crates", name)): Crate => {
    mkdirSync(dir, { recursive: true });
    return {
      name, dir, version: "0.0.1", license: "MIT", repository: "", authors: [],
      firstParty: false, buildOnly: false,
    };
  };
  return { root, crate };
}

test("all pinned Rune crates retain the workspace copyright and local notices", () => {
  const { root, crate } = fixture();
  const license = canonicalLicenses().MIT.replace("{holders}", "2026 Anomaly");
  writeFileSync(join(root, "LICENSE"), license);
  const crates = [crate("rune"), crate("rune-motion"), crate("rune-notify")];
  writeFileSync(join(crates[1]!.dir, "NOTICE"), "A crate-local notice");
  const read = runeNoticeReader(crates, canonicalLicenses());
  for (const entry of crates) expect(read(entry).get("workspace/LICENSE")).toBe(license);
  expect(read(crates[1]!).get("NOTICE")).toBe("A crate-local notice");
  const rendered = renderNotices(crates, read, "Phux");
  expect(rendered.split(license)).toHaveLength(2);
  expect(rendered).not.toContain("The rune authors");
});

test("Rune fonts require both bundled OFL notices alongside the workspace license", () => {
  const { root, crate } = fixture();
  writeFileSync(join(root, "LICENSE"), "Rune workspace license");
  const fonts = crate("rune-text-fonts");
  const read = runeNoticeReader([crate("rune"), fonts], canonicalLicenses());
  const assets = join(fonts.dir, "assets");
  mkdirSync(assets);
  writeFileSync(join(assets, "Inter-LICENSE.txt"), "Inter OFL");
  expect(() => read(fonts)).toThrow();
  writeFileSync(join(assets, "IBMPlexMono-LICENSE.txt"), "IBM OFL");
  expect([...read(fonts).values()]).toEqual(["Rune workspace license", "Inter OFL", "IBM OFL"]);
});

test("a same-named crate outside the pinned checkout keeps its own license", () => {
  const { root, crate } = fixture();
  writeFileSync(join(root, "LICENSE"), "Rune workspace license");
  const rune = crate("rune");
  const other = crate("rune-motion", join(root, "other", "rune-motion"));
  writeFileSync(join(other.dir, "LICENSE"), "Another license");
  expect([...runeNoticeReader([rune, other], canonicalLicenses())(other).values()])
    .toEqual(["Another license"]);
});

test("opencode's crates retain their own workspace copyright", () => {
  const rune = fixture();
  writeFileSync(join(rune.root, "LICENSE"), "Rune workspace license");
  const opencode = fixture();
  const license = canonicalLicenses().MIT.replace("{holders}", "2026 Anomaly");
  writeFileSync(join(opencode.root, "LICENSE"), license);
  const crates = [
    rune.crate("rune"),
    opencode.crate("session-view"),
    opencode.crate("opencode-kit"),
    opencode.crate("opencode-pickers"),
  ];
  const read = runeNoticeReader(crates, canonicalLicenses());
  expect(read(crates[0]!).get("workspace/LICENSE")).toBe("Rune workspace license");
  for (const entry of crates.slice(1)) expect(read(entry).get("workspace/LICENSE")).toBe(license);
  expect(renderNotices(crates, read, "Phux")).not.toContain("The session-view authors");
  const bare = fixture();
  expect(() => runeNoticeReader([crates[0]!, bare.crate("session-view")], canonicalLicenses()))
    .toThrow("opencode's workspace LICENSE is missing");
});

test("missing Rune or workspace license fails closed", () => {
  expect(() => runeNoticeReader([], canonicalLicenses())).toThrow("missing from the shipping graph");
  const { crate } = fixture();
  expect(() => runeNoticeReader([crate("rune")], canonicalLicenses())).toThrow("LICENSE is missing");
});

test("unrelated crates without license files still use the canonical fallback", () => {
  const { root, crate } = fixture();
  writeFileSync(join(root, "LICENSE"), "Rune workspace license");
  const rune = crate("rune");
  const other = crate("other", join(root, "registry", "other"));
  const texts = runeNoticeReader([rune, other], canonicalLicenses())(other);
  expect(texts.get("MIT, canonical text")).toContain("Copyright (c) The other authors");
  expect(texts.has("workspace/LICENSE")).toBe(false);
});

test("a plain alternative is elected past one with an exception, never past AND", () => {
  expect(electedLicense("Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT")).toBe("Apache-2.0");
  expect(electedLicense("Apache-2.0 WITH LLVM-exception OR MIT")).toBe("MIT");
  expect(electedLicense("Apache-2.0 WITH LLVM-exception")).toBeUndefined();
  expect(electedLicense("MIT AND Unicode-3.0")).toBeUndefined();
  expect(electedLicense("(MIT OR Apache-2.0) AND Unicode-3.0")).toBeUndefined();
});

test("identity attribution retains the complete bundled MIT text", () => {
  const license = readFileSync(join(import.meta.dir, "../assets/identity/LICENSE"), "utf8").trim();
  const notices = identityNotices();
  expect(notices).toContain("@lobehub/icons");
  expect(notices).toContain("Claude, Codex and OpenCode");
  expect(notices).toContain("Copyright (c) 2023 LobeHub");
  expect(notices).toContain(license);
  expect(notices).toContain('THE SOFTWARE IS PROVIDED "AS IS"');
});

test("missing or empty identity license fails without canonical fallback", () => {
  const { root } = fixture();
  const path = join(root, "LICENSE");
  expect(() => identityNotices(path)).toThrow();
  writeFileSync(path, " \n");
  expect(() => identityNotices(path)).toThrow("Identity asset LICENSE is empty");
});

test("the engine's notice is the repository's Blood section, and only that", () => {
  const notice = engineNotice();
  expect(notice).toStartWith("\n## Blood (MIT)\n");
  expect(notice).toContain("Copyright (c) 2026 Anomaly");
  expect(notice).toContain("UNICODE LICENSE V3");
  expect(notice).not.toContain("## libghostty-vt");
  const { root } = fixture();
  const path = join(root, "THIRD-PARTY-NOTICES.md");
  writeFileSync(path, "# Third-party notices\n\n---\n");
  expect(() => engineNotice(path)).toThrow("no Blood notice");
});
