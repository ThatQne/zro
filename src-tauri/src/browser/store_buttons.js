// Store pages expect a browser-specific installation API. Only ask Zro to
// open its review UI. No package identifier or permission comes from the DOM.
(() => {
  if (window !== top || !window.chrome?.webview) return;
  const host = location.hostname;
  const chromeStore = host === "chromewebstore.google.com" || host === "chrome.google.com";
  const edge = host === "microsoftedge.microsoft.com";
  const firefox = host === "addons.mozilla.org";
  if (!chromeStore && !edge && !firefox) return;
  function review(event) {
    if (!event.isTrusted || event.button !== 0 || event.ctrlKey || event.metaKey ||
        event.altKey || event.shiftKey) return;
    const button = event.composedPath().find(el => el.matches?.('button,a,[role="button"]'));
    if (!button || (event.type === "pointerup") !== !!button.disabled) return;
    const label = (button.innerText || button.getAttribute("aria-label") || "").trim();
    const path = location.pathname;
    const add = chromeStore && /^(?:\/webstore)?\/detail\//.test(path) && /^Add to Chrome$/i.test(label)
      || edge && path.startsWith("/addons/detail/") && /^(Get|Add to Edge)$/i.test(label)
      || firefox && path.includes("/firefox/addon/") && /^Add to Firefox$/i.test(label);
    if (!add) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    window.chrome.webview.postMessage(JSON.stringify({type:"zro-extension-review"}));
  }
  addEventListener("click", review, true);
  addEventListener("pointerup", review, true);
})();
