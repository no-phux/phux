// The release drift check is a pure function of the GitHub and repo state it reads.
import { expect, test } from "bun:test";
import { problems, type Release, type Snapshot } from "./release-drift.ts";
import { draftFates, type DraftFate } from "./publish-plan.ts";

const OLD = "2020-01-01T00:00:00Z";
const release = (tag: string, draft = false, assets = 2): Release => ({
  tag,
  draft,
  prerelease: false,
  assets,
  created: OLD,
});
const finished = (): Snapshot => ({
  repo: "example/repo",
  releases: [release("v1.0.0"), release("extra-v0.5.0"), release("pi-v0.1.0")],
  pending: [],
  trains: [
    { manifest: { ".": "1.0.0", pi: "0.1.0" }, packages: { pi: { component: "pi" } }, bumped: OLD },
    {
      manifest: { "clients/extra": "0.5.0" },
      packages: { "clients/extra": { component: "extra" } },
      bumped: OLD,
    },
  ],
  stable: { products: { phux: { version: "1.0.0" } } },
  draftFates: new Map<string, DraftFate>(),
});

test("a finished pipeline passes", () => {
  expect(problems(finished(), 0)).toEqual([]);
});

test.each<[string, (state: Snapshot) => Snapshot, string]>([
  [
    "an old draft names its recovery",
    (s) => ({ ...s, releases: [...s.releases, release("extra-v9.0.0", true)] }),
    "-f tag=extra-v9.0.0",
  ],
  [
    "a public release needs assets",
    (s) => ({ ...s, releases: [...s.releases, release("v0.0.9", false, 0)] }),
    "v0.0.9 is published with no assets",
  ],
  [
    "a merged release PR needs a release",
    (s) => ({ ...s, pending: [{ number: 7, title: "t", merged: OLD }] }),
    "#7",
  ],
  [
    "every manifest version needs a release",
    (s) => ({ ...s, releases: s.releases.slice(1) }),
    ". is at 1.0.0, but v1.0.0 has no release",
  ],
  [
    "every train is checked",
    (s) => ({ ...s, releases: s.releases.filter((r) => r.tag !== "extra-v0.5.0") }),
    "clients/extra is at 0.5.0, but extra-v0.5.0 has no release",
  ],
  [
    "the stable manifest names the newest release",
    (s) => ({ ...s, releases: [...s.releases, release("v9.0.0")] }),
    "but v9.0.0 is published",
  ],
  [
    "the stable manifest must be readable",
    (s) => ({ ...s, stable: "HTTP 404" }),
    "unreadable: HTTP 404",
  ],
])("%s", (_, change, message) => {
  expect(problems(change(finished()), 0).join("\n")).toContain(message);
});

test("the grace window hides fresh drafts and fresh manifest bumps", () => {
  const state = finished();
  const releases = [...state.releases, release("v1.1.0", true)];
  const [root, extra] = state.trains;
  if (root === undefined || extra === undefined) throw new Error("two trains");
  const bumped = { ...root, manifest: { ...root.manifest, ".": "1.2.0" } };
  const fresh = { ...state, releases, trains: [bumped, extra] };
  expect(problems(fresh, 60_000, Date.parse(OLD) + 1000)).toEqual([]);
  expect(problems(fresh, 0, Date.parse(OLD) + 1000)).toHaveLength(2);
});

test("drafts the release planner holds or that a newer draft superseded are not stuck", () => {
  const state = finished();
  const releases = [
    ...state.releases,
    release("v1.1.0", true), // newest phux draft, held for rune-macos
    release("v1.0.1", true), // older phux draft, superseded by v1.1.0
    release("pi-v0.2.0", true), // newest pi draft, ci and rune-macos green: stuck
  ];
  const drafts = [
    { tag: "v1.0.0", draft: false, sha: "a" },
    { tag: "v1.1.0", draft: true, sha: "b" },
    { tag: "v1.0.1", draft: true, sha: "c" },
    { tag: "pi-v0.1.0", draft: false, sha: "d" },
    { tag: "pi-v0.2.0", draft: true, sha: "e" },
  ];
  const rune = (sha: string) => ({ evidence: sha, state: sha === "b" ? "failure" : "success" });
  const fates = draftFates(drafts, () => "success", rune);
  expect([...fates].toSorted(([a], [b]) => a.localeCompare(b))).toEqual([
    ["pi-v0.2.0", "ship"],
    ["v1.0.1", "superseded"],
    ["v1.1.0", "held"],
  ]);
  const found = problems({ ...state, releases, draftFates: fates }, 0);
  expect(found).toHaveLength(1);
  expect(found[0]).toContain("pi-v0.2.0 has been a draft");
});

test("a candidate held because ci.yml is not green is not stuck", () => {
  const drafts = [
    { tag: "v1.0.0", draft: false, sha: "a" },
    { tag: "v1.1.0", draft: true, sha: "b" },
  ];
  const green = () => ({ evidence: "b", state: "success" });
  expect(draftFates(drafts, () => "in_progress", green).get("v1.1.0")).toBe("held");
  expect(draftFates(drafts, () => "success", green).get("v1.1.0")).toBe("ship");
});

test("a draft older than its published release is superseded", () => {
  const drafts = [
    { tag: "v1.0.0", draft: false, sha: "a" },
    { tag: "v0.9.0", draft: true, sha: "b" },
  ];
  const fates = draftFates(
    drafts,
    () => "success",
    (sha) => ({ evidence: sha, state: "success" }),
  );
  expect(fates.get("v0.9.0")).toBe("superseded");
});
