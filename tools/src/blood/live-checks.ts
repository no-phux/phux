// The checks that drive the client on a server step by step. Each ends at the first step that fails.
import { besideCheck } from "./live-beside.ts";
import { idleCheck } from "./live-idle.ts";
import { luaCheck, luaServerCheck } from "./live-lua.ts";
import { olderCheck } from "./live-older.ts";
import { pointerCheck } from "./live-pointer.ts";
import { serverChatCheck } from "./live-server-chat.ts";
import { serverFarCheck } from "./live-server-far.ts";
import { serverTilesCheck } from "./live-server-tiles.ts";
import { serverCheck } from "./live-server.ts";
import { showsCheck } from "./live-shows.ts";
import { talkCheck } from "./live-talk.ts";
import { liveCheck } from "./live.ts";

type Check = (client: string, phux: string, say: (line: string) => void) => Promise<void>;

/** `blood-client-live`: against what `phux snapshot` says. */
export const LIVE_CHECKS: Readonly<Record<string, Check>> = {
  "live: shows": showsCheck,
  "live: beside": besideCheck,
  "live: talk": talkCheck,
  "live: lua": luaCheck,
  "live: older": olderCheck,
  "live: idle": idleCheck,
  "live: pointer": pointerCheck,
  "live: screens": liveCheck,
};

/** `blood-client-check`. */
export const CLIENT_CHECKS: Readonly<Record<string, Check>> = {
  "client: server": serverCheck,
  "client: far": serverFarCheck,
  "client: tiles": serverTilesCheck,
  "client: chat": serverChatCheck,
  "client: lua": luaServerCheck,
};
