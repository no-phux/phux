import { afterEach, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { repoPath } from "../lib/repo.ts";
import { checkBloodNotice } from "./blood-notice.ts";

const made: string[] = [];
afterEach(() => made.splice(0).forEach((path) => rmSync(path, { recursive: true, force: true })));

/** A Blood checkout that says what phux's notices repeat, with NOTICES changed by EDIT. */
function blood(edit = (text: string): string => text): string {
  const source = mkdtempSync(join(tmpdir(), "blood-notice-"));
  made.push(source);
  const all = readFileSync(repoPath("THIRD-PARTY-NOTICES.md"), "utf8");
  const section = all.split("## Blood (MIT)\n")[1]?.split("\n---\n")[0] ?? "";
  const between = (from: string, to: string): string =>
    from + (section.split(from)[1]?.split(to)[0] ?? "");
  writeFileSync(join(source, "LICENSE"), between("MIT License\n", "\nThe parts of Blood"));
  writeFileSync(join(source, "UNICODE-LICENSE.txt"), between("UNICODE LICENSE V3\n", "```"));
  const notices = between("### Unicode License V3\n", "### UNICODE-LICENSE.txt");
  writeFileSync(
    join(source, "THIRD-PARTY-NOTICES.md"),
    edit(`# Third-Party Notices\n\n${notices.replaceAll("### ", "## ")}`),
  );
  return source;
}

test("a pin whose licences are the ones phux ships passes", () => {
  checkBloodNotice(blood());
  checkBloodNotice(blood((text) => `${text}\n## musl — MIT License\n\nmath\n`));
});

test("a pin with other licence text, or more of it, stops the build", () => {
  const source = blood();
  writeFileSync(join(source, "LICENSE"), "MIT License\n\nCopyright (c) 2027 Anomaly\n");
  expect(() => checkBloodNotice(source)).toThrow("LICENSE is not the pinned commit's");
  const reworded = blood((text) => text.replace("2016 Eric Biggers", "2017 Eric Biggers"));
  expect(() => checkBloodNotice(reworded)).toThrow("libdeflate");
  const added = blood((text) => `${text}\n## simdutf — MIT License\n\nutf8\n`);
  expect(() => checkBloodNotice(added)).toThrow('new section, "simdutf — MIT License"');
  const dropped = blood((text) => text.replace("## Ghostty — MIT License", "Ghostty"));
  expect(() => checkBloodNotice(dropped)).toThrow();
});
