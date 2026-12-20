chrome.runtime.sendMessage("ping", response => {
  if (response === "pong") document.documentElement.dataset.extension = chrome.runtime.id;
});
