// Stands between a client and its server for the live checks, and changes what passes.
import { connect, createServer, type Server as Listener, type Socket } from "node:net";

/** What one connection does to its traffic. */
export interface Tamper {
  /** Bytes for the server, however they are cut up. */
  up(data: Buffer): Buffer;
  /** One whole frame for the client: its length in four bytes, its type, its body. */
  down(frame: Buffer): Buffer;
}

export async function relay(socket: string, server: string, each: () => Tamper): Promise<Listener> {
  const listener = createServer((client: Socket) => {
    const upstream = connect(server);
    const tamper = each();
    let rest = Buffer.alloc(0);
    client.on("data", (data: Buffer) => {
      upstream.write(tamper.up(data));
    });
    upstream.on("data", (data: Buffer) => {
      rest = Buffer.concat([rest, data]);
      while (rest.length >= 5 && rest.length >= 4 + rest.readUInt32BE(0)) {
        const end = 4 + rest.readUInt32BE(0);
        client.write(tamper.down(Buffer.from(rest.subarray(0, end))));
        rest = rest.subarray(end);
      }
    });
    const end = (): void => {
      client.destroy();
      upstream.destroy();
    };
    for (const side of [client, upstream]) side.on("close", end).on("error", end);
  });
  const ready = Promise.withResolvers<undefined>();
  listener.listen(socket, () => {
    ready.resolve(undefined);
  });
  await ready.promise;
  return listener;
}
