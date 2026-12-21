// Extension runtime for the Servo preview. Servo has no isolated worlds, so
// content scripts run in the page's world with their own `chrome` object
// passed in as a parameter. Messages to the shell go through the native
// console function captured before page scripts run (page CSP cannot block
// it); the shell answers through a non-writable global entry point that
// checks a per-session secret the page never sees.
// MODE is "content" for web pages and "page" for extension pages
// (background, popup, options), which get the full API as globals.
(() => {
  'use strict';
  const SECRET = '__ZRO_SECRET__', ENTRY = '__ZRO_ENTRY__', RT = '__ZRO_RT__', MODE = '__ZRO_MODE__', MOD = '__ZRO_MOD__';
  if (Object.prototype.hasOwnProperty.call(window, ENTRY)) return;
  // Extension pages load the page runtime themselves.
  if (MODE === 'content' && location.hostname.endsWith('.zroext.invalid')) return;
  const log = console.debug, apply = Reflect.apply, json = JSON.stringify, unjson = JSON.parse;
  const later = setTimeout, P = Promise, M = Map, S = Set, define = Object.defineProperty;
  let top = false;
  try { top = window.top === window; } catch { }
  const fid = Math.random().toString(36).slice(2);
  const send = m => { m.s = SECRET; m.f = fid; apply(log, console, ['\u0001zx\u0001' + json(m)]); };
  const pending = new M(), exts = new M();
  let seq = 0;
  const request = (e, k, d) => new P((resolve, reject) => {
    const i = ++seq;
    pending.set(i, { resolve, reject });
    send({ e, k, i, d });
  });
  const event = () => {
    const ls = new S();
    return {
      addListener(f) { if (typeof f === 'function') ls.add(f); },
      removeListener(f) { ls.delete(f); },
      hasListener(f) { return ls.has(f); },
      hasListeners() { return ls.size > 0; },
      _ls: ls,
    };
  };
  const fire = (ev, args) => {
    for (const f of [...ev._ls]) {
      try { apply(f, undefined, args); } catch (err) { console.error(err); }
    }
  };
  // Chrome APIs return a promise, or call the callback with lastError set.
  const finish = (chrome, p, cb) => {
    if (typeof cb !== 'function') return p;
    p.then(v => cb(v), err => {
      chrome.runtime.lastError = { message: String((err && err.message) || err) };
      try { cb(); } finally { chrome.runtime.lastError = undefined; }
    });
  };

  const area = (e, name, chrome) => {
    const op = (o, extra) => request(e, 'storage', Object.assign({ area: name, op: o }, extra));
    const done = () => undefined;
    return {
      get(keys, cb) {
        if (typeof keys === 'function') { cb = keys; keys = null; }
        return finish(chrome, op('get', { keys: keys === undefined ? null : keys }), cb);
      },
      set(items, cb) { return finish(chrome, op('set', { items: unjson(json(items ?? {})) }).then(done), cb); },
      remove(keys, cb) { return finish(chrome, op('remove', { keys }).then(done), cb); },
      clear(cb) { return finish(chrome, op('clear').then(done), cb); },
      getBytesInUse(keys, cb) {
        if (typeof keys === 'function') { cb = keys; keys = null; }
        return finish(chrome, op('bytes', { keys: keys ?? null }), cb);
      },
      getKeys(cb) { return finish(chrome, op('keys'), cb); },
      setAccessLevel() { return P.resolve(); },
      onChanged: event(),
      QUOTA_BYTES: 10485760,
    };
  };

  const i18n = cfg => ({
    getMessage(name, subs) {
      name = String(name);
      const builtins = {
        '@@extension_id': cfg.id, '@@ui_locale': (navigator.language || 'en').replace('-', '_'),
        '@@bidi_dir': 'ltr', '@@bidi_reversed_dir': 'rtl', '@@bidi_start_edge': 'left', '@@bidi_end_edge': 'right',
      };
      if (name in builtins) return builtins[name];
      const m = cfg.messages[name.toLowerCase()];
      if (!m) return '';
      const list = subs == null ? [] : Array.isArray(subs) ? subs.map(String) : [String(subs)];
      const text = String(m.message).replace(/\$([a-z0-9_@]+)\$/gi, (all, p) => {
        const ph = m.placeholders && m.placeholders[p.toLowerCase()];
        return ph ? String(ph.content) : all;
      });
      return text.replace(/\$(\$|\d)/g, (all, d) => (d === '$' ? '$' : list[d - 1] ?? ''));
    },
    getUILanguage() { return navigator.language || 'en-US'; },
    getAcceptLanguages(cb) { const v = [...(navigator.languages || ['en-US'])]; return cb ? cb(v) : P.resolve(v); },
    detectLanguage(text, cb) { const v = { isReliable: false, languages: [] }; return cb ? cb(v) : P.resolve(v); },
  });

  const PAGE_METHODS = ('tabs.query tabs.get tabs.create tabs.update tabs.remove tabs.reload tabs.sendMessage ' +
    'tabs.getCurrent tabs.captureVisibleTab tabs.duplicate tabs.discard tabs.setZoom tabs.getZoom tabs.detectLanguage ' +
    'tabs.group tabs.ungroup tabs.highlight tabs.move windows.create windows.get windows.getCurrent ' +
    'windows.getLastFocused windows.getAll windows.update windows.remove scripting.executeScript ' +
    'scripting.insertCSS scripting.removeCSS scripting.registerContentScripts ' +
    'scripting.getRegisteredContentScripts scripting.unregisterContentScripts scripting.updateContentScripts ' +
    'alarms.create alarms.get alarms.getAll alarms.clear alarms.clearAll ' +
    'declarativeNetRequest.updateEnabledRulesets declarativeNetRequest.getEnabledRulesets ' +
    'declarativeNetRequest.updateDynamicRules declarativeNetRequest.getDynamicRules ' +
    'declarativeNetRequest.updateSessionRules declarativeNetRequest.getSessionRules ' +
    'declarativeNetRequest.updateStaticRules declarativeNetRequest.getDisabledRuleIds ' +
    'declarativeNetRequest.setExtensionActionOptions declarativeNetRequest.isRegexSupported ' +
    'declarativeNetRequest.getAvailableStaticRuleCount declarativeNetRequest.getMatchedRules ' +
    'declarativeNetRequest.testMatchOutcome action.setBadgeText action.getBadgeText ' +
    'action.setBadgeBackgroundColor action.getBadgeBackgroundColor action.setBadgeTextColor action.setIcon ' +
    'action.setTitle action.getTitle action.setPopup action.getPopup action.enable action.disable ' +
    'action.isEnabled action.openPopup action.getUserSettings contextMenus.update contextMenus.remove ' +
    'contextMenus.removeAll notifications.create notifications.clear notifications.update notifications.getAll ' +
    'permissions.contains permissions.getAll permissions.request permissions.remove cookies.get cookies.getAll ' +
    'cookies.set cookies.remove cookies.getAllCookieStores identity.getAuthToken identity.launchWebAuthFlow ' +
    'identity.removeCachedAuthToken identity.clearAllCachedAuthTokens identity.getProfileUserInfo ' +
    'offscreen.createDocument offscreen.closeDocument offscreen.hasDocument userScripts.register ' +
    'userScripts.unregister userScripts.getScripts userScripts.update userScripts.configureWorld ' +
    'management.getSelf management.getAll runtime.openOptionsPage runtime.setUninstallURL runtime.reload ' +
    'runtime.requestUpdateCheck runtime.getContexts commands.getAll sidePanel.setOptions sidePanel.getOptions ' +
    'sidePanel.setPanelBehavior sidePanel.getPanelBehavior sidePanel.open webNavigation.getFrame ' +
    'webNavigation.getAllFrames idle.queryState history.search history.addUrl downloads.download ' +
    'search.query tts.speak tts.stop fontSettings.getFontList').split(' ');
  const PAGE_EVENTS = ('tabs.onUpdated tabs.onActivated tabs.onRemoved tabs.onCreated tabs.onReplaced ' +
    'tabs.onHighlighted tabs.onAttached tabs.onDetached tabs.onMoved tabs.onZoomChange windows.onFocusChanged ' +
    'windows.onRemoved windows.onCreated windows.onBoundsChanged alarms.onAlarm action.onClicked ' +
    'contextMenus.onClicked notifications.onClicked notifications.onClosed notifications.onButtonClicked ' +
    'permissions.onAdded permissions.onRemoved cookies.onChanged commands.onCommand ' +
    'webNavigation.onBeforeNavigate webNavigation.onCommitted webNavigation.onCompleted ' +
    'webNavigation.onDOMContentLoaded webNavigation.onHistoryStateUpdated webNavigation.onErrorOccurred ' +
    'webNavigation.onCreatedNavigationTarget webNavigation.onReferenceFragmentUpdated ' +
    'webRequest.onBeforeRequest webRequest.onBeforeSendHeaders webRequest.onSendHeaders ' +
    'webRequest.onHeadersReceived webRequest.onAuthRequired webRequest.onResponseStarted ' +
    'webRequest.onBeforeRedirect webRequest.onCompleted webRequest.onErrorOccurred ' +
    'declarativeNetRequest.onRuleMatchedDebug runtime.onUpdateAvailable runtime.onRestartRequired ' +
    'runtime.onConnectExternal runtime.onMessageExternal runtime.onUserScriptMessage idle.onStateChanged ' +
    'management.onEnabled management.onDisabled downloads.onChanged downloads.onCreated').split(' ');

  const makeChrome = (cfg, privileged) => {
    const e = cfg.id, base = 'https://' + e + '.zroext.invalid/';
    const chrome = {};
    const runtime = {
      id: e,
      lastError: undefined,
      getURL: p => base + String(p ?? '').replace(/^\//, ''),
      getManifest: () => unjson(json(cfg.manifest)),
      sendMessage(...a) {
        const cb = typeof a[a.length - 1] === 'function' ? a.pop() : undefined;
        if (a.length > 1 && typeof a[0] === 'string' && /^[a-p]{32}$/.test(a[0])) a.shift();
        const msg = a[0] === undefined ? null : unjson(json(a[0]) ?? 'null');
        const p = request(e, 'msg', { msg }).then(r => {
          if (r && r.err) throw new Error(r.err);
          return r ? r.v : undefined;
        });
        return finish(chrome, p, cb);
      },
      connect() {
        const port = {
          name: '', sender: undefined, onMessage: event(), onDisconnect: event(),
          postMessage() { }, disconnect() { },
        };
        later(() => fire(port.onDisconnect, [port]), 0);
        return port;
      },
      getPlatformInfo(cb) {
        const v = { os: 'win', arch: 'x86-64', nacl_arch: 'x86-64' };
        return cb ? void cb(v) : P.resolve(v);
      },
      onMessage: event(), onConnect: event(), onInstalled: event(), onStartup: event(), onSuspend: event(),
      OnInstalledReason: { INSTALL: 'install', UPDATE: 'update', CHROME_UPDATE: 'chrome_update', SHARED_MODULE_UPDATE: 'shared_module_update' },
      PlatformOs: { WIN: 'win', MAC: 'mac', LINUX: 'linux' },
    };
    chrome.runtime = runtime;
    const storage = { local: area(e, 'local', chrome), sync: area(e, 'sync', chrome), session: area(e, 'session', chrome), managed: area(e, 'managed', chrome), onChanged: event() };
    chrome.storage = storage;
    chrome.i18n = i18n(cfg);
    chrome.extension = { getURL: runtime.getURL, inIncognitoContext: false, isAllowedIncognitoAccess: cb => (cb ? cb(false) : P.resolve(false)) };
    if (privileged) {
      for (const name of PAGE_METHODS) {
        const [ns, fn] = name.split('.');
        const space = (chrome[ns] = chrome[ns] || {});
        space[fn] = (...a) => {
          const cb = typeof a[a.length - 1] === 'function' ? a.pop() : undefined;
          if (name === 'scripting.executeScript' && a[0] && typeof a[0].func === 'function') {
            a[0] = Object.assign({}, a[0], { func: String(a[0].func) });
          }
          const args = unjson(json(a, (k, v) => (typeof v === 'function' ? String(v) : v)) ?? '[]');
          const p = request(e, 'api', { n: name, a: args }).then(r => {
            if (r && r.err) throw new Error(r.err);
            return r ? r.v : undefined;
          });
          return finish(chrome, p, cb);
        };
      }
      for (const name of PAGE_EVENTS) {
        const [ns, ev] = name.split('.');
        (chrome[ns] = chrome[ns] || {})[ev] = event();
      }
      // contextMenus.create returns the id synchronously.
      chrome.contextMenus.create = (props, cb) => {
        const id = (props && props.id) || 'menu' + ++seq;
        request(e, 'api', { n: 'contextMenus.create', a: [Object.assign({}, props, { id, onclick: undefined })] })
          .then(() => cb && cb(), () => cb && cb());
        return id;
      };
      chrome.menus = chrome.contextMenus;
      chrome.tabs.TAB_ID_NONE = -1;
      chrome.windows.WINDOW_ID_CURRENT = -2;
      chrome.windows.WINDOW_ID_NONE = -1;
      chrome.declarativeNetRequest.MAX_NUMBER_OF_DYNAMIC_RULES = 30000;
      chrome.declarativeNetRequest.MAX_NUMBER_OF_SESSION_RULES = 5000;
      chrome.declarativeNetRequest.MAX_NUMBER_OF_ENABLED_STATIC_RULESETS = 50;
      chrome.declarativeNetRequest.MAX_NUMBER_OF_STATIC_RULESETS = 100;
      chrome.declarativeNetRequest.GUARANTEED_MINIMUM_STATIC_RULES = 30000;
      chrome.declarativeNetRequest.MAX_NUMBER_OF_REGEX_RULES = 1000;
      chrome.declarativeNetRequest.DYNAMIC_RULESET_ID = '_dynamic';
      chrome.declarativeNetRequest.SESSION_RULESET_ID = '_session';
      chrome.contextMenus.ContextType = { ALL: 'all', PAGE: 'page', SELECTION: 'selection', LINK: 'link', IMAGE: 'image', ACTION: 'action' };
      chrome.runtime.ContextType = { BACKGROUND: 'BACKGROUND', POPUP: 'POPUP', TAB: 'TAB', OFFSCREEN_DOCUMENT: 'OFFSCREEN_DOCUMENT', SIDE_PANEL: 'SIDE_PANEL' };
      chrome.offscreen.Reason = new Proxy({}, { get: (_, k) => String(k) });
      chrome.browserAction = chrome.pageAction = chrome.action;
    }
    return chrome;
  };

  const deliver = (x, m) => {
    let done = false, async = false;
    const respond = v => {
      if (done) return;
      done = true;
      send({ e: x.id, k: 'reply', i: m.i, d: { v: v === undefined ? null : unjson(json(v) ?? 'null') } });
    };
    for (const f of [...x.chrome.runtime.onMessage._ls]) {
      try {
        const r = f(m.msg, m.sender, respond);
        if (r === true) async = true;
        else if (r && typeof r.then === 'function') { async = true; r.then(respond, () => respond(undefined)); }
      } catch (err) { console.error(err); }
    }
    if (!async && !done) {
      done = true;
      send({ e: x.id, k: 'reply', i: m.i, d: { none: true } });
    }
  };

  const schedule = (at, f) => {
    if (at === 'document_start') return f();
    const go = () => (at === 'document_end' ? f() : later(f, 0));
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', go, { once: true });
    else go();
  };
  const addStyle = css => {
    if (!css) return;
    const s = document.createElement('style');
    s.textContent = css;
    (document.head || document.documentElement).appendChild(s);
  };
  // `import()` from a content script: an extension module gets a one-time
  // token in its URL, and the shell serves it with a line that trades the
  // token for this extension's `chrome`.
  const tokens = new M();
  const plainImport = u => import(u);
  const importer = x => u => {
    let url;
    try { url = new URL(String(u), location.href); } catch { return plainImport(u); }
    if (url.hostname !== x.id + '.zroext.invalid') return plainImport(u);
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    const tok = [...bytes].map(b => b.toString(16).padStart(2, '0')).join('');
    tokens.set(tok, x);
    url.searchParams.set('zro-mod', tok);
    return plainImport(url.href);
  };
  if (MODE === 'content') {
    define(window, MOD, {
      value: tok => { const x = tokens.get(tok); tokens.delete(tok); return x ? x.chrome : undefined; },
    });
  }
  // Content scripts' requests aren't bound by the page's CSP in Chrome. A
  // request the page's policy refuses is retried from the extension's own
  // origin (its background context), still under CORS.
  const plainFetch = (...a) => apply(fetch, window, a);
  const b64 = buf => {
    let s = '';
    const u = new Uint8Array(buf);
    for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode.apply(null, u.subarray(i, i + 0x8000));
    return btoa(s);
  };
  const unb64 = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
  const fetcher = x => (input, init) => plainFetch(input, init).catch(async err => {
    if (!/Content-Security-Policy/.test(String(err))) throw err;
    const req = new Request(input, init);
    if (!/^https?:$/.test(new URL(req.url).protocol)) throw err;
    const body = req.method === 'GET' || req.method === 'HEAD' ? null : b64(await req.arrayBuffer());
    const r = await request(x.id, 'xfetch', { url: req.url, method: req.method, headers: [...req.headers], body });
    if (!r || r.err || !r.v) throw new TypeError('NetworkError when attempting to fetch resource.');
    const v = r.v;
    const res = new Response(v.status === 204 || v.status === 304 ? null : unb64(v.body), { status: v.status, statusText: v.statusText, headers: v.headers });
    try { define(res, 'url', { value: v.url }); } catch { }
    return res;
  });
  const run = (x, g, fn) => {
    try {
      if (g.w === 'MAIN') apply(fn, window, [undefined, undefined, plainImport, undefined]);
      else apply(fn, window, [x.chrome, x.chrome, importer(x), fetcher(x)]);
    } catch (err) { console.error(err); }
  };
  const activate = cfg => {
    let x = exts.get(cfg.id);
    if (!x) {
      trusted();
      x = { id: cfg.id, cfg, chrome: makeChrome(cfg, MODE === 'page') };
      exts.set(cfg.id, x);
      if (top) send({ e: cfg.id, k: 'hello' });
    }
    return x;
  };
  const test = (list, url) => list.some(r => new RegExp(r).test(url));

  // Pages that enforce Trusted Types (YouTube) reject plain strings in HTML
  // sinks. Chrome's isolated worlds exempt content scripts; here they share
  // the page's world, so a string is passed through a private policy only
  // when the call comes from extension code (its script names, or code the
  // shell evaluated, which has no name). Page code stays enforced.
  let ttDone = false;
  const FROM_EXT = /zroext:\/\/[a-p]{32}\/content\.js|@:\d+:\d+/;
  const trusted = () => {
    if (ttDone || MODE !== 'content' || typeof trustedTypes === 'undefined') return;
    ttDone = true;
    try { document.createElement('div').innerHTML = ''; return; } catch { }
    let policy;
    try {
      policy = trustedTypes.createPolicy('zro-extension', { createHTML: s => s, createScript: s => s, createScriptURL: s => s });
    } catch { return; }
    const fromExt = () => FROM_EXT.test(new Error().stack || '');
    const fix = (v, kind) => (typeof v === 'string' && fromExt() ? policy[kind](v) : v);
    const setter = (proto, prop, kind) => {
      const d = proto && Object.getOwnPropertyDescriptor(proto, prop);
      if (!d || !d.set) return;
      const set = d.set;
      define(proto, prop, Object.assign({}, d, { set(v) { return apply(set, this, [fix(v, kind)]); } }));
    };
    const method = (proto, name, at, kind) => {
      const f = proto && proto[name];
      if (typeof f !== 'function') return;
      define(proto, name, {
        configurable: true, writable: true,
        value: function (...a) { a[at] = fix(a[at], kind); return apply(f, this, a); },
      });
    };
    setter(Element.prototype, 'innerHTML', 'createHTML');
    setter(Element.prototype, 'outerHTML', 'createHTML');
    setter(window.ShadowRoot && ShadowRoot.prototype, 'innerHTML', 'createHTML');
    setter(HTMLIFrameElement.prototype, 'srcdoc', 'createHTML');
    setter(HTMLScriptElement.prototype, 'src', 'createScriptURL');
    setter(HTMLScriptElement.prototype, 'text', 'createScript');
    method(Element.prototype, 'insertAdjacentHTML', 1, 'createHTML');
    method(window.DOMParser && DOMParser.prototype, 'parseFromString', 0, 'createHTML');
    method(Range.prototype, 'createContextualFragment', 0, 'createHTML');
    method(Document.prototype, 'write', 0, 'createHTML');
  };

  // The shell's only way in. Non-writable and non-configurable; calls
  // without the session secret are ignored.
  const entry = (secret, m, code) => {
    if (secret !== SECRET || !m || (m.f && m.f !== fid)) return;
    const x = exts.get(m.e);
    switch (m.t) {
      case 'reply': {
        const p = pending.get(m.i);
        if (p) { pending.delete(m.i); m.err ? p.reject(new Error(m.err)) : p.resolve(m.d); }
        break;
      }
      case 'run':
        if (x && typeof code === 'function') {
          addStyle(m.css);
          schedule(m.at, () => run(x, m, code));
        }
        break;
      case 'msg':
        if (x) deliver(x, m);
        else send({ e: m.e, k: 'reply', i: m.i, d: { none: true } });
        break;
      case 'storage':
        if (x) {
          fire(x.chrome.storage.onChanged, [m.changes, m.area]);
          if (x.chrome.storage[m.area]) fire(x.chrome.storage[m.area].onChanged, [m.changes]);
        }
        break;
      case 'event':
        if (x) {
          const [ns, ev] = String(m.name).split('.');
          const target = x.chrome[ns] && x.chrome[ns][ev];
          if (target && target._ls) fire(target, m.args || []);
        }
        break;
      case 'xfetch':
        // Background side of a content script's fetch (see `fetcher`).
        if (MODE === 'page') {
          const q = m.req || {};
          fetch(q.url, { method: q.method, headers: q.headers, body: q.body ? unb64(q.body) : undefined, credentials: 'omit' })
            .then(async r => ({ status: r.status, statusText: r.statusText, headers: [...r.headers], url: r.url, body: b64(await r.arrayBuffer()) }))
            .then(v => send({ e: m.e, k: 'reply', i: m.i, d: { v } }), er => send({ e: m.e, k: 'reply', i: m.i, d: { err: String(er) } }));
        }
        break;
      case 'exec': {
        let v = null, err;
        const y = x || (m.cfg ? activate(m.cfg) : null);
        try { v = typeof code === 'function' ? apply(code, window, [y && y.chrome, y && y.chrome]) : null; } catch (er) { err = String(er); }
        P.resolve(v).then(r => send({ e: m.e, k: 'reply', i: m.i, d: { v: r === undefined ? null : unjson(json(r) ?? 'null'), err } }),
          er => send({ e: m.e, k: 'reply', i: m.i, d: { err: String(er) } }));
        break;
      }
    }
  };
  define(window, ENTRY, { value: entry });

  if (MODE === 'page') {
    // Extension pages: the full API as globals, like Chrome's extension
    // origin. Service-worker globals are approximated for background pages.
    const cfg = __ZRO_CFG__;
    const x = activate(cfg);
    window.chrome = x.chrome;
    window.browser = x.chrome;
    if (!window.importScripts) {
      window.importScripts = (...urls) => {
        for (const u of urls) {
          const r = new XMLHttpRequest();
          r.open('GET', new URL(u, location.href).href, false);
          r.send();
          (0, eval)(r.responseText + '\n//# sourceURL=' + u);
        }
      };
    }
    if (!window.clients) window.clients = { matchAll: () => P.resolve([]), claim: () => P.resolve(), openWindow: u => request(cfg.id, 'api', { n: 'tabs.create', a: [{ url: u }] }) };
    if (!window.registration) window.registration = { scope: location.origin + '/', unregister: () => P.resolve(true), showNotification: () => P.resolve() };
    if (!window.skipWaiting) window.skipWaiting = () => P.resolve();
    // Report which events this page listens to, so the shell only wakes a
    // background page for events it handles, as Chrome does for workers.
    window.addEventListener('load', () => later(() => {
      const listens = [];
      for (const ns of Object.keys(x.chrome)) {
        const space = x.chrome[ns];
        if (!space || typeof space !== 'object') continue;
        for (const ev of Object.keys(space)) {
          if (space[ev] && space[ev]._ls && space[ev]._ls.size) listens.push(ns + '.' + ev);
        }
      }
      send({ e: cfg.id, k: 'ready', d: { listens } });
    }, 0));
    return;
  }

  define(window, RT, {
    configurable: true,
    value: {
      ext(cfg, fns) {
        const url = location.href.split('#')[0];
        cfg.groups.forEach((g, i) => {
          if ((!top && !g.af) || !test(g.m, url) || test(g.x, url)) return;
          if (g.ig.length && !test(g.ig, url)) return;
          if (g.xg.length && test(g.xg, url)) return;
          const x = activate(cfg);
          if (fns[i]) {
            addStyle(g.css);
            schedule(g.at, () => run(x, g, fns[i]));
          } else if (top) {
            send({ e: cfg.id, k: 'inject', d: { g: i } });
          }
        });
      },
    },
  });
})();
