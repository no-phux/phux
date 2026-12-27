// Why there is no connection, as far as a page can know it: a browser says nothing about the reason.

const REST =
  "the link may be over, the computer may be off, or its certificate is not one that this browser trusts.";

/** `local` is whether this page may reach devices on the visitor's own network. Only some browsers ask about that. */
export function whyNot(local: PermissionState | undefined): string {
  if (local === "denied")
    return `No connection. This browser does not let this page reach devices on your network, and the computer may be one of them: allow it in the browser's settings for this site. Else ${REST}`;
  if (local === "prompt")
    return `No connection. If the browser asks whether this page may reach devices on your network, allow it: the computer may be one of them. Else ${REST}`;
  return `No connection. T${REST.slice(1)}`;
}

/** Fails where the browser does not know the question. */
export async function mayReachLocal(): Promise<PermissionState> {
  return (await navigator.permissions.query({ name: "local-network" as PermissionName })).state;
}
