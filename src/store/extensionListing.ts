export function extensionListing(raw?: string) {
  if (!raw) return;
  let url: URL;
  try { url = new URL(raw); } catch { return; }
  if (url.protocol !== "https:" || url.port || url.username || url.password) return;
  const { hostname, pathname } = url;
  if (hostname === "addons.mozilla.org") {
    const match = pathname.match(/^\/(?:[\w-]+\/)?firefox\/addon\/([\w-]{1,100})\/?$/);
    if (match) return { store: "firefox" as const, id: match[1], name: match[1] };
    return;
  }
  const prefix = {
    "chromewebstore.google.com": "/detail/",
    "chrome.google.com": "/webstore/detail/",
    "microsoftedge.microsoft.com": "/addons/detail/",
  }[hostname];
  if (!prefix || !pathname.startsWith(prefix)) return;
  const match = pathname.slice(prefix.length).match(/^(?:([^/]+)\/)?([a-p]{32})\/?$/);
  if (!match) return;
  return {
    store: hostname === "microsoftedge.microsoft.com" ? "edge" as const : "chrome" as const,
    id: match[2], name: match[1] || match[2],
  };
}
