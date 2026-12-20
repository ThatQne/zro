// IsDocumentPlayingAudio misses muted and silent video. Only emit transitions;
// detached players do not reliably fire pause, so prune only during playback.
(() => {
  if (window !== top || !window.chrome?.webview) return;
  const active = new Set();
  let playing = false, pruneTimer;
  function report(next) {
    if (playing === next) return;
    playing = next;
    clearInterval(pruneTimer);
    if (next) pruneTimer = setInterval(sync, 10000);
    chrome.webview.postMessage(JSON.stringify({ type: "zro-media", playing }));
  }
  function sync() {
    for (const el of active) {
      if (el !== document.pictureInPictureElement &&
          (!el.isConnected || el.paused || el.ended || el.error)) active.delete(el);
    }
    report(active.size !== 0);
  }
  function update({target}) {
    if (!(target instanceof HTMLMediaElement)) return;
    active.add(target);
    sync();
  }
  for (const name of ["playing", "pause", "ended", "emptied", "error",
                      "enterpictureinpicture", "leavepictureinpicture"])
    document.addEventListener(name, update, true);
  addEventListener("pagehide", () => report(false));
  addEventListener("pageshow", sync);
})();
