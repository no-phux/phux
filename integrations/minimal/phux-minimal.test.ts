import { expect, test } from "bun:test";
import { chmodSync, existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { editDefaults, renderLoadout } from "./files.ts";
import { renderSystemd } from "./service.ts";
import { Memory, hubEndpoint, loadJoined, parseSessions, satelliteName, sync } from "./sync.ts";

// Fakes for `phux` and `min` that log every call and keep the satellite
// registry in a file, so a sync pass runs end to end without either.
const FAKE_PHUX = `#!/bin/sh
echo "$*" >> "$T/phux.log"
case "$1 $2" in
  "host ls") printf '{"hosts":['; sep=; while read -r n; do printf '%s{"name":"%s"}' "$sep" "$n"; sep=,; done < "$T/sats"; echo ']}' ;;
  "host ticket") echo "$3" >> "$T/sats"; echo '{"ticket_id":"t-1","join_code":"phux://satellite?code"}' ;;
  "host rm") grep -vx "$3" "$T/sats" > "$T/sats.new"; mv "$T/sats.new" "$T/sats"; echo '{"revoked_credentials":1}' ;;
esac
`;
const FAKE_MIN = `#!/bin/sh
case "$3" in
  list) cat "$T/sessions.json" ;;
  exec) case "$7" in *"host join"*) cat > "$T/code"; [ ! -e "$T/join-fails" ] || { echo boom >&2; exit 1; } ;; esac ;;
esac
`;

function world(sessions: object[]) {
  const dir = mkdtempSync(join(tmpdir(), "phux-minimal-"));
  for (const [name, body] of [
    ["phux", FAKE_PHUX],
    ["min", FAKE_MIN],
  ]) {
    writeFileSync(join(dir, name), body);
    chmodSync(join(dir, name), 0o755);
  }
  writeFileSync(join(dir, "sats"), "");
  writeFileSync(join(dir, "sessions.json"), JSON.stringify({ sessions }));
  process.env.T = dir;
  process.env.MINIMAL_PHUX_BIN = join(dir, "phux");
  const ctx = {
    min: join(dir, "min"),
    hub: "host.min.internal:8788",
    record: join(dir, "boxes.json"),
  };
  const log = () =>
    existsSync(join(dir, "phux.log")) ? readFileSync(join(dir, "phux.log"), "utf8") : "";
  return { dir, ctx, log };
}

const box = { id: "0123456789abcdef", name: "api", status: "active" };

test("a running box joins, gets its session, and is forgotten once destroyed", () => {
  const { dir, ctx, log } = world([box]);
  sync(ctx, new Memory());
  expect(readFileSync(join(dir, "code"), "utf8")).toBe("phux://satellite?code\n");
  expect(loadJoined(ctx.record).boxes).toEqual({ [box.id]: "min-api" });
  expect(log()).toContain(
    "host ticket min-api --hub host.min.internal:8788 --expires-in 5m --json",
  );
  expect(log()).toContain(`new --json --ephemeral -s min-api -e PATH=${dir}:`);
  expect(log()).toContain(`-- ${ctx.min} session attach ${box.id}`);

  writeFileSync(join(dir, "sessions.json"), JSON.stringify({ sessions: [] }));
  sync(ctx, new Memory());
  expect(log()).toContain("host rm min-api --role satellite --json");
  expect(loadJoined(ctx.record)).toEqual({ boxes: {}, minted: new Set() });
});

test("a failed join withdraws the ticket and the entry it registered", () => {
  const { dir, ctx, log } = world([box]);
  writeFileSync(join(dir, "join-fails"), "");
  const memory = new Memory();
  sync(ctx, memory);
  expect(log()).toContain("workload revoke t-1");
  expect(readFileSync(join(dir, "sats"), "utf8")).toBe("");
  expect(loadJoined(ctx.record)).toEqual({ boxes: {}, minted: new Set() });
  expect(memory.failed.get(box.id)?.reason).toBe("boom");
});

test("a satellite of the same name this script did not mint is left alone", () => {
  const { dir, ctx, log } = world([box]);
  writeFileSync(join(dir, "sats"), "min-api\n");
  sync(ctx, new Memory());
  expect(log()).not.toContain("host ticket");
  expect(log()).not.toContain("host rm");
  expect(readFileSync(join(dir, "sats"), "utf8")).toBe("min-api\n");
});

test("satellite names are prefixed, sanitized and unique", () => {
  expect(satelliteName({ ...box, name: " a/b:c d " }, new Set())).toBe("min-a-b-c-d");
  expect(satelliteName({ ...box, name: undefined }, new Set())).toBe("min-01234567");
  expect(satelliteName(box, new Set(["min-api"]))).toBe("min-api-01234567");
});

test("sessions parse from min's JSON and skip rows without an id", () => {
  const body = JSON.stringify({
    sessions: [{ id: "a", name: "", status: "active", project_path: "/p" }, { name: "x" }],
  });
  expect(parseSessions(body)).toEqual([
    { id: "a", name: undefined, status: "active", project: "/p" },
  ]);
});

test("boxes dial host.min.internal on a loopback or wildcard QUIC port only", () => {
  const status = (addr: string) => ({
    remote_listeners: [{ transport: "quic", bound: true, addr }],
  });
  expect(hubEndpoint(undefined, status("0.0.0.0:8788"))).toBe("host.min.internal:8788");
  expect(hubEndpoint(undefined, status("[::1]:9000"))).toBe("host.min.internal:9000");
  expect(() => hubEndpoint(undefined, status("100.64.0.1:8788"))).toThrow("loopback");
  expect(hubEndpoint("h:1", undefined)).toBe("h:1");
});

test("default_loadouts gains and loses phux once and keeps the rest of the file", () => {
  expect(editDefaults("", "phux", true)).toBe('\n[loadouts]\ndefault_loadouts = ["phux"]\n');
  const config = '# mine\n[loadouts]\ndefault_loadouts = ["base"] # keep\n\n[other]\nx = 1\n';
  const added = editDefaults(config, "phux", true)!;
  expect(added).toBe(
    '# mine\n[loadouts]\ndefault_loadouts = ["base", "phux"] # keep\n\n[other]\nx = 1\n',
  );
  expect(editDefaults(added, "phux", true)).toBeUndefined();
  expect(editDefaults(added, "phux", false)).toBe(config);
  expect(editDefaults("[loadouts]\nother = 1\n", "phux", true)).toBe(
    '[loadouts]\ndefault_loadouts = ["phux"]\nother = 1\n',
  );
});

test("the loadout patches the binary onto PATH and starts the server", () => {
  const loadout = Bun.TOML.parse(renderLoadout('/a "b"/phux')) as any;
  expect(loadout.patches).toEqual([{ dest: ".local/bin/phux", source: '/a "b"/phux' }]);
  expect(loadout.lifecycle_hooks[0].on_activate.value).toContain("phux server --ensure");
});

test("the systemd unit quotes what systemd would unescape", () => {
  const unit = renderSystemd({
    label: "l",
    argv: ["/x y/bun", "$HOME", "50%"],
    env: [["A", 'q"']],
    log: "/log",
  });
  expect(unit).toContain('ExecStart="/x y/bun" "$$HOME" "50%%"');
  expect(unit).toContain('Environment="A=q\\""');
});
