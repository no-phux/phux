// Writes the server's own metadata, which no command of phux does for every key.
import { connect } from "node:net";
import { field, number } from "./two-peer.ts";

const HELLO = 0x01;
const SET_METADATA = 0x51;
const CAPS = "00050703010000020000000000000000000000000004000000800000";

const frame = (kind: number, body: Buffer): Buffer =>
  Buffer.concat([number(body.length + 1, 4), Buffer.from([kind]), body]);

/** Nothing answers it, so whoever needs it done looks for what it does. */
export async function setServerMetadata(path: string, key: string, value: string): Promise<void> {
  const socket = connect(path);
  const hello = Buffer.concat([
    field(1, Buffer.from("probe")),
    field(2, number(1, 2)),
    field(3, number(0, 2)),
    field(4, number(0, 2)),
    field(5, Buffer.from(CAPS, "hex")),
  ]);
  const greeted = Promise.withResolvers<void>();
  socket.once("data", () => {
    greeted.resolve();
  });
  socket.once("error", greeted.reject);
  socket.write(frame(HELLO, hello));
  await greeted.promise;
  const set = [
    field(1, number(0, 4)),
    field(2, number(2, 1)),
    field(3, Buffer.from(key)),
    field(4, Buffer.from(value)),
  ];
  socket.write(frame(SET_METADATA, Buffer.concat(set)));
  // The server hangs up once it has read everything.
  const closed = new Promise((resolve) => socket.once("close", resolve));
  socket.end();
  await Promise.race([closed, Bun.sleep(2000)]);
  socket.destroy();
}
