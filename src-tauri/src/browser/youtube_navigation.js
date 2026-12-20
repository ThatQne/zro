// Let Chromium follow watch links so the player and comments get a fresh
// document together. Keep the native anchor action (history and referrer).
(() => {
  if (window !== top || !["www.youtube.com", "youtube.com"].includes(location.hostname)) return;
  addEventListener("click", event => {
    if (!event.isTrusted || event.defaultPrevented || event.button !== 0 ||
        event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    const path = event.composedPath();
    const link = path.find(node => node instanceof HTMLAnchorElement && node.href);
    if (!link || link.hasAttribute("download") || (link.target && link.target !== "_self")) return;
    if (path.slice(0, path.indexOf(link)).some(node =>
      node.matches?.('button, [role="button"], input, [contenteditable="true"]'))) return;
    let next;
    try { next = new URL(link.href); } catch { return; }
    if (next.origin !== location.origin || next.pathname !== "/watch") return;
    const id = next.searchParams.get("v");
    if (!id || (location.pathname === "/watch" &&
        id === new URL(location.href).searchParams.get("v"))) return;
    event.stopImmediatePropagation();
  }, true);
})();
