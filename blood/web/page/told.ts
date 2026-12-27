// What the client tells the terminal beside the cells: pictures, what is copied, a bell, whether the pointer's every move
// is wanted. It writes a few fixed forms only, and all else is passed over.

export type Told =
  | { is: "picture"; at: { col: number; row: number }; keys: Map<string, string>; data: string }
  | { is: "copy"; text: string }
  | { is: "bell" }
  | { is: "motion"; on: boolean };

const FORMS =
  // oxlint-disable-next-line no-control-regex -- a terminal is told things with these
  /\x1b_G([^;\x1b]*)(?:;([^\x1b]*))?\x1b\\|\x1b\[(\d+);(\d+)H|\x1b\]52;c;([^\x07\x1b]*)(?:\x07|\x1b\\)|\x1b\[\?(\d+)([hl])|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|(\x07)/g;

export function toldIn(text: string): Told[] {
  const all: Told[] = [];
  let at = { col: 0, row: 0 };
  for (const [, keys, data, row, col, copied, mode, on, bell] of text.matchAll(FORMS)) {
    if (keys !== undefined) all.push({ is: "picture", at, keys: pairs(keys), data: data ?? "" });
    else if (row !== undefined) at = { col: Number(col) - 1, row: Number(row) - 1 };
    else if (copied !== undefined && copied !== "?")
      all.push({ is: "copy", text: decoded(copied) });
    else if (mode === "1003") all.push({ is: "motion", on: on === "h" });
    else if (bell !== undefined) all.push({ is: "bell" });
  }
  return all;
}

function pairs(text: string): Map<string, string> {
  return new Map(text.split(",").map((pair) => [pair.slice(0, 1), pair.slice(2)]));
}

export function bytesIn(base64: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
}

function decoded(base64: string): string {
  return new TextDecoder().decode(bytesIn(base64));
}
