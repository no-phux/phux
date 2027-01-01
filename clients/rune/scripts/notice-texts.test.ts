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
