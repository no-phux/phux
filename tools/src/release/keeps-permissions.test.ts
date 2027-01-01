// An update is the same app to a Mac, which then leaves it the permissions it has.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { capture } from "../lib/process.ts";
import { repoPath } from "../lib/repo.ts";

const TEAM = "AE44G4MFLU";
let work = "";

/** A program whose text stands for its signature: who it is, whose, and what it asks of an update. */
const program = (file: string, id: string, team = TEAM, asks = `${id} of ${TEAM}`): void => {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, `Identifier=${id}\nTeamIdentifier=${team}\ndesignated => ${asks}\n`);
};

const app = (folder: string, name: string, id: string, team?: string, helperTeam?: string) => {
  const at = join(work, folder, name);
  program(join(at, "signature"), id, team);
  program(join(at, "Contents/MacOS/helper"), "helper", helperTeam);
  return at;
};

const TOOLS = {
  // An app's signature is a file in it.
  codesign: `for file; do :; done
[ ! -d "$file" ] || file="$file/signature"
case "$1" in
  -dv) cat "$file" >&2 ;;
  -d) grep '^designated' "$file" ;;
  --verify)
    id="$(sed -n 's/^Identifier=//p' "$file")" team="$(sed -n 's/^TeamIdentifier=//p' "$file")"
    [ "$2" = "-R=$id of $team" ] ;;
esac`,
  curl: `while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift ;; https:*) from="$1" ;; esac; shift; done
exec cp "$PUBLISHED/$(basename "$from")" "$out"`,
};

beforeAll(() => {
  work = mkdtempSync(join(tmpdir(), "keeps-permissions."));
  for (const [name, text] of Object.entries(TOOLS)) {
    mkdirSync(join(work, "bin"), { recursive: true });
    writeFileSync(join(work, "bin", name), `#!/bin/sh\n${text}\n`);
    chmodSync(join(work, "bin", name), 0o755);
  }
  const published = join(work, "published");
  mkdirSync(published);
  const stable = { products: { phux: { release: "v1.2.3" } } };
  writeFileSync(join(published, "stable.json"), JSON.stringify(stable));
  app("old/phux-server", "phux Server.app", "sh.phux.server");
  app("old/phux-desktop", "Phux.app", "sh.phux.blood");
  program(join(work, "old/phux/phux"), "phux");
  for (const asset of ["phux", "phux-server", "phux-desktop"]) {
    const archive = `${asset}-v1.2.3-aarch64-apple-darwin.tar.gz`;
    capture(["tar", "-czf", join(published, archive), "-C", join(work, "old"), asset]);
    const sum = new Bun.CryptoHasher("sha256").update(readFileSync(join(published, archive)));
    writeFileSync(join(published, `${archive}.sha256`), `${sum.digest("hex")}  ${archive}\n`);
  }
});

afterAll(() => {
  rmSync(work, { recursive: true, force: true });
});

const keeps = (...signed: string[]): { passed: boolean; said: string } => {
  const ran = Bun.spawnSync(["bash", repoPath("packaging/keeps-permissions.sh"), ...signed], {
    env: {
      ...process.env,
      PATH: `${join(work, "bin")}:${process.env["PATH"] ?? ""}`,
      PUBLISHED: join(work, "published"),
    },
  });
  return { passed: ran.exitCode === 0, said: ran.stdout.toString() + ran.stderr.toString() };
};

test("what is signed as before passes, and so does what nobody gives a permission", () => {
  const server = app("same", "phux Server.app", "sh.phux.server");
  // An app may have another name than before.
  const desktop = app("same", "Phux Blood.app", "sh.phux.blood");
  program(join(work, "same/phux"), "phux");
  program(join(work, "same/bphux"), "bphux", "SOMEBODY");
  const files = [join(work, "same/phux"), join(work, "same/bphux")];
  for (const signed of [[server], [desktop], files])
    expect([signed, keeps(...signed)]).toMatchObject([signed, { passed: true }]);
});

test("another name, another team or a helper of another team fails", () => {
  for (const [folder, id, team, helper] of [
    ["id", "sh.phux.other", TEAM, TEAM],
    ["team", "sh.phux.server", "SOMEBODY", TEAM],
    ["helper", "sh.phux.server", TEAM, "SOMEBODY"],
  ] as const) {
    const { passed, said } = keeps(app(folder, "phux Server.app", id, team, helper));
    expect([folder, passed]).toEqual([folder, false]);
    expect(said).toContain("v1.2.3");
  }
});

test("what asks for more than the new one has fails, also with the same name and team", () => {
  program(join(work, "old/phux/phux"), "phux", TEAM, "another certificate");
  const archive = join(work, "published/phux-v1.2.3-aarch64-apple-darwin.tar.gz");
  capture(["tar", "-czf", archive, "-C", join(work, "old"), "phux"]);
  const sum = new Bun.CryptoHasher("sha256").update(readFileSync(archive)).digest("hex");
  writeFileSync(`${archive}.sha256`, `${sum}  ${basename(archive)}\n`);
  program(join(work, "asks/phux"), "phux");
  const { passed, said } = keeps(join(work, "asks/phux"));
  expect(passed).toBe(false);
  expect(said).toContain("another certificate");
});

test("whatever gets Apple's signature is held against it, before Apple has it", () => {
  const sign = readFileSync(repoPath("packaging/sign-macos-desktop.sh"), "utf8");
  for (const [from, what] of [
    ["if [[ ${#binaries[@]} -gt 0 ]]", '"${binaries[@]}"'],
    ["# Sign bundled executables", '"$app"'],
  ] as const) {
    const part = sign.slice(sign.indexOf(from));
    const check = part.indexOf(`/keeps-permissions.sh" ${what}\n`);
    expect([from, check]).not.toEqual([from, -1]);
    expect(check).toBeGreaterThan(part.indexOf("sign --force"));
    expect(check).toBeLessThan(part.indexOf("notarize "));
  }
});
