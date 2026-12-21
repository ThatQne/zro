// Only installed in the bundled chrome WebView. No socket, network IPC,
// or native API injection into content pages, including the new tab.
(() => {
  let seq = 0;
  const commands = [], callbacks = new Map(), listeners = new Map(), pages = new Map(), calls = new Map();
  const send = (cmd, args = {}) => {
    commands.push([cmd, args]);
    document.title = 'zro:' + (++seq);
  };
  window.__zroDrain = () => commands.splice(0);
  // Commands the shell answers.
  const call = (cmd, args) => new Promise((resolve, reject) => {
    const n = ++seq;
    calls.set(n, { resolve, reject });
    send('call', { n, cmd, args });
  });
  window.__zroReply = (n, ok, value) => {
    const c = calls.get(n);
    if (!c) return;
    calls.delete(n);
    ok ? c.resolve(value) : c.reject(new Error(String(value)));
  };
  window.__zroEmit = (event, payload) => {
    if (event === 'page-closed') {
      if (payload.active) window.__zroEmit('shortcut', { combo: 'close-tab' });
      return;
    }
    const page = pages.get(payload.id);
    if (page && event.startsWith('page-')) Object.assign(page, payload);
    for (const [id, entry] of listeners) {
      if (entry.event === event) callbacks.get(entry.handler)?.({ event, payload, id });
    }
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener: (_, id) => listeners.delete(id)
  };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
    transformCallback(fn, once) {
      const id = ++seq;
      callbacks.set(id, data => { if (once) callbacks.delete(id); return fn?.(data); });
      return id;
    },
    unregisterCallback(id) { callbacks.delete(id); },
    async invoke(cmd, args = {}) {
      switch (cmd) {
        case 'plugin:event|listen': listeners.set(++seq, args); return seq;
        case 'plugin:event|unlisten': listeners.delete(args.eventId); return;
        case 'plugin:app|version': return '0.1.0-servo';
        case 'load_session': return localStorage.getItem(args.name);
        case 'save_session': localStorage.setItem(args.name, args.data); return;
        case 'get_page_meta': return pages.get(args.id) ?? null;
        case 'create_browser_tab':
          pages.set(args.id, { title: '', url: args.url, favicon: null });
          send(cmd, args); return;
        case 'close_browser_tab': case 'hibernate_tab':
          pages.delete(args.id); send(cmd, args); return;
        case 'switch_browser_tab':
          if (!pages.has(args.id)) return false;
          send(cmd, args); return true;
        case 'set_layout': case 'set_overlays': case 'navigate_tab':
        case 'reload_tab': case 'go_back': case 'go_forward':
        case 'minimize_window': case 'maximize_window': case 'close_window':
        case 'start_drag': case 'focus_main':
          send(cmd, args); return;
        case 'list_extensions': case 'get_extension_icon': case 'set_extension_enabled':
        case 'remove_extension': case 'reload_extension': case 'open_extension_popup':
        case 'get_shield_stats': case 'get_resource_sample':
          return call(cmd, args);
        case 'list_downloads': case 'list_passwords':
        case 'list_ollama_models': case 'list_openai_models': case 'search_suggest':
        case 'get_performance_trace': case 'get_cookies': return [];
        // Servo already throttles hidden WebViews (timers, animation frames),
        // which is what freezing a background tab means.
        case 'suspend_tab': case 'resume_tab': return;
        case 'log_js': case 'set_background_budget': return;
        default: throw new Error(cmd + ' is unavailable in the Servo preview');
      }
    }
  };
  window.addEventListener('error', e => send('error', { message: e.message }));
})();
