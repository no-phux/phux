// A guest: somebody whom a link lets in once, as `phux chat invite --browser` makes it. The ticket of the link is good for
// one use. With it the page hands in a secret of its own, and that one lets this tab in again until the invitation ends.

const KEPT = "phux.guest ";

export type Tab = Pick<Storage, "getItem" | "setItem">;

/** What this tab keeps. A browser that keeps nothing for a page lets a guest in as well, until the reload. */
export function tabOf(): Tab {
  try {
    return sessionStorage;
  } catch {
    return { getItem: () => null, setItem: () => undefined };
  }
}

type Pass = { url: string; secret: string; ticket: string };

/** What the page says of itself where no log keeps it: a subprotocol, and never the address. */
export function carriers({ secret, ticket }: Pass): string[] {
  const own = `phux.bearer.${secret}`;
  return ticket === "" ? ["phux.v1", own] : ["phux.v1", `phux.ticket.${ticket}`, own];
}

export function newSecret(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** The server took the ticket, so it is over. The secret stays with the tab: a reload goes on, a new tab does not. */
export function letIn(pass: Pass, tab: Tab): void {
  if (pass.ticket === "") return;
  pass.ticket = "";
  try {
    tab.setItem(KEPT + pass.url, pass.secret);
  } catch {
    // A full tab can still reconnect from memory until the page reloads.
  }
}

export function keptFor(url: string, tab: Tab): string {
  return tab.getItem(KEPT + url) ?? "";
}
