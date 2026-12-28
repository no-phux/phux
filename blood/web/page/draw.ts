// Draws the rows that `Screen.show` hands out (`blood/client/screen/cells.blood`) on a canvas.

/** Numbers of a cell: glyph, ink, paper, the color of the line under it, marks. */
const CELL = 5;
/** The glyph is a place in the list of texts. */
const CLUSTER = 0x80000000;
const BOLD = 1,
  DIM = 2,
  ITALIC = 4,
  REVERSE = 32,
  HIDDEN = 64,
  STRIKE = 128,
  OVERLINE = 512;
/** Where a program put a picture by text. The picture is drawn there, and the character never. */
const PICTURE = 0x10eeee;

export type Rows = {
  cols: number;
  rows: number;
  /** Counted from 1, or 0. */
  cursor: number;
  shape: number;
  changed: { y: number; cells: Uint32Array }[];
  texts: string[];
};

export function rowsIn(bytes: Uint8Array): Rows {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let at = 0;
  const next = () => {
    at += 4;
    return view.getUint32(at - 4, true);
  };
  const [cols, rows, cursor, shape, count] = [next(), next(), next(), next(), next()];
  const changed = Array.from({ length: count }, () => {
    const y = next();
    const cells = Uint32Array.from({ length: cols * CELL }, next);
    return { y, cells };
  });
  const utf8 = new TextDecoder();
  const texts = Array.from({ length: next() }, () => {
    const size = next();
    at += size;
    return utf8.decode(bytes.subarray(at - size, at));
  });
  return { cols, rows, cursor, shape, changed, texts };
}

export type Look = { paper: string; ink: string; ansi: readonly string[] };
export const DARK: Look = {
  paper: "#111111",
  ink: "#e6e6e6",
  ansi: [
    "#1f1f1f",
    "#f2777a",
    "#8fcf7f",
    "#e6c15c",
    "#6cb0f5",
    "#cf9bea",
    "#5fcfcf",
    "#cfcfcf",
    "#7f7f7f",
    "#ff9a9c",
    "#aee5a0",
    "#ffdc80",
    "#93c8ff",
    "#e2b8f7",
    "#85e4e4",
    "#ffffff",
  ],
};
export const LIGHT: Look = {
  paper: "#ffffff",
  ink: "#1f1f1f",
  ansi: [
    "#1f1f1f",
    "#b3261e",
    "#2e6b1f",
    "#7a5700",
    "#0b57a4",
    "#7b2fa0",
    "#00696b",
    "#6b6b6b",
    "#595959",
    "#c5362d",
    "#37802a",
    "#8a6500",
    "#1b6cc2",
    "#9140b8",
    "#007f81",
    "#3d3d3d",
  ],
};

function colorOf(raw: number, look: Look, none: string): string {
  const kind = raw >>> 24;
  if (kind === 0) return none;
  if (kind === 3) return `#${(raw & 0xffffff).toString(16).padStart(6, "0")}`;
  return indexed(raw & 255, look);
}

function indexed(n: number, look: Look): string {
  if (n < 16) return look.ansi[n] ?? look.ink;
  if (n > 231) return `rgb(${8 + (n - 232) * 10} ${8 + (n - 232) * 10} ${8 + (n - 232) * 10})`;
  const part = (of: number) => (of === 0 ? 0 : 55 + of * 40);
  const six = n - 16;
  return `rgb(${part(Math.floor(six / 36))} ${part(Math.floor(six / 6) % 6)} ${part(six % 6)})`;
}

/** Lines of boxes by their arms: up 1, right 2, down 4, left 8. Drawn, since those of a font leave gaps. */
const ARMS: Record<string, number> = {
  "─": 10,
  "│": 5,
  "┌": 6,
  "┐": 12,
  "└": 3,
  "┘": 9,
  "├": 7,
  "┤": 13,
  "┬": 14,
  "┴": 11,
  "┼": 15,
  "╴": 8,
  "╵": 1,
  "╶": 2,
  "╷": 4,
};
/** Blocks in eighths of a cell: from the left, from the top, wide, high. */
const BLOCKS: Record<string, readonly [number, number, number, number]> = {
  "█": [0, 0, 8, 8],
  "▀": [0, 0, 8, 4],
  "▐": [4, 0, 4, 8],
  "▔": [0, 0, 8, 1],
  "▕": [7, 0, 1, 8],
};
for (let n = 1; n < 8; n++) {
  BLOCKS[String.fromCodePoint(0x2580 + n)] = [0, 8 - n, 8, n];
  BLOCKS[String.fromCodePoint(0x2590 - n)] = [0, 0, n, 8];
}

/** Letters of private use, which only a font of icons has. */
export function isIcon(letter: number): boolean {
  return (letter >= 0xe000 && letter <= 0xf8ff) || (letter >= 0xf0000 && letter <= 0x10fffd);
}

type Cell = {
  x: number;
  y: number;
  wide: number;
  text: string;
  ink: string;
  marks: number;
  under: string;
};

/** Asks again after a failure: in ten seconds, then twice as late each time, and every five minutes at last. */
export function untilThere<T>(
  load: () => Promise<T>,
  there: (it: T) => void,
  later = (then: () => void, ms: number) => void setTimeout(then, ms),
  ms = 10_000,
): void {
  const again = () => untilThere(load, there, later, Math.min(ms * 2, 300_000));
  load().then(there, () => later(again, ms));
}

export class Painter {
  readonly #to: CanvasRenderingContext2D;
  #look: Look = DARK;
  #dots = 1;
  /** Of a cell, in dots. */
  width = 8;
  height = 16;
  /** What stands in each row, for the cursor and for reading aloud. */
  readonly #rows = new Map<number, { cells: Uint32Array; texts: string[] }>();
  #cursor = { place: 0, shape: 0, cols: 1 };

  constructor(canvas: HTMLCanvasElement) {
    const to = canvas.getContext("2d");
    if (to === null) throw new Error("this browser has no canvas");
    this.#to = to;
  }

  /** Takes the size of the letters, in dots of the screen, and how many of those are a pixel. */
  measure(size: number, dots: number, look: Look): void {
    this.#look = look;
    this.#dots = Math.max(1, Math.round(dots));
    this.#to.font = this.#font(0, size);
    this.width = Math.max(1, Math.round(this.#to.measureText("M").width));
    this.height = Math.max(1, Math.round(size * 1.35));
    this.#size = size;
  }
  #size = 14;

  #font(marks: number, size = this.#size): string {
    return `${marks & ITALIC ? "italic " : ""}${marks & BOLD ? "bold " : ""}${size}px "Paper Mono", Icons, monospace`;
  }

  paint(rows: Rows): void {
    const before = this.#cursor;
    this.#cursor = { place: rows.cursor, shape: rows.shape, cols: rows.cols };
    for (const row of rows.changed) this.#rows.set(row.y, { cells: row.cells, texts: rows.texts });
    const drawn = new Set(rows.changed.map((row) => row.y));
    // The cursor leaves one row and stands in another.
    for (const at of [before, this.#cursor])
      if (at.place > 0) drawn.add(Math.floor((at.place - 1) / at.cols));
    for (const y of drawn) this.#row(y);
    this.#drawCursor();
  }

  /** What a row says. */
  textOf(y: number): string {
    const row = this.#rows.get(y);
    if (row === undefined) return "";
    let text = "";
    for (let at = 0; at < row.cells.length; at += CELL)
      text += glyphOf(row.cells[at] ?? 32, row.texts);
    return text.trimEnd();
  }

  forget(): void {
    this.#rows.clear();
    this.#cursor.place = 0;
  }

  get cursor(): { col: number; row: number } | undefined {
    const { place, cols } = this.#cursor;
    return place === 0
      ? undefined
      : { col: (place - 1) % cols, row: Math.floor((place - 1) / cols) };
  }

  #row(y: number): void {
    const row = this.#rows.get(y);
    if (row === undefined) return;
    const count = row.cells.length / CELL;
    this.#papers(y, row.cells, count);
    for (let x = 0; x < count; x++) {
      const glyph = row.cells[x * CELL] ?? 0;
      const marks = row.cells[x * CELL + 4] ?? 0;
      if (glyph === 0 || (marks & HIDDEN) !== 0 || (glyph === 32 && marks < STRIKE)) continue;
      const wide = x + 1 < count && row.cells[(x + 1) * CELL] === 0 ? 2 : 1;
      const ink = this.#ink(row.cells, x);
      const under = colorOf(row.cells[x * CELL + 3] ?? 0, this.#look, ink);
      this.#cell({ x, y, wide, text: glyphOf(glyph, row.texts), ink, marks, under });
    }
  }

  #papers(y: number, cells: Uint32Array, count: number): void {
    const paper = (x: number) => {
      const reverse = ((cells[x * CELL + 4] ?? 0) & REVERSE) !== 0;
      return reverse
        ? colorOf(cells[x * CELL + 1] ?? 0, this.#look, this.#look.ink)
        : colorOf(cells[x * CELL + 2] ?? 0, this.#look, "");
    };
    let x = 0;
    while (x < count) {
      const from = x;
      const color = paper(x);
      do x++;
      while (x < count && paper(x) === color);
      const box = [
        from * this.width,
        y * this.height,
        (x - from) * this.width,
        this.height,
      ] as const;
      // Pictures under the text show where nothing was colored.
      this.#to.clearRect(...box);
      if (color === "") continue;
      this.#to.fillStyle = color;
      this.#to.fillRect(...box);
    }
  }

  #ink(cells: Uint32Array, x: number): string {
    const reverse = ((cells[x * CELL + 4] ?? 0) & REVERSE) !== 0;
    return reverse
      ? colorOf(cells[x * CELL + 2] ?? 0, this.#look, this.#look.paper)
      : colorOf(cells[x * CELL + 1] ?? 0, this.#look, this.#look.ink);
  }

  #cell(cell: Cell): void {
    const to = this.#to;
    to.globalAlpha = cell.marks & DIM ? 0.6 : 1;
    to.fillStyle = cell.ink;
    const letter = cell.text.codePointAt(0) ?? 0;
    if (letter !== PICTURE && !this.#shape(cell)) {
      to.font = this.#font(cell.marks);
      if (isIcon(letter) && this.#icons !== "here") this.#fetchIcons();
      else if (letter >= 0xe0b0 && letter <= 0xe0d4) this.#separator(cell);
      else {
        to.textBaseline = "middle";
        to.fillText(
          cell.text,
          cell.x * this.width,
          (cell.y + 0.5) * this.height,
          cell.wide * this.width * 1.2,
        );
      }
    }
    this.#lines(cell);
    to.globalAlpha = 1;
  }

  /** When the first icon is to be drawn. What was left out until then is drawn again. */
  #fetchIcons(): void {
    if (this.#icons !== "none") return;
    this.#icons = "asked";
    const range = "U+E000-F8FF, U+F0000-FFFFD, U+100000-10FFFD";
    const load = () => new FontFace("Icons", "url(Icons.ttf)", { unicodeRange: range }).load();
    untilThere(load, (font) => {
      document.fonts.add(font);
      this.#icons = "here";
      this.#again();
    });
  }
  #icons: "none" | "asked" | "here" = "none";

  #again(): void {
    for (const y of this.#rows.keys()) this.#row(y);
    this.#drawCursor();
  }

  /** A separator of a prompt meets its neighbours, so it is stretched a dot beyond the edges of its cell, whose soft
   * edge would leave a line there. */
  #separator({ x, y, text }: Cell): void {
    const to = this.#to;
    to.textBaseline = "alphabetic";
    const ink = to.measureText(text);
    const wide = ink.actualBoundingBoxLeft + ink.actualBoundingBoxRight;
    const high = ink.actualBoundingBoxAscent + ink.actualBoundingBoxDescent;
    if (wide <= 0 || high <= 0) return;
    to.save();
    to.beginPath();
    to.rect(x * this.width, y * this.height, this.width, this.height);
    to.clip();
    to.translate(x * this.width - 1, y * this.height - 1);
    to.scale((this.width + 2) / wide, (this.height + 2) / high);
    to.fillText(text, ink.actualBoundingBoxLeft, ink.actualBoundingBoxAscent);
    to.restore();
  }

  /** Draws lines of boxes and blocks to the edges of their cell. */
  #shape({ x, y, text }: Cell): boolean {
    const [left, top, w, h] = [x * this.width, y * this.height, this.width, this.height];
    const block = BLOCKS[text];
    if (block !== undefined) {
      const [fromLeft, fromTop, wide, high] = block;
      const at = [
        left + Math.round((w * fromLeft) / 8),
        top + Math.round((h * fromTop) / 8),
      ] as const;
      this.#to.fillRect(...at, Math.ceil((w * wide) / 8), Math.ceil((h * high) / 8));
      return true;
    }
    const arms = ARMS[text];
    if (arms === undefined) return false;
    const thick = this.#dots;
    const [mx, my] = [left + Math.floor((w - thick) / 2), top + Math.floor((h - thick) / 2)];
    if (arms & 1) this.#to.fillRect(mx, top, thick, my - top + thick);
    if (arms & 4) this.#to.fillRect(mx, my, thick, top + h - my);
    if (arms & 8) this.#to.fillRect(left, my, mx - left + thick, thick);
    if (arms & 2) this.#to.fillRect(mx, my, left + w - mx, thick);
    return true;
  }

  #lines({ x, y, wide, ink, marks, under }: Cell): void {
    const to = this.#to;
    const [left, top, w] = [x * this.width, y * this.height, wide * this.width];
    const thick = this.#dots;
    const line = (at: number) => to.fillRect(left, top + at, w, thick);
    to.fillStyle = ink;
    if (marks & STRIKE) line(Math.round(this.height / 2));
    if (marks & OVERLINE) line(0);
    const kind = marks >>> 16;
    if (kind === 0) return;
    const low = this.height - 2 * thick;
    to.fillStyle = under;
    if (kind === 1) return line(low);
    if (kind === 2) {
      line(low);
      return line(low - 2 * thick);
    }
    // Waves, dots and dashes: a pattern that goes on from cell to cell.
    const [on, step] =
      kind === 5
        ? [4 * thick, 6 * thick]
        : kind === 4
          ? [thick, 3 * thick]
          : [2 * thick, 4 * thick];
    for (let at = left - (left % step); at < left + w; at += step) {
      const from = Math.max(at, left);
      const to_ = Math.min(at + on, left + w);
      if (to_ > from) to.fillRect(from, top + low, to_ - from, thick);
      if (kind === 3 && at + on < left + w)
        to.fillRect(
          Math.max(at + on, left),
          top + low - thick,
          Math.min(on, left + w - at - on),
          thick,
        );
    }
  }

  #drawCursor(): void {
    const at = this.cursor;
    if (at === undefined) return;
    const [left, top] = [at.col * this.width, at.row * this.height];
    this.#to.fillStyle = this.#look.ink;
    const thick = 2 * this.#dots;
    if (this.#cursor.shape >= 5) return this.#to.fillRect(left, top, thick, this.height);
    if (this.#cursor.shape >= 3)
      return this.#to.fillRect(left, top + this.height - thick, this.width, thick);
    this.#to.fillRect(left, top, this.width, this.height);
    const row = this.#rows.get(at.row);
    const glyph = row?.cells[at.col * CELL] ?? 32;
    if (row === undefined || glyph === 32 || glyph === 0) return;
    const wide = row.cells[(at.col + 1) * CELL] === 0 ? 2 : 1;
    this.#cell({
      x: at.col,
      y: at.row,
      wide,
      text: glyphOf(glyph, row.texts),
      ink: this.#look.paper,
      marks: (row.cells[at.col * CELL + 4] ?? 0) & (BOLD | ITALIC),
      under: "",
    });
  }
}

function glyphOf(glyph: number, texts: string[]): string {
  if (glyph === 0) return "";
  // `&` answers a number with a sign.
  return (glyph & CLUSTER) === 0 ? String.fromCodePoint(glyph) : (texts[glyph - CLUSTER] ?? "");
}
