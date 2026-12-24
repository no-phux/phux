import { expect, test } from "bun:test";
import { asMember } from "./desk.ts";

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
}`;
  expect(asMember(manifest)).toBe(`Package {
    name: "ui.terminal"
    deps: [
        Dep { name: "ui", allow_ffi: true }
        Dep { name: "pty", source: .Blood, allow_ffi: true }
    ]
    batches: [
        Batch { name: "ui.terminal", include: ["pkg/ui/terminal/*.blood"] }
    ]
}`);
});
