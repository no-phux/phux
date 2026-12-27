// Where this page is to connect, out of its own address. The part after `#` never goes to a server; it is read once and
// taken out of the address at once, before anything else runs.

export type Aim = {
  url: string;
  /** What lets this page in. It is kept in memory and nowhere else. */
  secret: string;
  session: string;
  /** Only looks, and says so. The server holds to that by itself. */
  watches: boolean;
  /** Came by a link. The server says what that gives, and until then there is no keyboard. */
  shared: boolean;
};

const HERE = new Set(["localhost", "127.0.0.1", "[::1]"]);

/** The aim of an address, or why there is none. */
export function aimOf(address: string): Aim | string {
  const page = new URL(address);
  const secrets = new URLSearchParams(page.hash.slice(1));
  // An invitation lets in a key that stays, and a page has no place to keep one. The server is not asked, so it stays good.
  if (secrets.has("enroll"))
    return "This link is an invitation, which a browser can't accept yet. It has not been used. On a computer with phux, give the whole link to `phux chat join` for a chat, or to `phux host add NAME --code` for a computer. On a phone, use the phux app.";
  const secret = secrets.get("token") ?? "";
  if (!/^[0-9a-f]{64}$/.test(secret))
    return "The secret part of the link is missing. Open the link once more, all of it.";
  const session = page.searchParams.get("session") ?? "";
  const asked = page.searchParams.get("url");
  // Without an address, the server is the one that this page is from: `phux web`.
  if (asked === null) {
    if (!HERE.has(page.hostname)) return "This link does not say which computer to connect to.";
    const watches = page.searchParams.has("view");
    return { url: `ws://${page.host}/ws`, secret, session, watches, shared: false };
  }
  const url = serverOf(asked);
  if (url === undefined) return "This link names an address that phux does not connect to.";
  return { url, secret, session, watches: page.searchParams.has("view"), shared: true };
}

/** Encrypted, unless it is this computer. */
function serverOf(text: string): string | undefined {
  if (!URL.canParse(text)) return undefined;
  const url = new URL(text);
  if (url.username !== "" || url.password !== "" || url.hash !== "") return undefined;
  const fine = url.protocol === "wss:" || (url.protocol === "ws:" && HERE.has(url.hostname));
  return fine ? url.href : undefined;
}
