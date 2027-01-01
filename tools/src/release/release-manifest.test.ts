// The channel manifest generator (ADR-0176).
import { describe, expect, test } from "bun:test";
import { mkdtempSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure, UsageError } from "../lib/command.ts";
import { git, overtaken } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { table } from "../lib/value.ts";
import {
  desktopAssetNames,
  desktopOf,
  assetName,
  origin,
  bridgeRecord,
  COMMIT_CHANNELS,
  isCommitChannel,
  CHANNELS,
  entry,
  fixture,
  fixtures,
  render,
  serverAssetName,
  TARGETS,
} from "./manifest.ts";
import { assetDigests, hasDesktop, recordedDigest, verifiedAsset } from "./release-assets.ts";
import {
  ltsRefusal,
  newestStable,
  releaseManifest,
  soakPassed,
  verifiedDesktop,
  verifiedDist,
} from "./release-manifest.ts";
import { staleAssets } from "./stale-assets.ts";

// Every line shape the POSIX installers' awk parser accepts.
const LINE =
  /^(\{|\s*\},?|\s*"[A-Za-z0-9_-]+": \{|\s*"[A-Za-z0-9_-]+": ("[A-Za-z0-9._:/+-]*"|[0-9]+),?)$/;
const digests = (hex: string): Record<string, string> =>
  Object.fromEntries(TARGETS.map((target) => [target, hex.repeat(64)]));

describe("manifest", () => {
  test("Windows is never a native CLI target", () => {
    expect(TARGETS).not.toContain("x86_64-pc-windows-msvc");
  });
  test("fixtures are current and line-parseable", () => {
    expect(fixtures(true)).toBe(0);
    for (const channel of CHANNELS) {
      for (const line of render(fixture(channel)).trimEnd().split("\n")) expect(line).toMatch(LINE);
    }
    expect(() => fixtures(true, mkdtempSync(join(tmpdir(), "manifest-")))).toThrow(
      "stale: packaging/release-manifest/stable.json, packaging/release-manifest/next.json, packaging/release-manifest/blood.json, packaging/release-manifest/lts.json; run bun tools/main.ts release-manifest fixtures",
    );
  });

  test("names cover every target on every channel", () => {
    for (const channel of CHANNELS) {
      const products = table(fixture(channel)["products"]);
      expect(Object.keys(products)).toEqual(["phux", "phux-blood"]);
      const artifacts = table(table(products["phux"])["artifacts"]);
      const identity = isCommitChannel(channel) ? `${channel}.${"a".repeat(40)}` : "v9.8.7";
      expect(Object.keys(artifacts)).toEqual([...TARGETS]);
      for (const target of TARGETS) {
        const artifact = table(artifacts[target]);
        expect(artifact["name"]).toBe(`phux-${identity}-${target}.tar.gz`);
        expect(String(artifact["url"])).toEndWith(`/${String(artifact["name"])}`);
      }
    }
    expect(assetName("stable", "1.2.3", "x86_64-unknown-linux-gnu")).toBe(
      "phux-v1.2.3-x86_64-unknown-linux-gnu.tar.gz",
    );
  });

  test("render refuses what the installers cannot parse", () => {
    const bad = fixture("stable");
    table(table(bad["products"])["phux"])["version"] = "1.2.3 evil";
    for (const document of [bad, { a: true }, { a: [1] }, { a: {} }, { a: null }, { a: 1.5 }]) {
      expect(() => render(document)).toThrow(Failure);
    }
  });

  test("entry refuses malformed facts", () => {
    const [version, sha, protocol, all] = ["1.2.3", "a".repeat(40), "0.9", digests("e")];
    expect(entry("stable", version, sha, protocol, all)).toBeDefined();
    const cases: [string, string, string, Record<string, string>][] = [
      ["1.02.3", sha, protocol, all],
      [version, "A".repeat(40), protocol, all],
      [version, sha, "0.09", all],
      [version, sha, protocol, { "aarch64-apple-darwin": "e".repeat(64) }],
      [version, sha, protocol, digests("E")],
    ];
    for (const bad of cases) expect(() => entry("stable", ...bad)).toThrow(Failure);
  });
});

describe("stable", () => {
  test("digests come from GitHub and must exist for every asset", () => {
    const names = TARGETS.map((target) => assetName("stable", "1.2.3", target));
    const assets = names.map((name) => ({
      name,
      digest: `sha256:${"d".repeat(64)}`,
    }));
    const found = (given: unknown[]) => assetDigests(given, "stable", "1.2.3");
    expect(found(assets)).toEqual(digests("d"));
    for (const broken of [assets.slice(0, -1), [...assets.slice(1), { name: names[0] }]]) {
      expect(() => found(broken)).toThrow(Failure);
    }
  });

  test("the newest published CLI release; retired desktop tags are ignored", () => {
    const tags = ["v0.9.0", "v0.10.0", "desktop-v0.3.0", "desktop-v0.20.0"];
    const newest = newestStable([
      ...[...tags, "pi-extension-v9.0.0"].map((tag_name) => ({ tag_name })),
      { tag_name: "v0.11.0", draft: true },
      { tag_name: "next", prerelease: true },
    ]);
    expect(newest?.["tag_name"]).toBe("v0.10.0");
    expect(newestStable([{ tag_name: "desktop-v0.20.0" }])).toBeUndefined();
  });

  test("the desktop app is named only when the release has all of it; 1.x has none", () => {
    const names = desktopAssetNames("stable", "2.0.0");
    expect(names).toEqual([
      ...TARGETS.map((target) => `phux-desktop-v2.0.0-${target}.tar.gz`),
      "phux-desktop-v2.0.0-aarch64-apple-darwin.dmg",
    ]);
    const files = names.flatMap((name) => [name, `${name}.sha256`, `${name}.sha256.minisig`]);
    const assets = files.map((name) => ({ name }));
    expect(hasDesktop(assets, "2.0.0")).toBe(true);
    expect(hasDesktop([{ name: assetName("stable", "2.0.0", TARGETS[0]) }], "2.0.0")).toBe(false);
    expect(() => hasDesktop(assets.slice(1), "2.0.0")).toThrow(`v2.0.0 is missing ${names[0]}`);
    expect(desktopOf(fixture("stable"))).toEqual({
      version: "9.8.7",
      sha: "a".repeat(40),
    });
  });
});

describe("lts", () => {
  const files = TARGETS.flatMap((target) => {
    const name = assetName("lts", "1.2.3", target);
    return [name, `${name}.sha256`, `${name}.sha256.minisig`];
  });
  const row = (names: string[], extra: Record<string, unknown> = {}) => ({
    tag_name: "v1.2.3",
    assets: names.map((name) => ({ name })),
    ...extra,
  });

  test("promotes only a published CLI release with every signed asset", () => {
    expect(ltsRefusal("v1.2.3", row(files))).toBeUndefined();
    expect(ltsRefusal("v1.2.3", undefined)).toContain("has no release");
    expect(ltsRefusal("pi-extension-v1.2.3", row(files))).toContain("not a CLI release tag");
    expect(ltsRefusal("next", row(files))).toContain("not a CLI release tag");
    expect(ltsRefusal("v1.2.3", row(files, { draft: true }))).toContain("not a published");
    expect(ltsRefusal("v1.2.3", row(files, { prerelease: true }))).toContain("not a published");
    for (const missing of files) {
      const refusal = ltsRefusal("v1.2.3", row(files.filter((name) => name !== missing)));
      expect(refusal).toBe(`v1.2.3 is missing ${missing}`);
    }
  });

  test("the newest soak status decides", () => {
    const status = (context: string, state: string) => ({ context, state });
    expect(soakPassed([status("ci", "success"), status("soak", "success")])).toBe(true);
    expect(soakPassed([status("soak", "failure"), status("soak", "success")])).toBe(false);
    expect(soakPassed([status("soak", "pending")])).toBe(false);
    expect(soakPassed([status("ci", "success")])).toBe(false);
    expect(soakPassed([])).toBe(false);
  });
});

describe.each([...COMMIT_CHANNELS])("%s", (channel) => {
  test("built assets must be present, match their sidecars and be signed", () => {
    const sha = "c".repeat(40);
    const dist = mkdtempSync(join(tmpdir(), "release-manifest-dist-"));
    const digest = new Bun.CryptoHasher("sha256").update("app").digest("hex");
    for (const target of TARGETS) {
      const name = assetName(channel, sha, target);
      writeFileSync(join(dist, name), "app");
      writeFileSync(join(dist, `${name}.sha256`), `${digest}  ${name}\n`);
      writeFileSync(join(dist, `${name}.sha256.minisig`), "signature\n");
    }
    expect(verifiedDist(channel, sha, dist)).toEqual(
      Object.fromEntries(TARGETS.map((t) => [t, digest])),
    );
    const asset = join(dist, assetName(channel, sha, "aarch64-unknown-linux-gnu"));
    unlinkSync(`${asset}.sha256.minisig`);
    expect(() => verifiedDist(channel, sha, dist)).toThrow("not signed");
    writeFileSync(`${asset}.sha256.minisig`, "signature\n");
    writeFileSync(`${asset}.sha256`, `${"0".repeat(64)}  ${asset}\n`);
    expect(() => verifiedDist(channel, sha, dist)).toThrow("does not match");
    unlinkSync(asset);
    expect(() => verifiedDist(channel, sha, dist)).toThrow();
  });

  test("phux Server.app is published beside the CLI, signed, and pruned with it", () => {
    const [sha, old, older] = ["c".repeat(40), "d".repeat(40), "e".repeat(40)];
    const name = serverAssetName(channel, sha);
    expect(name).toBe(`phux-server-${channel}.${sha}-aarch64-apple-darwin.tar.gz`);
    expect(serverAssetName("stable", "1.2.3")).toBe(
      "phux-server-v1.2.3-aarch64-apple-darwin.tar.gz",
    );

    const dist = mkdtempSync(join(tmpdir(), "release-manifest-server-"));
    expect(() => verifiedAsset(dist, name)).toThrow(`${name} was not built`);
    const digest = new Bun.CryptoHasher("sha256").update("bundle").digest("hex");
    writeFileSync(join(dist, name), "bundle");
    writeFileSync(join(dist, `${name}.sha256`), `${digest}  ${name}\n`);
    expect(() => verifiedAsset(dist, name)).toThrow("not signed");
    writeFileSync(join(dist, `${name}.sha256.minisig`), "signature\n");
    expect(verifiedAsset(dist, name)).toBe(digest);

    const assets = [{ name, digest: `sha256:${digest}` }];
    expect(recordedDigest(assets, name)).toBe(digest);
    expect(() => recordedDigest(assets, "other")).toThrow("other is not published");

    const stale = [serverAssetName(channel, older), `${serverAssetName(channel, older)}.sha256`];
    const kept = [name, serverAssetName(channel, old), assetName(channel, old, TARGETS[1])];
    const cli = assetName(channel, older, TARGETS[0]);
    expect(staleAssets(channel, [...kept, ...stale, cli, "channel.json"], [sha, old])).toEqual([
      ...stale,
      cli,
    ]);
  });

  test("the desktop app is published whole, signed and with its disk image, and apart from the CLI", () => {
    const [sha, old] = ["c".repeat(40), "d".repeat(40)];
    const dist = mkdtempSync(join(tmpdir(), "release-manifest-desktop-"));
    expect(() => verifiedDesktop(channel, sha, dist)).toThrow("was not built");
    const names = desktopAssetNames(channel, sha);
    expect(names).toEqual([
      ...TARGETS.map((target) => `phux-desktop-${channel}.${sha}-${target}.tar.gz`),
      `phux-desktop-${channel}.${sha}-aarch64-apple-darwin.dmg`,
    ]);
    const digest = new Bun.CryptoHasher("sha256").update("app").digest("hex");
    for (const name of names) {
      expect(() => verifiedAsset(dist, name)).toThrow("was not built");
      writeFileSync(join(dist, name), "app");
      writeFileSync(join(dist, `${name}.sha256`), `${digest}  ${name}\n`);
      expect(() => verifiedDesktop(channel, sha, dist)).toThrow();
      writeFileSync(join(dist, `${name}.sha256.minisig`), "signature\n");
    }
    expect(verifiedDesktop(channel, sha, dist)).toEqual(
      Object.fromEntries(names.map((name) => [name, digest])),
    );
    const stale = desktopAssetNames(channel, old);
    expect(staleAssets(channel, [...names, ...stale], [sha])).toEqual([]);
    const cli = assetName(channel, old, TARGETS[0]);
    // The desktop app before this one had such a name on next, and whoever has it still asks for it.
    const other = `phux-desktop-${channel}.${old}-linux-x64.tar.gz`;
    const all = [...names, ...stale, cli, other];
    expect(staleAssets(channel, all, [sha], ["phux-desktop-"])).toEqual(stale);
    // A publish of the CLI carries it over.
    expect(desktopOf(fixture(channel))).toEqual({
      version: "9.8.6",
      sha: "b".repeat(40),
    });
    expect(desktopOf(undefined)).toBeUndefined();
  });

  test("a published desktop app never goes back to an older commit", () => {
    const commit = (ref: string): string => git(["rev-parse", ref], ROOT).trim();
    const [newer, older] = [commit("HEAD"), commit("HEAD~1")];
    for (const previous of ["", older, newer]) expect(overtaken(previous, newer, ROOT)).toBe(false);
    // Two pushes shortly after each other: the run of the first is done last. Nothing failed there.
    expect(overtaken(newer, older, ROOT)).toBe(true);
    const tree = commit("HEAD^{tree}");
    const who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    const beside = [...who, "commit-tree", tree, "-p", older, "-m", "beside"];
    const other = git(beside, ROOT).trim();
    expect(() => overtaken(other, newer, ROOT)).toThrow("is not older than");
  });
});

test("bridge records keep the pre-manifest shape", () => {
  const sha = "c".repeat(40);
  const [name, text] = bridgeRecord(sha, "1.2.3");
  expect(name).toBe("channel.json");
  expect(JSON.parse(text)).toMatchObject({
    product: "phux",
    sha,
    version: "1.2.3",
  });
});

test("bad arguments are usage errors before any I/O", () => {
  const cases = [
    [],
    ["stable"],
    ["next", "--dist", "."],
    ["blood", "--sha", "a".repeat(40)],
    ["next", "blood"],
    ["lts", "--out", "x"],
    ["lts", "--tag", "v1.2.3"],
    ["x"],
  ];
  for (const bad of cases) {
    expect(() => releaseManifest.run(bad)).toThrow(UsageError);
  }
  expect(releaseManifest.run(["fixtures", "--check"])).toBe(0);
});

test("the notes name the run that built a commit, and nothing else goes into them", () => {
  const sha = "a".repeat(40);
  expect(origin(sha, "12")).toBe(
    `phux ${sha} was built by https://github.com/no-phux/phux/actions/runs/12`,
  );
  for (const run of ["", "12\n", "x"]) expect(() => origin(sha, run)).toThrow("--built-by");
});
