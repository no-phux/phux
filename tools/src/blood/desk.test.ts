import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { asMember, foldersOf, needed, versionFile, withMembers } from "./desk.ts";

test("a member keeps its packages and loses its tests", () => {
  const manifest = `Package {
    name: "ui.terminal"
    test_caps: [.Env, .Fs]
    deps: [
        Dep { name: "ui", allow_ffi: true }
        Dep { name: "pty", allow_ffi: true }
    ]
    test_deps: [
        Dep { name: "regex" }
    ]
    batches: [
        Batch { name: "ui.terminal", include: ["pkg/ui/terminal/*.blood"] }
        Batch { name: "tests", marks: [.Test, .Leaf], include: ["pkg/ui/terminal/*_tests.blood"] }
    ]
    unloaded: ["pkg/ui/terminal/refusals/*.blood"]
}`;
  expect(asMember(manifest)).toBe(`Package {
    name: "ui.terminal"
    deps: [
        Dep { name: "ui", allow_ffi: true }
        Dep { name: "pty", allow_ffi: true }
    ]
    batches: [
        Batch { name: "ui.terminal", include: ["pkg/ui/terminal/*.blood"] }
    ]
}`);
});

test("the app has the version of phux, and none of something else", () => {
  const cargo =
    '[workspace.package]\nedition = "2024"\nversion = "2.0.1"\n\n[workspace.dependencies]\n';
  expect(versionFile(cargo)).toContain('pub const VERSION: str = "2.0.1"\n');
  expect(() => versionFile('[workspace.package]\n\n[x]\nversion = "1.0.0"\n')).toThrow(
    "no version",
  );
});

test("the client takes Blood's packages from the workspace", () => {
  const manifest = `name: "bphux"
    entry: "bphux.main"
    deps: [
        Dep { name: "toml", source: .Git { url: "u", rev: "r", path: "pkg/toml" }, caps: [] }
        Dep { name: "vt", source: .Blood, caps: [.Env] }
    ]`;
  expect(withMembers(manifest)).toBe(`name: "bphux"
    deps: [
        Dep { name: "toml" }
        Dep { name: "vt" }
    ]`);
  expect(() => withMembers('Dep { name: "vt", source: .Path { path: "x" } }')).toThrow("desk.ts");
  expect(() => withMembers("deps: []")).toThrow("desk.ts");
});

const packageOf = (name: string, deps: string[], tests: string[] = []) => `Package {
    name: "${name}"
    deps: [${deps.map((dep) => `Dep { name: "${dep}" }`).join(", ")}]
    test_deps: [${tests.map((dep) => `Dep { name: "${dep}" }`).join(", ")}]
}`;

test("phux's own packages are none of Blood's", () => {
  const ours = [packageOf("desk", ["native", "ui", "ui.app"]), packageOf("native", ["md"])];
  expect(foldersOf(ours)).toEqual(["ui", "md"]);
});

test("what a package of Blood begins to need comes along, and what its tests need does not", () => {
  const pkg = mkdtempSync(join(tmpdir(), "desk-needed-"));
  const put = (folder: string, text: string) => {
    mkdirSync(join(pkg, folder), { recursive: true });
    writeFileSync(join(pkg, folder, "package.blood"), text);
  };
  try {
    put("ui", packageOf("ui", ["ui.tokens", "color"], ["verify"]));
    put("ui/terminal", packageOf("ui.terminal", ["vt"]));
    put("ui/web", packageOf("ui.web", ["html"]));
    put("color", packageOf("color", ["math"]));
    // Of `vt` and `math`, which are not fetched yet, only the names are known.
    expect(needed(pkg, ["ui"])).toEqual(["color", "math", "ui", "vt"]);
  } finally {
    rmSync(pkg, { recursive: true, force: true });
  }
});
