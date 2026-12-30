// Forward real clicks on store buttons to Zro. The native host checks the
// sender URL and the per-WebView token captured at document creation.
(token => {
  if (window !== top || !window.chrome?.webview) return;
  const host = location.hostname;
  const chromeStore = host === "chromewebstore.google.com" || host === "chrome.google.com";
  const edge = host === "microsoftedge.microsoft.com";
  const firefox = host === "addons.mozilla.org";
  if (!chromeStore && !edge && !firefox) return;
  const post = window.chrome.webview.postMessage.bind(window.chrome.webview);
  const composedPath = Function.call.bind(Event.prototype.composedPath);
  function review(event) {
    if (!event.isTrusted || event.button !== 0 || event.ctrlKey || event.metaKey ||
        event.altKey || event.shiftKey) return;
    const button = composedPath(event).find(el => el.matches?.('button,a,[role="button"]'));
    if (!button || (event.type === "pointerup") !== !!button.disabled) return;
    const label = (button.innerText || button.getAttribute("aria-label") || "").trim();
    const path = location.pathname;
    const add = chromeStore && /^(?:\/webstore)?\/detail\//.test(path) && /^Add to Chrome$/i.test(label)
      || edge && path.startsWith("/addons/detail/") && /^(Get|Add to Edge)$/i.test(label)
      || firefox && path.includes("/firefox/addon/") && /^Add to Firefox$/i.test(label);
    if (!add) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    post('{"type":"zro-extension-review","token":"' + token + '"}');
  }
  addEventListener("click", review, true);
  addEventListener("pointerup", review, true);
})
