(() => {
  if (window !== top || !["www.youtube.com", "youtube.com"].includes(location.hostname)) return;
  // Autoplay, playlist controls and history changes need not dispatch clicks.
  // Only recover a changed watch ID, never the initial document (reload loop).
  const watchId = () => location.pathname === "/watch" && new URL(location.href).searchParams.get("v");
  let current = watchId(), timer;
  function changed() {
    const id = watchId();
    if (id === current) return;
    current = id;
    clearTimeout(timer);
    if (!id) return;
    timer = setTimeout(() => {
      if (watchId() !== id || !navigator.onLine) return;
      const player = document.getElementById("movie_player");
      if (!player || player.classList.contains("ad-showing") ||
          document.querySelector("ytd-commentbox [contenteditable=true]:not(:empty), .ytp-error")) return;
      const video = player.querySelector("video.html5-main-video");
      const loaded = player.getVideoData?.()?.video_id;
      // A ready but paused video may be intentional. Never force play.
      if ((loaded && loaded !== id) || (video && video.readyState < 2 &&
          !video.seeking && !video.error && video.currentTime === 0)) location.reload();
    }, 8000);
  }
  window.navigation?.addEventListener("currententrychange", changed);
  addEventListener("yt-navigate-finish", changed, true);
  addEventListener("popstate", changed);
  addEventListener("pagehide", () => clearTimeout(timer));
})();
