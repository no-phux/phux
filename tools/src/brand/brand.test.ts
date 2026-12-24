import { afterAll, expect, test } from "bun:test";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { crc32, deflateRawSync } from "node:zlib";
import { repoPath } from "../lib/repo.ts";
import { check, digest, encode, fetchRelease, install, safeName, unpack } from "./brand.ts";
import { approvedReleaseTag, newer, publicKit, release } from "./update.ts";
import { ZipArchive } from "./zip.ts";

interface Member {
  name: string;
  data: Uint8Array | string;
  deflate?: boolean;
  mode?: number;
  crc?: number;
}

/** A minimal ZIP writer: local headers, central directory, end record. */
function zip(members: Member[]): Uint8Array {
  const locals: Buffer[] = [];
  const centrals: Buffer[] = [];
  let offset = 0;
  for (const member of members) {
    const name = Buffer.from(member.name);
    const data = Buffer.from(member.data);
    const body = member.deflate ? deflateRawSync(data) : data;
    const crc = member.crc ?? crc32(data) >>> 0;
    const method = member.deflate ? 8 : 0;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0x800, 6);
    local.writeUInt16LE(method, 8);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(body.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(name.length, 26);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(0x0314, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0x800, 8);
    central.writeUInt16LE(method, 10);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(body.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(name.length, 28);
    central.writeUInt32LE(((member.mode ?? 0o100644) << 16) >>> 0, 38);
    central.writeUInt32LE(offset, 42);
    locals.push(local, name, body);
    centrals.push(central, name);
    offset += 30 + name.length + body.length;
  }
  const directory = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(members.length, 8);
  end.writeUInt16LE(members.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return new Uint8Array(Buffer.concat([...locals, directory, end]));
}

/** A release bundle: the assets plus a manifest that describes them. */
function bundle(version: string, assets: Record<string, string>, extra: Member[] = []): Uint8Array {
  const files: Record<string, { sha256: string; bytes: number }> = {};
  for (const [name, text] of Object.entries(assets)) {
    const data = Buffer.from(text);
    files[name] = { sha256: digest(data), bytes: data.length };
  }
  const manifest = JSON.stringify({ schema: 1, version, files });
  return zip([
    { name: "manifest.json", data: manifest, deflate: true },
    ...Object.entries(assets).map(([name, data]) => ({ name, data })),
    ...extra,
  ]);
}

const BASE = mkdtempSync(join(tmpdir(), "brand-test-"));
afterAll(() => rmSync(BASE, { recursive: true, force: true }));

function scratch(): string {
  return mkdtempSync(join(BASE, "case-"));
}

/** A consumer checkout mapping two release assets, plus a saved archive. */
function consumer(
  targets: Record<string, string> = { "logos/a.svg": "docs/a.svg", "tooling/x.txt": "x/x.txt" },
) {
  const root = scratch();
  writeFileSync(
    join(root, "brand.config.json"),
    JSON.stringify({ schema: 1, consumer: "phux", targets }),
  );
  const save = (name: string, data: Uint8Array) => {
    const path = join(scratch(), `${name}.zip`);
    writeFileSync(path, data);
    return { path, sha: digest(data) };
  };
  return { root, save };
}

test("the encoder reproduces Python's json.dumps(indent=2, sort_keys=True)", () => {
  const lock = readFileSync(repoPath("brand.lock.json"), "utf8");
  expect(new TextDecoder().decode(encode(JSON.parse(lock)))).toBe(lock);
  expect(
    new TextDecoder().decode(encode({ b: [], a: {}, é: "\u007f😀", z: [1, true, null] })),
  ).toBe(
    '{\n  "a": {},\n  "b": [],\n  "z": [\n    1,\n    true,\n    null\n  ],\n  "\\u00e9": "\\u007f\\ud83d\\ude00"\n}\n',
  );
});

test("the committed branding verifies", () => {
  expect(check(repoPath(".")).consumer).toBe("phux");
});

test("asset names must be canonical, relative and plain", () => {
  expect(safeName("a/b.svg")).toEqual(["a", "b.svg"]);
  for (const [name, message] of [
    ["", "invalid asset path"],
    ["/etc/x", "unsafe asset path"],
    ["a/../b", "unsafe asset path"],
    [".", "unsafe asset path"],
    ["a//b", "noncanonical asset path"],
    ["./a", "noncanonical asset path"],
    ["a/", "noncanonical asset path"],
    ["a\\b", "noncanonical asset path"],
    ["a\tb", "noncanonical asset path"],
  ] as const) {
    expect(() => safeName(name)).toThrow(message);
  }
});

test("sync installs the configured assets and writes the lock last; check then passes", () => {
  const { root, save } = consumer();
  const archive = save(
    "ok",
    bundle("1.2.3", { "logos/a.svg": "<svg/>", "tooling/x.txt": "x", "unused.png": "u" }),
  );
  const lock = install(root, archive.path, archive.sha);
  expect(lock.version).toBe("1.2.3");
  expect(lock.url).toBe("https://phux.sh/brand/releases/1.2.3/phux-brand.zip");
  expect(readFileSync(join(root, "docs/a.svg"), "utf8")).toBe("<svg/>");
  expect(existsSync(join(root, "unused.png"))).toBe(false);
  expect(readFileSync(join(root, "brand.lock.json"), "utf8")).toBe(
    new TextDecoder().decode(encode(lock)),
  );
  expect(check(root).version).toBe("1.2.3");
  writeFileSync(join(root, "docs/a.svg"), "edited");
  expect(() => check(root)).toThrow(
    "brand asset drift: docs/a.svg; update in phux-brand and synchronize",
  );
});

test("a bundle is refused before anything is written", () => {
  const { root, save } = consumer();
  const assets = { "logos/a.svg": "<svg/>", "tooling/x.txt": "x" };
  const refuse = (data: Uint8Array, message: string, sha = digest(data)) => {
    const archive = save("bad", data);
    expect(() => install(root, archive.path, sha)).toThrow(message);
    expect(existsSync(join(root, "brand.lock.json"))).toBe(false);
  };
  const good = bundle("1.0.0", assets);
  refuse(good, "a SHA-256 checksum is required", "nope");
  refuse(good, "brand bundle checksum mismatch", "0".repeat(64));
  refuse(bundle("1.0.0", { "logos/a.svg": "<svg/>" }), "missing required consumer assets");
  refuse(bundle("1.0", assets), "unsupported brand manifest or version");
  refuse(bundle("1.0.0", assets, [{ name: "../evil", data: "x" }]), "unsafe asset path: ../evil");
  refuse(bundle("1.0.0", assets, [{ name: "dir/", data: "" }]), "noncanonical asset path: dir/");
  refuse(
    bundle("1.0.0", assets, [{ name: "link", data: "x", mode: 0o120777 }]),
    "regular files only",
  );
  refuse(bundle("1.0.0", assets, [{ name: "tooling/x.txt", data: "x" }]), "duplicate entries");
  refuse(
    bundle("1.0.0", assets, [{ name: "extra", data: "x" }]),
    "does not match archive contents",
  );
  refuse(zip([{ name: "logos/a.svg", data: "x" }]), "'manifest.json'");
  refuse(new TextEncoder().encode("not a zip at all, definitely not"), "File is not a zip file");
  refuse(
    zip([{ name: "manifest.json", data: "{}", crc: 1 }]),
    "Bad CRC-32 for file 'manifest.json'",
  );
  // Flip a byte inside the stored "<svg/>" asset.
  const forged = Buffer.from(bundle("1.0.0", assets));
  const at = forged.indexOf("<svg/>");
  forged.writeUInt8(forged.readUInt8(at) ^ 1, at);
  refuse(new Uint8Array(forged), "Bad CRC-32");
});

test("an asset dropped from the configuration is removed, unless someone edited it", () => {
  const { root, save } = consumer();
  const assets = { "logos/a.svg": "<svg/>", "tooling/x.txt": "x" };
  const first = save("one", bundle("1.0.0", assets));
  install(root, first.path, first.sha);
  writeFileSync(
    join(root, "brand.config.json"),
    JSON.stringify({ schema: 1, consumer: "phux", targets: { "logos/a.svg": "docs/a.svg" } }),
  );
  expect(() => check(root)).toThrow("brand configuration changed; synchronize a release");
  writeFileSync(join(root, "x/x.txt"), "edited");
  expect(() => install(root, first.path, first.sha)).toThrow(
    "refusing to remove edited brand asset: x/x.txt",
  );
  writeFileSync(join(root, "x/x.txt"), "x");
  install(root, first.path, first.sha);
  expect(existsSync(join(root, "x/x.txt"))).toBe(false);
  expect(check(root).files).toEqual({
    "logos/a.svg": { destination: "docs/a.svg", sha256: digest(Buffer.from("<svg/>")) },
  });
});

test("the configuration refuses reserved, escaping and symlinked destinations", () => {
  for (const target of [".git/config", "brand.lock.json", "../outside"]) {
    const { root } = consumer({ "logos/a.svg": target });
    expect(() => check(root)).toThrow(/reserved consumer destination|unsafe asset path/);
  }
  const { root } = consumer({ "logos/a.svg": "linked/a.svg" });
  mkdirSync(join(root, "real"));
  symlinkSync(join(root, "real"), join(root, "linked"));
  expect(() => check(root)).toThrow("symlink in asset destination: linked/a.svg");
  const duplicate = consumer({ a: "x", b: "x" });
  expect(() => check(duplicate.root)).toThrow("empty or duplicate consumer destinations");
});

test("restore downloads exactly the pinned public archive and reinstalls it", async () => {
  const { root, save } = consumer();
  const data = bundle("1.0.0", { "logos/a.svg": "<svg/>", "tooling/x.txt": "x" });
  const archive = save("pin", data);
  install(root, archive.path, archive.sha);
  rmSync(join(root, "docs/a.svg"));
  const urls: string[] = [];
  const download = (async (url: string) => {
    urls.push(url);
    return new Response(data);
  }) as typeof fetch;
  expect((await fetchRelease(root, download)).version).toBe("1.0.0");
  expect(urls).toEqual(["https://phux.sh/brand/releases/1.0.0/phux-brand.zip"]);
  expect(readFileSync(join(root, "docs/a.svg"), "utf8")).toBe("<svg/>");
  const lock = JSON.parse(readFileSync(join(root, "brand.lock.json"), "utf8")) as Record<
    string,
    unknown
  >;
  writeFileSync(
    join(root, "brand.lock.json"),
    JSON.stringify({ ...lock, url: "https://evil.test/x.zip" }),
  );
  await expect(fetchRelease(root, download)).rejects.toThrow("unsupported brand download URL");
});

test("unflagged names decode as code page 437, cut at a NUL", () => {
  const data = Buffer.from(zip([{ name: "x\u00ff", data: "" }]));
  // Clear the UTF-8 flag in both headers and put CP437 0x82 (é) and a NUL in the name.
  data.writeUInt16LE(0, 6);
  const central = data.indexOf(Buffer.from([0x50, 0x4b, 0x01, 0x02]));
  data.writeUInt16LE(0, central + 8);
  for (const at of [30, central + 46]) data.set([0x82, 0x00], at + 1);
  expect(new ZipArchive(new Uint8Array(data)).entries[0]?.filename).toBe("x\u00e9");
});

test("deflated members read back through the central directory", () => {
  const archive = new ZipArchive(zip([{ name: "a", data: "hello ".repeat(100), deflate: true }]));
  const [entry] = archive.entries;
  expect(new TextDecoder().decode(archive.read(entry!))).toBe("hello ".repeat(100));
  expect(unpack(bundle("1.0.0", { a: "b" })).files.get("a")).toEqual(new TextEncoder().encode("b"));
});

// brand-update (formerly brand/test_brand_update.py)

const RELEASE = {
  draft: false,
  prerelease: false,
  immutable: true,
  tag_name: "v1.0.0",
  assets: [{ name: "phux-brand.zip", digest: `sha256:${"a".repeat(64)}` }],
};

test("semantic version order prevents automatic downgrades", () => {
  expect(newer("1.10.0", "1.9.0")).toBe(true);
  expect(newer("1.0.0", "2.0.0")).toBe(false);
  expect(newer("1.0.0", "1.0.0")).toBe(false);
});

test("a release requires immutability and a GitHub asset digest", () => {
  expect(release(undefined, () => RELEASE)).toEqual(["v1.0.0", "a".repeat(64)]);
  for (const key of ["draft", "prerelease", "immutable"] as const) {
    expect(() => release(undefined, () => ({ ...RELEASE, [key]: !RELEASE[key] }))).toThrow();
  }
  expect(() => release(undefined, () => ({ ...RELEASE, assets: [] }))).toThrow("checksummed");
  expect(() => approvedReleaseTag({ ...RELEASE, tag_name: "v1" })).toThrow(
    "unexpected brand release tag",
  );
});

test("an untrusted version is rejected before any API call", () => {
  const calls: string[] = [];
  expect(() =>
    release("../../main", (endpoint) => {
      calls.push(endpoint);
      return RELEASE;
    }),
  ).toThrow("version must be a stable semantic version");
  expect(calls).toEqual([]);
});

test("the public archive is append-only and retains old versions", () => {
  const root = scratch();
  const archive = join(root, "source.zip");
  writeFileSync(archive, "approved bytes");
  const checksum = digest(readFileSync(archive));
  const revision = "a".repeat(40);
  publicKit(root, archive, checksum, { version: "1.0.0" }, revision);
  publicKit(root, archive, checksum, { version: "1.1.0" }, revision);
  const index = JSON.parse(readFileSync(join(root, "public/brand/index.json"), "utf8")) as {
    releases: Record<string, unknown>;
  };
  expect(Object.keys(index.releases).toSorted()).toEqual(["1.0.0", "1.1.0"]);
  expect(
    JSON.parse(readFileSync(join(root, "public/brand/releases/1.1.0/manifest.json"), "utf8")),
  ).toEqual({
    version: "1.1.0",
    source_revision: revision,
  });
  writeFileSync(archive, "changed");
  expect(() =>
    publicKit(root, archive, digest(readFileSync(archive)), { version: "1.0.0" }, revision),
  ).toThrow("already-published");
});
