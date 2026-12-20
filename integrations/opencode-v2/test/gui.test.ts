import { expect, test } from "bun:test";
import { runInNewContext } from "node:vm";

const source = await Bun.file(new URL("../gui/init.js", import.meta.url)).text();
const manifest = Bun.TOML.parse(await Bun.file(new URL("../gui/plugin.toml", import.meta.url)).text());
const directory = "/work/project name";

function desktop(options = {}) {
  const module = { exports: undefined as any };
  const timers: Array<() => void> = [];
  runInNewContext(source, { module, setTimeout: (fn: () => void) => timers.push(fn),
    require: () => ({ defineWindow: (setup: any) => setup }) });
  const requests: any[] = [];
  const selections: any[] = [];
  const errors: string[] = [];
  const host = { local: true, writable: true, id: "ses_one", command: null as any, ok: true, listed: true };
  const services = {
    Toast: { Error: (_: string, detail: string) => errors.push(detail) },
    Sessions: { Routed: () => ({ id: host.id, directory, serverId: "local" }) },
    Server: {
      IsLocal: () => host.local,
      async RequestAsync(...args: any[]) {
        requests.push(args);
        return { ok: host.ok, json: { data: { id: "pty_1" } } };
      },
    },
    Layout: { OpenPanel: (...args: any[]) => selections.push(args) },
    Terminal: {
      List: () => [{ id: "other" }, { id: "pty_1", hidden: !host.listed }],
      Available: () => host.writable,
      Select: (...args: any[]) => selections.push(args),
    },
  };
  module.exports({
    options, GetService: (name: keyof typeof services) => services[name],
    AddCommand(command: any) { host.command = command; },
  });
  return { host, requests, selections, errors, timers };
}

test("opens one native terminal in the routed session without a custom panel", async () => {
  expect(manifest.capabilities).toEqual(["terminal", "server-write"]);
  const { host, requests, selections } = desktop();
  await host.command.run();
  expect(requests).toEqual([["POST", "/api/experimental/session/ses_one/terminal", {
    command: "phux", args: ["native", "create", "-s", "opencode", "-c", directory],
    env: {}, cwd: directory, title: "Phux",
  }, { server: "local", directory }]]);
  expect(selections).toEqual([
    ["terminal:main", { sessionId: "ses_one", instance: "pty_1" }],
    ["ses_one", "pty_1", true],
  ]);
});

test("waits for the exact tab and never creates a fallback shell", async () => {
  const { host, requests, selections, timers, errors } = desktop();
  host.listed = false;
  await host.command.run("@7");
  expect(selections).toEqual([]);
  host.listed = true;
  timers.shift()!();
  expect(selections[0]).toEqual(["terminal:main", { sessionId: "ses_one", instance: "pty_1" }]);
  host.listed = false;
  await host.command.run();
  for (let i = 0; i < 41 && timers.length; i++) timers.shift()!();
  expect(errors).toHaveLength(1);
  expect(requests).toHaveLength(2);
  expect(timers).toHaveLength(0);
});

test("exact attach respects socket and does not steal focus after navigation", async () => {
  const { host, requests, selections } = desktop({ executable: "/bin/phux", socket: "/tmp/a b" });
  const pending = host.command.run(" @7 ");
  host.id = "ses_two";
  await pending;
  expect(requests[0][2].args).toEqual(["--socket", "/tmp/a b", "native", "attach", "@7"]);
  expect(requests[0][2].command).toBe("/bin/phux");
  expect(selections).toEqual([]);
});

test("remote, read-only, invalid and failed requests never select a fallback", async () => {
  const { host, requests, selections, errors } = desktop();
  host.local = false;
  await host.command.run();
  host.local = true;
  host.writable = false;
  await host.command.run();
  host.writable = true;
  for (const target of ["@7 --shell", "@0", "@4294967296"]) await host.command.run(target);
  expect(requests).toHaveLength(0);
  host.ok = false;
  await host.command.run();
  expect(errors).toHaveLength(4);
  expect(selections).toHaveLength(0);
  const invalid = desktop({ socket: " " });
  await invalid.host.command.run();
  expect(invalid.requests).toHaveLength(0);
});
