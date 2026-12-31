import { expect, test } from "bun:test";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readlinkSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";

const PARTS = join(ROOT, "packaging/blood-desktop");
const PLIST = join(PARTS, "Info.plist");
const HDIUTIL = join(PARTS, "hdiutil.sh");
const part = (name: string) => readFileSync(join(PARTS, name));

function start(...command: string[]) {
  const { exitCode, stderr } = Bun.spawnSync(command, {
    env: { ...process.env, HDIUTIL_LIMIT: "30" },
    stdout: "pipe",
    stderr: "pipe",
    timeout: 260_000,
  });
  return { exitCode, said: `${command.join(" ")}: ${stderr.toString()}` };
}

function run(...command: string[]): void {
  const { exitCode, said } = start(...command);
  expect(exitCode, said).toBe(0);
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
    const [app, image, mount, copy] = ["Signed.app", "out.dmg", "mount", "copy"].map((name) =>
      join(work, name),
    ) as [string, string, string, string];
    let mounted = false;
    try {
      mkdirSync(join(app, "Contents"), { recursive: true });
      cpSync(PLIST, join(app, "Contents/Info.plist"));
      const made = start("bash", join(PARTS, "image.sh"), app, image);
      if (!process.env["CI"] && made.said.includes("waits for a person")) {
        // The state of this Mac's screen, and not a fault of the script.
        console.warn(`NOT TESTED, what is in the disk image. ${made.said}`);
        return;
      }
      expect(made.exitCode, made.said).toBe(0);
      run(HDIUTIL, "attach", "-readonly", "-nobrowse", "-mountpoint", mount, image);
      mounted = true;
      // Not read in this process: macOS may ask first, and no time limit ends a read.
      run("ditto", mount, copy);
      expect(readFileSync(join(copy, ".background.tiff"))).toEqual(part("image.tiff"));
      expect(readFileSync(join(copy, ".DS_Store"))).toEqual(part("image.DS_Store"));
      expect(readFileSync(join(copy, "Phux Blood.app/Contents/Info.plist"))).toEqual(
        part("Info.plist"),
      );
      expect(readlinkSync(join(copy, "Applications"))).toBe("/Applications");
    } finally {
      if (mounted) run(HDIUTIL, "detach", mount);
      rmSync(work, { recursive: true, force: true });
    }
  },
  600_000,
);

/** Runs hdiutil.sh with an hdiutil whose helper, in a process group of its own, never ends. */
async function stuck(limit: string, during: (script: Bun.Subprocess) => void) {
  const work = mkdtempSync(join(tmpdir(), "phux stuck "));
  const helper = join(work, "helper");
  try {
    writeFileSync(
      join(work, "hdiutil"),
      `#!/bin/bash\nset -m\nsleep 300 &\necho $! >"${helper}.new"\nmv "${helper}.new" "${helper}"\nwait\n`,
      { mode: 0o755 },
    );
    // A caller between, as image.sh is.
    const script = Bun.spawn(["bash", "-c", '"$0" create; exit $?', HDIUTIL], {
      env: {
        ...process.env,
        PATH: `${work}:${process.env.PATH}`,
        HDIUTIL_LIMIT: limit,
        TMPDIR: work,
      },
      stderr: "pipe",
      detached: true,
    });
    while (!existsSync(helper)) await Bun.sleep(20);
    const pid = Number(readFileSync(helper, "utf8"));
    // The script looks for helpers five times a second.
    await Bun.sleep(1000);
    during(script);
    // Its end closes stderr, also when the caller went first.
    const said = await new Response(script.stderr).text();
    expect(() => process.kill(pid, 0)).toThrow();
    return { said, code: await script.exited };
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

test.skipIf(process.platform !== "darwin")(
  "an hdiutil that hangs is ended with its helpers and says so",
  async () => {
    const { said, code } = await stuck("3", () => {});
    expect(code).toBe(124);
    expect(said).toMatch(/hdiutil create did not finish in \d+s/);
    expect(said).toContain("It waited for sleep.");
  },
  90_000,
);

test.skipIf(process.platform !== "darwin")(
  "hdiutil ends with its helpers when its caller is killed",
  async () => {
    const { said } = await stuck("60", (caller) => caller.kill("SIGKILL"));
    expect(said).toContain("hdiutil create is ended: its caller is gone");
  },
  90_000,
);

test.skipIf(process.platform !== "darwin")(
  "a signal to all of them at once leaves no helper",
  async () => {
    await stuck("60", (caller) => process.kill(-caller.pid, "SIGTERM"));
  },
  90_000,
);
