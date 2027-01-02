// `nix build .#phux-blood` fetches nothing: nix/phux-blood.nix puts Blood's packages into the workspace by their names.
import { expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";

const read = (path: string): string => readFileSync(join(ROOT, path), "utf8");
const nix = read("nix/phux-blood.nix");
const listed = [...(/packages = \[([^\]]*)\]/.exec(nix)?.[1] ?? "").matchAll(/"([^"]+)"/g)].map(
  (found) => found[1] ?? "",
);

test("Nix has every package of Blood that phux names, and what those are built on", () => {
  const left = [...nix.matchAll(/\.\.\/(blood\/\w+)$/gm)].map((found) => `${found[1] ?? ""}/`);
  expect(left).toContain("blood/desktop/");
  const files = git(["ls-files", "blood/workspace.blood", "blood/**/package.blood"])
    .split("\n")
    .filter((path) => path !== "" && !left.some((folder) => path.startsWith(folder)));
  const named = files.flatMap((path) =>
    [...read(path).matchAll(/path: "pkg\/([^"]+)"/g)].map((found) => found[1] ?? ""),
  );
  expect(named.length).toBeGreaterThan(10);
  expect([...new Set(named)].filter((name) => !listed.includes(name))).toEqual([]);
});

test("they are members of the workspace, and it grants nothing from elsewhere", () => {
  const script = /sed -i '([^']*)' workspace\.blood/.exec(nix)?.[1] ?? "";
  const members = listed.map((name) => `"pkg/${name}", `).join("");
  const dir = mkdtempSync(join(tmpdir(), "nix-"));
  try {
    const file = join(dir, "workspace.blood");
    copyFileSync(join(ROOT, "blood/workspace.blood"), file);
    const text = spawnSync("sed", [script.replace("${members}", members), file], {
      encoding: "utf8",
    }).stdout;
    expect(text).toContain(`members: [${members}"web", "agents", `);
    expect(text).not.toContain(".Git");
    expect(text).not.toContain("grants");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
