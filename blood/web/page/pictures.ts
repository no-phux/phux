// The pictures of the client, which sends them by Kitty's protocol as it does to a terminal: pixels under a number, then
// where parts of them stand. Those of programs, pages and documents all come this way.
import { bytesIn, type Told } from "./told.ts";

type Said = Extract<Told, { is: "picture" }>;
type Place = { col: number; row: number; keys: Map<string, string> };
type Picture = { image?: ImageBitmap; places: Map<string, Place> };

export class Pictures {
  readonly #below: CanvasRenderingContext2D;
  readonly #above: CanvasRenderingContext2D;
  readonly #all = new Map<string, Picture>();
  /** One comes in pieces, of which only the first says what it is. */
  #coming: { keys: Map<string, string>; data: string } | undefined;

  constructor(
    below: HTMLCanvasElement,
    above: HTMLCanvasElement,
    readonly cell: { width: number; height: number },
  ) {
    const [one, other] = [below.getContext("2d"), above.getContext("2d")];
    if (one === null || other === null) throw new Error("this browser has no canvas");
    this.#below = one;
    this.#above = other;
  }

  take(said: Said): void {
    const what = said.keys.get("a");
    const id = said.keys.get("i") ?? "";
    if (what === "p") {
      this.#of(id).places.set(said.keys.get("p") ?? "0", { ...said.at, keys: said.keys });
      this.draw();
    } else if (what === "d") {
      if (said.keys.get("d") === "I") this.#all.delete(id);
      else this.#all.get(id)?.places.clear();
      this.draw();
    } else this.#piece(said);
  }

  #of(id: string): Picture {
    const had = this.#all.get(id);
    if (had !== undefined) return had;
    const made: Picture = { places: new Map() };
    this.#all.set(id, made);
    return made;
  }

  #piece({ keys, data }: Said): void {
    if (keys.get("a") === "t") this.#coming = { keys, data };
    else if (this.#coming !== undefined) this.#coming.data += data;
    if (this.#coming === undefined || keys.get("m") === "1") return;
    const { keys: head, data: whole } = this.#coming;
    this.#coming = undefined;
    const picture = this.#of(head.get("i") ?? "");
    decoded(head, whole).then(
      (image) => {
        picture.image?.close();
        picture.image = image;
        this.draw();
      },
      () => {
        // One that cannot be read leaves its place empty.
      },
    );
  }

  draw(): void {
    for (const to of [this.#below, this.#above])
      to.clearRect(0, 0, to.canvas.width, to.canvas.height);
    for (const { image, places } of this.#all.values()) {
      if (image !== undefined) for (const place of places.values()) this.#draw(image, place);
    }
  }

  #draw(image: ImageBitmap, { col, row, keys }: Place): void {
    const number = (key: string, none = 0) => Number(keys.get(key) ?? none) || none;
    const [w, h] = [number("w", image.width), number("h", image.height)];
    const { width, height } = this.cell;
    const [left, top] = [col * width + number("X"), row * height + number("Y")];
    const to = number("z") < 0 ? this.#below : this.#above;
    const wide = keys.has("c") && number("c") > 0 ? number("c") * width - number("X") : w;
    const high = keys.has("r") && number("r") > 0 ? number("r") * height - number("Y") : h;
    // Made of text, it stands where the text says, which this page does not draw.
    if (keys.get("U") !== "1")
      to.drawImage(image, number("x"), number("y"), w, h, left, top, wide, high);
  }
}

async function decoded(keys: Map<string, string>, data: string): Promise<ImageBitmap> {
  const bytes = bytesIn(data);
  if (keys.get("f") === "100") return createImageBitmap(new Blob([bytes], { type: "image/png" }));
  const raw = keys.get("o") === "z" ? await inflated(bytes) : bytes;
  const [width, height] = [Number(keys.get("s")), Number(keys.get("v"))];
  const pixels = keys.get("f") === "24" ? withAlpha(raw) : new Uint8ClampedArray(raw);
  return createImageBitmap(new ImageData(pixels, width, height));
}

async function inflated(bytes: Uint8Array<ArrayBuffer>): Promise<Uint8Array<ArrayBuffer>> {
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

function withAlpha(rgb: Uint8Array): Uint8ClampedArray<ArrayBuffer> {
  const all = new Uint8ClampedArray((rgb.length / 3) * 4).fill(255);
  for (let i = 0; i * 3 < rgb.length; i++) all.set(rgb.subarray(i * 3, i * 3 + 3), i * 4);
  return all;
}
