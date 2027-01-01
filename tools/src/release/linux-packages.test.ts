// What packaging/pack-linux-packages.sh puts into the .deb and .rpm, with programs that stand in for phux and nfpm.
import { afterAll, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";

const root = mkdtempSync(join(tmpdir(), "phux-packages-test."));
afterAll(() => {
  rmSync(root, { recursive: true, force: true });
});

const program = (path: string, body: string) => {
  writeFileSync(path, `#!/bin/sh\n${body}\n`, { mode: 0o755 });
};

/** Packs a release whose phux is the shell script BODY. */
function packed(name: string, body: string): { code: number; said: string; asked: string } {
  const [dist, bin] = [join(root, name, "dist"), join(root, name, "bin")];
  for (const folder of [dist, bin]) mkdirSync(folder, { recursive: true });
  const asked = join(root, name, "asked");
  writeFileSync(asked, "");
  // Called as `nfpm package --config FILE --packager KIND --target FILE`.
  program(join(bin, "nfpm"), `cat "$3" >>"${asked}"; : >"$7"`);
  for (const cpu of ["x86_64", "aarch64"]) {
    const stem = `phux-v9.9.9-${cpu}-unknown-linux-gnu`;
    mkdirSync(join(root, name, stem));
    program(join(root, name, stem, "phux"), body);
    const tar = ["tar", "-czf", join(dist, `${stem}.tar.gz`), "-C", join(root, name), stem];
    expect(Bun.spawnSync(tar).exitCode).toBe(0);
  }
  const ran = Bun.spawnSync(
    ["bash", join(ROOT, "packaging/pack-linux-packages.sh"), "v9.9.9", dist],
    { env: { PATH: `${bin}:${process.env["PATH"] ?? ""}`, HOME: root } },
  );
  const said = ran.stdout.toString() + ran.stderr.toString();
  return { code: ran.exitCode ?? -1, said, asked: readFileSync(asked, "utf8") };
}

test.skipIf(process.platform !== "linux")(
  "the packages have the manual and the completions",
  () => {
    const { code, asked } = packed("whole", 'echo "$@"');
    expect(code).toBe(0);
    for (const file of ["man1/phux.1", "completions/phux", "_phux", "phux.fish"]) {
      expect(asked).toContain(file);
    }
  },
);

test.skipIf(process.platform !== "linux")("without one of them there is no package", () => {
  const fails = packed("no-man", '[ "$1" != man ] && echo "$@"');
  expect([fails.code, fails.asked]).toEqual([1, ""]);
  expect(fails.said).toContain("does not print `phux man`");
  const silent = packed("no-zsh", '[ "$2" = zsh ] || echo "$@"');
  expect([silent.code, silent.asked]).toEqual([1, ""]);
  expect(silent.said).toContain("does not print `phux completion zsh`");
});
