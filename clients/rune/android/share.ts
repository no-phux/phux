/** Only the links made by `phux share link` and `phux chat invite --browser`. */
export function shared(link: string): URL | undefined {
  if (!URL.canParse(link)) return;
  const page = new URL(link);
  if (page.origin !== "https://link.phux.computer" || page.pathname !== "/") return;
  if (page.username || page.password || !/^#(?:token|ticket)=[0-9a-f]{64}$/.test(page.hash)) return;
  if (page.searchParams.size !== 1) return;
  const address = page.searchParams.get("url");
  if (!address || !URL.canParse(address)) return;
  const server = new URL(address);
  if (
    server.protocol !== "wss:" ||
    server.username ||
    server.password ||
    server.hash ||
    server.search
  )
    return;
  return page;
}
