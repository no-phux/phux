import { expect, test } from "bun:test";
import { asMember, withMembers } from "./desk.ts";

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

test("the client takes Blood's packages from the workspace", () => {
  const manifest = `deps: [
        Dep { name: "toml", source: .Git { url: "u", rev: "r", path: "pkg/toml" }, caps: [] }
        Dep { name: "vt", source: .Blood, caps: [.Env] }
    ]`;
  expect(withMembers(manifest)).toBe(`deps: [
        Dep { name: "toml" }
        Dep { name: "vt" }
    ]`);
  expect(() => withMembers('Dep { name: "vt", source: .Path { path: "x" } }')).toThrow("desk.ts");
  expect(() => withMembers("deps: []")).toThrow("desk.ts");
});
