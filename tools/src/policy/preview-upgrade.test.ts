// `phux preview-upgrade` tells people what moving to 2.0 does with their
// things. A 2.0 may not ship while it says of any of them that nobody looked.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

const read = (path: string): string => readFileSync(repoPath(path), "utf8");

/** Whether `rest.rs`, the list of these things, still says it of one. */
const UNCHECKED = /not checked yet|\bUNCHECKED\b/;

function faults(manifest: string, rest: string): string[] {
  const toml = Bun.TOML.parse(manifest) as { workspace: { package: { version: string } } };
  const { version } = toml.workspace.package;
  const major = Number(version.split(".")[0]);
  if (!Number.isInteger(major)) return [`no version: ${version}`];
  return major >= 2 && UNCHECKED.test(rest) ? [`${version} moves things nobody checked`] : [];
}

const REST = "crates/phux-server/src/migrate/preview/rest.rs";

test("no 2.0 says that something will move and was not checked", () => {
  expect(faults(read("Cargo.toml"), read(REST))).toEqual([]);
});

test("the check above would notice", () => {
  const at = (version: string): string => `[workspace.package]\nversion = "${version}"`;
  // As it is today. When the last of them is gone, so is this line.
  expect(faults(at("2.0.0"), read(REST))).toHaveLength(1);
  expect(faults(at("2.0.0"), "fate: MAIL_IS_LISTED,")).toEqual([]);
  expect(faults(at("1.9.0"), "will move, not checked yet")).toEqual([]);
  expect(faults(at("x"), "")).toHaveLength(1);
});
