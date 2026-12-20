chrome.storage.local.get("probe").then(({probe}) => document.title = probe || "empty");
