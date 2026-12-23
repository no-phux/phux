// The TypeScript in docs/creators.md is copied by authors, so it runs here.
// The JSON in that page is played against a host by phux-creator-kit's
// tests/creators/guide.rs.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

interface Lines {
  register(message: object): void;
  send(message: object): void;
  fill(bytes: number): void;
}

async function load(): Promise<new (write: (line: string) => void) => Lines> {
  const page = readFileSync(repoPath("docs/creators.md"), "utf8");
  const code = /```ts\n(.*?)```/s.exec(page)?.[1] ?? "";
  const js = new Bun.Transpiler({ loader: "ts" }).transformSync(code);
  const url = `data:text/javascript;base64,${Buffer.from(js).toString("base64")}`;
  const { Lines } = (await import(url)) as { Lines: new (write: (line: string) => void) => Lines };
  return Lines;
}

test("the guide's credit counter sends in order and never too much", async () => {
  const Lines = await load();
  const sent: string[] = [];
  const lines = new Lines((line) => sent.push(line));
  lines.register({ type: "creator_register" });
  expect(sent).toEqual(['{"type":"creator_register"}\n']);
  // Two characters, four bytes in UTF-8: `{"a":"éé"}` is 12 bytes.
  lines.send({ a: "éé" });
  lines.send({ b: 1 });
  lines.fill(11);
  expect(sent.length).toBe(1);
  lines.fill(1);
  expect(sent.slice(1)).toEqual(['{"a":"éé"}\n']);
  lines.fill(6);
  expect(sent.length).toBe(2);
  lines.fill(1);
  expect(sent.slice(2)).toEqual(['{"b":1}\n']);
});
