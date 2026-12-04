// A read-only ZIP reader for brand bundles: the central directory, stored and
// deflated members, CRC-32 checked on read. Mirrors the parts of Python's
// zipfile that brand.py relied on, including its names (UTF-8 when flagged,
// else code page 437, cut at a NUL) and its error texts.
import { crc32, inflateRawSync } from "node:zlib";

/** A malformed archive, like Python's zipfile.BadZipFile. */
export class BadZipFile extends Error {}

export interface ZipEntry {
  readonly filename: string;
  readonly fileSize: number;
  readonly compressSize: number;
  readonly method: number;
  readonly flags: number;
  readonly crc: number;
  readonly externalAttr: number;
  readonly headerOffset: number;
}

const EOCD = 0x06054b50;
const CENTRAL = 0x02014b50;
const LOCAL = 0x04034b50;

// Code page 437 for bytes 0x80-0xFF, which zipfile uses for unflagged names.
const CP437 =
  "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■ ";

function decodeName(bytes: Uint8Array, flags: number): string {
  const name =
    flags & 0x800
      ? new TextDecoder().decode(bytes)
      : Array.from(bytes, (byte) =>
          byte < 0x80 ? String.fromCodePoint(byte) : CP437[byte - 0x80],
        ).join("");
  const nul = name.indexOf("\0");
  return nul < 0 ? name : name.slice(0, nul);
}

function endRecord(data: Uint8Array, view: DataView): number {
  for (let at = data.length - 22; at >= Math.max(0, data.length - 22 - 0xffff); at--) {
    if (view.getUint32(at, true) === EOCD) return at;
  }
  throw new BadZipFile("File is not a zip file");
}

export class ZipArchive {
  readonly entries: ZipEntry[] = [];
  private readonly view: DataView;

  constructor(private readonly data: Uint8Array) {
    this.view = new DataView(data.buffer, data.byteOffset, data.byteLength);
    if (data.length < 22) throw new BadZipFile("File is not a zip file");
    const end = endRecord(data, this.view);
    const count = this.view.getUint16(end + 10, true);
    const size = this.view.getUint32(end + 12, true);
    let at = this.view.getUint32(end + 16, true);
    if (at + size > end) throw new BadZipFile("Bad offset for central directory");
    for (let index = 0; index < count; index++) at = this.readCentral(at);
  }

  private readCentral(at: number): number {
    const view = this.view;
    if (at + 46 > this.data.length || view.getUint32(at, true) !== CENTRAL) {
      throw new BadZipFile("Bad magic number for central directory");
    }
    const nameLength = view.getUint16(at + 28, true);
    const extraLength = view.getUint16(at + 30, true);
    const commentLength = view.getUint16(at + 32, true);
    const flags = view.getUint16(at + 8, true);
    this.entries.push({
      filename: decodeName(this.data.subarray(at + 46, at + 46 + nameLength), flags),
      flags,
      method: view.getUint16(at + 10, true),
      crc: view.getUint32(at + 16, true),
      compressSize: view.getUint32(at + 20, true),
      fileSize: view.getUint32(at + 24, true),
      externalAttr: view.getUint32(at + 38, true),
      headerOffset: view.getUint32(at + 42, true),
    });
    return at + 46 + nameLength + extraLength + commentLength;
  }

  /** One member's bytes, checked against its CRC-32. */
  read(entry: ZipEntry): Uint8Array {
    const view = this.view;
    const at = entry.headerOffset;
    if (at + 30 > this.data.length || view.getUint32(at, true) !== LOCAL) {
      throw new BadZipFile("Bad magic number for file header");
    }
    const nameLength = view.getUint16(at + 26, true);
    const start = at + 30 + nameLength + view.getUint16(at + 28, true);
    const local = decodeName(this.data.subarray(at + 30, at + 30 + nameLength), entry.flags);
    if (local !== entry.filename) {
      throw new BadZipFile(
        `File name in directory '${entry.filename}' and header '${local}' differ.`,
      );
    }
    if (entry.flags & 0x1) throw new BadZipFile(`File '${entry.filename}' is encrypted`);
    const raw = this.data.subarray(start, start + entry.compressSize);
    const bytes = this.expand(entry, raw);
    if (bytes.length !== entry.fileSize || crc32(bytes) >>> 0 !== entry.crc) {
      throw new BadZipFile(`Bad CRC-32 for file '${entry.filename}'`);
    }
    return bytes;
  }

  private expand(entry: ZipEntry, raw: Uint8Array): Uint8Array {
    if (entry.method === 0) return raw;
    if (entry.method !== 8) throw new BadZipFile("compression type not supported");
    try {
      // A member never inflates past its declared size (the bundle cap bounds that).
      return new Uint8Array(inflateRawSync(raw, { maxOutputLength: Math.max(1, entry.fileSize) }));
    } catch {
      throw new BadZipFile(`Bad CRC-32 for file '${entry.filename}'`);
    }
  }
}

/** zipfile's ZipInfo.is_dir(). */
export function isDir(entry: ZipEntry): boolean {
  return entry.filename.endsWith("/");
}

/** A symbolic link by its Unix mode, stat.S_ISLNK(external_attr >> 16). */
export function isSymlink(entry: ZipEntry): boolean {
  return ((entry.externalAttr >>> 16) & 0o170000) === 0o120000;
}
