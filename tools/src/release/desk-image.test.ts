import { expect, test } from "bun:test";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";

const PARTS = join(ROOT, "packaging/blood-desktop");
const PLIST = join(PARTS, "Info.plist");
const part = (name: string) => readFileSync(join(PARTS, name));

function run(...command: string[]): void {
  const result = Bun.spawnSync(command, { stdout: "pipe", stderr: "pipe" });
  expect(result.exitCode, result.stderr.toString()).toBe(0);
}

test("the window of the disk image is laid out for the app's name", () => {
  const name = /<key>CFBundleName<\/key>\s*<string>(.*)<\/string>/.exec(
    part("Info.plist").toString(),
  )?.[1];
  const layout = part("image.DS_Store");
  // Finder keeps names as UTF-16, big end first, and the picture's place in an alias.
  for (const icon of [`${name}.app`, "Applications"])
    expect(
      layout.includes(Buffer.from(icon, "utf16le").swap16()),
      `${icon}: run image.py again`,
    ).toBe(true);
  expect(layout.includes(`${name}:.background.tiff`), "run image.py again").toBe(true);
  // With this record Finder of macOS 26.2 shows no picture.
  expect(layout.includes("pBBk")).toBe(false);
});

test.skipIf(process.platform !== "darwin")(
  "the disk image has the arrow between the app and Applications",
  () => {
    const work = mkdtempSync(join(tmpdir(), "phux image "));
    const [app, image, mount] = ["Signed.app", "out.dmg", "mount"].map((name) =>
      join(work, name),
    ) as [string, string, string];
    let mounted = false;
    try {
      mkdirSync(join(app, "Contents"), { recursive: true });
      cpSync(PLIST, join(app, "Contents/Info.plist"));
      run("bash", join(PARTS, "image.sh"), app, image);
      run("hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, image);
      mounted = true;
      expect(readFileSync(join(mount, ".background.tiff"))).toEqual(part("image.tiff"));
      expect(readFileSync(join(mount, ".DS_Store"))).toEqual(part("image.DS_Store"));
      expect(readFileSync(join(mount, "Phux Blood.app/Contents/Info.plist"))).toEqual(
        part("Info.plist"),
      );
      expect(readlinkSync(join(mount, "Applications"))).toBe("/Applications");
    } finally {
      if (mounted) run("hdiutil", "detach", mount);
      rmSync(work, { recursive: true, force: true });
    }
  },
  120_000,
);
