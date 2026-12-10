import { expect, test } from "bun:test";
import { crateLayerViolations } from "./crate-layers.ts";

test("downward dependencies and test harnesses preserve crate layering", () => {
  expect(
    crateLayerViolations([
      { name: "phux-tui", dependencies: [{ name: "phux-client", kind: null, target: null }] },
      { name: "phux-terminal", dependencies: [{ name: "phux-vt", kind: "build", target: null }] },
      { name: "phux-core", dependencies: [{ name: "phux-frozen", kind: "dev", target: null }] },
      {
        name: "phux-client-core",
        dependencies: [{ name: "phux-server-testkit", kind: "dev", target: null }],
      },
    ]),
  ).toEqual([]);
});

test("all upward declarations are reported, including an inactive renamed edge", () => {
  const renamed = {
    name: "phux-client",
    rename: "legacy-client",
    optional: true,
    kind: "build" as const,
    target: 'cfg(target_os = "linux")',
  };
  expect(
    crateLayerViolations([
      { name: "phux-core", dependencies: [renamed] },
      { name: "phux-protocol", dependencies: [{ name: "phux-tui", kind: "dev", target: null }] },
      {
        name: "phux-resource",
        dependencies: [{ name: "phux-terminal", kind: null, target: null }],
      },
    ]),
  ).toEqual([
    'phux-core (model and wire) cannot depend on phux-client (runtimes) via a build, cfg(target_os = "linux") dependency',
    "phux-protocol (model and wire) cannot depend on phux-tui (adapters) via a dev dependency",
    "phux-resource (shared libraries) cannot depend on phux-terminal (runtimes) via a normal dependency",
  ]);
});

test("unknown workspace crates and dependencies outside the root layers fail closed", () => {
  expect(
    crateLayerViolations([
      { name: "new-crate", dependencies: [] },
      { name: "phux", dependencies: [{ name: "phux-rune", kind: null, target: null }] },
    ]),
  ).toEqual([
    "new-crate: assign this workspace crate a layer",
    "phux (composition) cannot depend on phux-rune (outside the root layers) via a normal dependency",
  ]);
});
