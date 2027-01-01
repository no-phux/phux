// Why there is no connection, as far as a page can know it: a browser says nothing about the reason.

const OVER = "the link may be over";
const USED = "the link may be over or used, as it works once";
const REST = ", the computer may be off, or its certificate is not one that this browser trusts.";

/** `once`: the link lets in once, and has not yet. `local` is whether this page may reach devices on the visitor's own network. Only some browsers ask about that. */
export function whyNot(local: PermissionState | undefined, once: boolean): string {
  const rest = (once ? USED : OVER) + REST;
  if (local === "denied")
    return `No connection. This browser does not let this page reach devices on your network, and the computer may be one of them: allow it in the browser's settings for this site. Else ${rest}`;
  if (local === "prompt")
    return `No connection. If the browser asks whether this page may reach devices on your network, allow it: the computer may be one of them. Else ${rest}`;
  return `No connection. T${rest.slice(1)}`;
}

/** What to say while the first dial has no answer. A browser that asks holds it back until then. */
export function whatItWaitsFor(local: PermissionState | undefined): string {
  if (local === "prompt")
    return "Connecting. If the browser asks whether this page may reach devices on your network, allow it: the computer may be one of them.";
  return "Connecting.";
}

/** Fails where the browser does not know the question. */
export async function mayReachLocal(): Promise<PermissionState> {
  return (await navigator.permissions.query({ name: "local-network" as PermissionName })).state;
}
