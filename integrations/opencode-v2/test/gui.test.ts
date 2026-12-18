import { expect, test } from "bun:test";
import { runInNewContext } from "node:vm";

const source = await Bun.file(new URL("../gui/init.js", import.meta.url)).text();
const manifest = Bun.TOML.parse(await Bun.file(new URL("../gui/plugin.toml", import.meta.url)).text());

function desktop(options = {}) {
  const module = { exports: undefined as any };
  const ui = { terminalSurface: (props: any) => props, button: (props: any) => props, text: String };
  runInNewContext(source, { module, require(name: string) {
    if (name === "@opencode/ui") return ui;
    if (name === "@opencode/plugin") return { defineWindow: (setup: any) => setup };
    throw new Error(name);
  } });
  const tabs: any[] = [];
  const toggles: string[] = [];
  const errors: string[] = [];
  const host = { local: true, writable: true, panel: null as any, command: null as any, dispose: () => {} };
  const services = {
    Toast: { Error: (message: string) => errors.push(message) },
    Server: { IsLocal: () => host.local },
    Layout: { TogglePanel: (id: string) => toggles.push(id) },
    Terminal: {
      Available: () => host.writable,
      Create(spec: any) {
        const tab = {
          spec, Id: String(tabs.length), closed: false, exit: () => {},
          Close() { tab.closed = true; },
          Exited: { Once(f: () => void) { tab.exit = f; return { Disconnect() {} }; } },
        };
        tabs.push(tab);
        return tab;
      },
    },
  };
  module.exports({
    options, GetService: (name: keyof typeof services) => services[name],
    AddPanel(panel: any) { host.panel = panel; return { Refresh() {} }; },
    AddCommand(command: any) { host.command = command; },
    Disposing: { Connect(f: () => void) { host.dispose = f; } },
  });
  return { host, tabs, toggles, errors };
}

const props = { sessionId: "one", directory: "/work/project name", active: true };

test("a malformed socket does not fall back to the default server", () => {
  const { host, tabs, errors } = desktop({ socket: " " });
  host.panel.onFocus(props);
  expect(tabs).toHaveLength(0);
  expect(errors).toEqual(["Invalid Phux configuration"]);
});

test("native Phux panel owns only the attach clients it starts", () => {
  expect(manifest.capabilities).toEqual(["terminal"]);
  const { host, tabs, toggles } = desktop();
  host.command.run();
  expect(toggles).toEqual([host.panel.id]);
  host.panel.onFocus(props);
  host.panel.onFocus(props);
  expect(tabs).toHaveLength(1);
  expect(tabs[0].spec).toEqual({ directory: props.directory, title: "Phux", command: "phux", args: ["attach"] });
  expect(host.panel.render({}, props).session).toBe(tabs[0]);
  host.panel.onFocus({ ...props, sessionId: "two" });
  host.panel.onClose(props);
  expect(tabs.map(t => t.closed)).toEqual([true, false]);
  host.dispose();
  expect(tabs[1].closed).toBe(true);
});

test("remote, read-only and restored panels never auto-launch", () => {
  const { host, tabs, toggles } = desktop({ executable: "/bin/phux", socket: "/tmp/a b" });
  host.local = false;
  host.command.run();
  host.panel.onFocus(props);
  host.local = true;
  host.writable = false;
  host.panel.onFocus(props);
  expect(toggles).toEqual([]);
  host.writable = true;
  host.panel.onFocus({ ...props, restored: true });
  expect(tabs).toHaveLength(0);
  host.panel.render({}, props).onPress();
  expect(tabs[0].spec.args).toEqual(["--socket", "/tmp/a b", "attach"]);
  expect(tabs[0].spec.command).toBe("/bin/phux");
  tabs[0].exit();
  host.panel.render({}, props).onPress();
  tabs[0].exit();
  expect(host.panel.render({}, props).session).toBe(tabs[1]);
});
