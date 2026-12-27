import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { connect, createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { lateBy, latePhux, lateServer } from "./late.ts";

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
  const relay = await lateServer(join(folder, "s"), join(folder, "late"), LATE);
  try {
    const began = performance.now();
    let said = "";
    const over = Promise.withResolvers<undefined>();
    const app = connect(relay.socket);
    app.write("three");
    app.on("data", (data) => (said += String(data)));
    app.on("close", () => {
      over.resolve(undefined);
    });
    await over.promise;
    expect(said).toBe("one two three");
    expect(performance.now() - began).toBeGreaterThan(LATE * 0.9);

    mkdirSync(join(folder, "bin"));
    latePhux("/bin/echo", folder, join(folder, "bin"), LATE);
    const asked = performance.now();
    const ran = Bun.spawnSync([join(folder, "bin", "phux"), "host", "ls"]);
    expect(ran.stdout.toString()).toBe("host ls\n");
    expect(performance.now() - asked).toBeGreaterThan(LATE * 0.9);
  } finally {
    relay.listener.close();
    server.close();
    rmSync(folder, { recursive: true });
  }
});
