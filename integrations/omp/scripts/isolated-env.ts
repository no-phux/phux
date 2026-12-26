import { join } from "node:path";
import { paneStandIn } from "./pane-stand-in.js";

/** Nothing of whoever runs a smoke test: every home and socket is in `root`. */
export async function isolatedEnv(root: string, binary: string) {
  return {
    PATH: "/usr/bin:/bin:/usr/sbin:/sbin", HOME: join(root, "home"), SHELL: "/bin/sh",
    XDG_CONFIG_HOME: join(root, "config"), XDG_DATA_HOME: join(root, "data"),
    XDG_CACHE_HOME: join(root, "cache"), XDG_STATE_HOME: join(root, "state"), XDG_RUNTIME_DIR: join(root, "runtime"),
    PI_CODING_AGENT_DIR: join(root, "agent"),
    // The name says which protocol a phux that has both serves: phux2.sock is 2.0.
    PHUX_SOCKET: join(root, process.env.PHUX_SMOKE_SOCKET ?? "server.sock"),
    PHUX_BIN: await paneStandIn(root, binary), NO_COLOR: "1",
  };
}
