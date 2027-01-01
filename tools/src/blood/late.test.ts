import { expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { connect, createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { detour, lateBy, lateServer, wrapPhux } from "./late.ts";

const LATE = 200;

test("a delay that is no number is refused, so that no run is on time by mistake", () => {
  expect([undefined, "", "0", "300"].map(lateBy)).toEqual([0, 0, 0, 300]);
  for (const bad of ["300ms", "-1", "0.3"]) expect(() => lateBy(bad)).toThrow("DESK_LATE");
});

test("the app hears late what the server and phux say, and all of it in order", async () => {
  const folder = mkdtempSync(join(tmpdir(), "late-"));
  const server = createServer((app) => {
    app.write("one ");
    app.on("data", (data) => app.end(`two ${String(data)}`));
  });
  server.listen(join(folder, "s"));
  const way = detour(join(folder, "s"), join(folder, "late"));
  const end = await lateServer(way, LATE);
  try {
    const began = performance.now();
    let said = "";
    const over = Promise.withResolvers<undefined>();
    const app = connect(way.socket);
    app.write("three");
    app.on("data", (data) => (said += String(data)));
    app.on("close", () => {
      over.resolve(undefined);
    });
    await over.promise;
    expect(said).toBe("one two three");
    expect(performance.now() - began).toBeGreaterThan(LATE * 0.9);

    mkdirSync(join(folder, "bin"));
    wrapPhux("/bin/echo", folder, join(folder, "bin"), LATE, { way });
    const asked = performance.now();
    const ran = Bun.spawnSync([join(folder, "bin", "phux"), "host", "ls"]);
    expect(ran.stdout.toString()).toBe("host ls\n");
    const there = Bun.spawnSync([join(folder, "bin", "phux"), "--socket", way.socket, "ls"]);
    expect(there.stdout.toString()).toBe(`--socket ${way.server} ls\n`);
    expect(performance.now() - asked).toBeGreaterThan(LATE * 0.9);
  } finally {
    end();
    server.close();
    rmSync(folder, { recursive: true });
  }
});

test("the way is closed while the server is gone, and open again when it is back", async () => {
  const folder = mkdtempSync(join(tmpdir(), "late-"));
  const serve = () => createServer((app) => app.destroy()).listen(join(folder, "s"));
  const way = detour(join(folder, "s"), join(folder, "late"));
  const first = serve();
  const end = await lateServer(way, 0);
  let second: ReturnType<typeof serve> | undefined;
  const until = async (is: boolean): Promise<void> => {
    while (existsSync(way.socket) !== is) await Bun.sleep(5);
  };
  try {
    await until(true);
    first.close();
    // One that was there hears that it is gone.
    connect(way.socket).on("error", () => undefined);
    await until(false);
    second = serve();
    await until(true);
  } finally {
    end();
    second?.close();
    rmSync(folder, { recursive: true });
  }
});
