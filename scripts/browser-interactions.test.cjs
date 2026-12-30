const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { resolve } = require('node:path');
const vm = require('node:vm');
const ts = require('typescript');
const root = resolve(__dirname, '..');

function captureSleep({ controls = [], rich = false, elements = [], frames = [], url = 'https://example.com/article' } = {}) {
  return vm.runInNewContext(readFileSync(resolve(root, 'src-tauri/src/browser/sleep_capture.js'), 'utf8'), {
    location: { href: url }, scrollX: 0, scrollY: 720, CSS: { escape: s => s },
    document: {
      querySelector: () => rich ? {} : null,
      querySelectorAll: selector => selector === '*' ? elements : selector === 'iframe,frame' ? frames : controls,
    },
  });
}

test('deep sleep captures scroll and edited ordinary fields; protects sensitive and rich pages on any host', () => {
  const field = { id: 'message', tagName: 'TEXTAREA', type: 'textarea', name: 'message', value: 'unsent draft', defaultValue: '', autocomplete: '' };
  const saved = captureSleep({ controls: [field], elements: [{ id: 'pane', scrollLeft: 10, scrollTop: 55 }] });
  assert.equal(saved.y, 720);
  assert.equal(saved.forms[0].value, 'unsent draft');
  assert.equal(saved.scrollers[0].y, 55);
  for (const type of ['password', 'file', 'hidden']) {
    assert.equal(captureSleep({ controls: [{ ...field, type }] }).protected, true);
  }
  assert.equal(captureSleep({ controls: [{ ...field, autocomplete: 'cc-number' }] }).protected, true);
  assert.equal(captureSleep({ rich: true, url: 'https://any-editor.example/document' }).protected, true);
  assert.equal(captureSleep({ controls: [{ ...field, value: 'x'.repeat(40000) }] }).protected, true);
});

test('same-origin frame drafts/scroll are bounded; inaccessible frames and shadow state stay protected', () => {
  const field = { id: 'draft', tagName: 'TEXTAREA', type: 'textarea', name: 'draft', value: 'unsent', defaultValue: '' };
  const child = { location: { href: 'https://example.com/embed' }, scrollX: 0, scrollY: 90,
    document: { readyState: 'complete', querySelector: () => null,
      querySelectorAll: s => s === 'input,textarea,select' ? [field] : [] } };
  const frame = { id: 'embed', contentWindow: child };
  const saved = captureSleep({ frames: [frame] });
  assert.equal(saved.frames[0].state.forms[0].value, 'unsent');
  assert.equal(saved.frames[0].state.y, 90);
  assert.equal(captureSleep({ frames: Array(9).fill(frame) }).protected, true);
  const opaque = { id: 'remote', get contentWindow() { throw new Error('cross-origin'); } };
  assert.equal(captureSleep({ frames: [opaque] }).protected, true);
  assert.equal(captureSleep({ elements: [{ shadowRoot: {} }] }).protected, true);
  assert.equal(captureSleep({ elements: Array.from({ length: 101 }, (_, i) => ({ id: String(i), scrollTop: 1 })) }).protected, true);
});

test('new-tab script modifies only the marked local page and waits for DOM readiness', () => {
  const source = readFileSync(resolve(root, 'src-tauri/src/browser/new_tab.js'), 'utf8');
  let render;
  const doc = { readyState: 'loading', documentElement: { style: {} }, body: { innerHTML: '' },
    addEventListener: (_, cb) => { render = cb; } };
  vm.runInNewContext(source, { window: {}, location: { href: 'https://example.com/' }, document: doc });
  assert.equal(render, undefined);
  const window = { __zroNewTabDocument: true };
  const location = { href: 'http://tauri.localhost/newtab.html' };
  vm.runInNewContext(source, { window, location, document: doc });
  assert.equal(doc.body.innerHTML, '');
  assert.equal(typeof render, 'function');
  // Navigating away before DOMContentLoaded must not overwrite the destination.
  location.href = 'https://example.com/';
  window.__zroNewTabDocument = false;
  render();
  assert.equal(doc.body.innerHTML, '');
});

test('top-level restore invokes native methods on the actual window', () => {
  const source = readFileSync(resolve(root, 'src-tauri/src/browser/sleep_restore.js'), 'utf8');
  const context = vm.createContext({});
  vm.runInContext(`
    globalThis.location = { href: 'https://example.com/' };
    globalThis.document = {};
    globalThis.addEventListener = function () { if (this !== globalThis) throw new Error('Illegal invocation'); };
    globalThis.scrollTo = function (x, y) { if (this !== globalThis) throw new Error('Illegal invocation'); this.scrollY = y; };
    globalThis.setInterval = globalThis.clearInterval = globalThis.setTimeout = () => {};
  `, context);
  vm.runInContext(source, context)({ url: context.location.href, x: 0, y: 320, forms: [], scrollers: [] });
  assert.equal(context.scrollY, 320);
});

test('sleep restoration wakes on new layout and releases its observer on success or input', () => {
  const source = readFileSync(resolve(root, 'src-tauri/src/browser/sleep_restore.js'), 'utf8');
  const listeners = new Map();
  let resize, limit = 0, disconnected = false;
  const context = {
    location: { href: 'https://example.com/' }, document: { documentElement: {}, body: {} },
    scrollX: 0, scrollY: 0,
    scrollTo(x, y) { this.scrollY = Math.min(y, limit); },
    ResizeObserver: class {
      constructor(cb) { resize = cb; }
      observe() {}
      disconnect() { disconnected = true; }
    },
    addEventListener: (n, cb) => listeners.set(n, cb), removeEventListener() {},
    setInterval() {}, clearInterval() {}, setTimeout() {},
  };
  const restore = vm.runInNewContext(source, context);
  const snapshot = { url: context.location.href, x: 0, y: 320, forms: [], scrollers: [] };
  restore(snapshot);
  limit = 600;
  resize();
  assert.equal(context.scrollY, 320);
  assert.equal(disconnected, true);
  limit = 0;
  disconnected = false;
  restore(snapshot);
  listeners.get('wheel')();
  assert.equal(disconnected, true);
  limit = 600;
  resize();
  assert.equal(context.scrollY, 0);
});

test('frame restoration uses its own DOM prototypes and stops on frame interaction', () => {
  const source = readFileSync(resolve(root, 'src-tauri/src/browser/sleep_restore.js'), 'utf8');
  let tick;
  const listeners = new Map(), scrolls = [];
  class Field { set value(v) { this.saved = v; } dispatchEvent() {} }
  const field = Object.assign(new Field(), { tagName: 'INPUT', type: 'text', name: 'draft' });
  const child = { location: { href: 'https://example.com/frame' },
    document: { querySelector: () => field }, HTMLInputElement: Field, HTMLTextAreaElement: Field, Event: class {},
    scrollTo: (x, y) => scrolls.push(y), addEventListener: (n, fn) => listeners.set(n, fn), removeEventListener() {} };
  const context = { location: { href: 'https://example.com/' }, document: { querySelector: () => ({ contentWindow: child }) },
    HTMLInputElement: Field, HTMLTextAreaElement: Field, Event: class {}, scrollTo() {},
    addEventListener() {}, removeEventListener() {}, setInterval: fn => { tick = fn; }, clearInterval() {}, setTimeout() {} };
  const restore = vm.runInNewContext(source, context);
  const snapshot = { url: context.location.href, x: 0, y: 10, forms: [], scrollers: [], frames: [{ path: '#frame', state: {
    url: child.location.href, x: 0, y: 300, scrollers: [], forms: [{ path: '#draft', tag: 'INPUT', type: 'text', name: 'draft', value: 'saved' }],
  } }] };
  restore(snapshot);
  assert.equal(field.saved, 'saved');
  assert.deepEqual(scrolls, [300]);
  listeners.get('keydown')();
  field.value = 'new typing'; tick();
  assert.equal(field.saved, 'new typing');
  assert.deepEqual(scrolls, [300]);
  child.location.href = 'https://example.com/other';
  restore(snapshot);
  assert.equal(field.saved, 'new typing');
});

test('sleep restoration retries delayed content, stops on user input, and rejects a different URL', () => {
  const script = readFileSync(resolve(root, 'src-tauri/src/browser/sleep_restore.js'), 'utf8');
  const listeners = new Map();
  const scrolls = [];
  let tick, field;
  class Input { set value(v) { this.saved = v; } dispatchEvent() {} }
  const context = { location: { href: 'https://example.com/article' },
    document: { querySelector: () => field }, HTMLInputElement: Input, HTMLTextAreaElement: Input,
    Event: class {}, setInterval: fn => { tick = fn; return 1; }, clearInterval() {}, setTimeout() {},
    addEventListener: (name, fn) => listeners.set(name, fn), removeEventListener() {},
    scrollTo: (x, y) => scrolls.push([x, y]),
  };
  const restore = vm.runInNewContext(script, context);
  const snapshot = { url: context.location.href, x: 0, y: 720, scrollers: [], forms: [
    { path: '#draft', tag: 'INPUT', type: 'text', name: 'draft', value: 'saved draft' },
  ] };
  restore(snapshot);
  field = Object.assign(new Input(), { tagName: 'INPUT', type: 'text', name: 'draft' });
  tick();
  assert.equal(field.saved, 'saved draft');
  listeners.get('pointerdown')();
  field.value = 'new typing';
  const count = scrolls.length;
  tick();
  assert.equal(field.saved, 'new typing');
  assert.equal(scrolls.length, count);
  context.location.href = 'https://other.example/';
  restore(snapshot);
  assert.equal(scrolls.length, count);
});

test('middle-click dispatches a background link and cancels native foreground navigation', () => {
  const source = readFileSync(resolve(root, 'src-tauri/src/browser/perf.rs'), 'utf8');
  const script = source.split('r#"')[1].split('"#;')[0];
  const events = new Map();
  const messages = [];
  const chrome = { webview: { postMessage: m => messages.push(JSON.parse(m)) } };
  vm.runInNewContext(script, {
    window: { chrome }, chrome, URL, Set,
    location: { href: 'https://example.com/' },
    document: { readyState: 'loading', addEventListener() {} },
    addEventListener: (name, fn) => events.set(name, fn),
  });
  const click = (button, isTrusted, href, download = false) => {
    let prevented = false;
    events.get('auxclick')({ button, isTrusted,
      composedPath: () => [{ matches: () => true, href, hasAttribute: () => download }],
      preventDefault: () => { prevented = true; }, stopImmediatePropagation() {},
    });
    return prevented;
  };
  assert.equal(click(1, true, 'https://example.com/video'), true);
  assert.deepEqual(messages, [{ type: 'zro-background-link', url: 'https://example.com/video' }]);
  for (const args of [[0, true, 'https://example.com'], [1, false, 'https://example.com'],
    [1, true, 'javascript:alert(1)'], [1, true, 'https://example.com/file', true]]) {
    assert.equal(click(...args), false);
  }
  assert.equal(messages.length, 1);
});

test('overlay updates coalesce during IPC and closing sends the final empty region', async () => {
  const frames = [];
  const calls = [];
  let finish;
  const exports = {};
  const source = ts.transpileModule(readFileSync(resolve(root, 'src/store/overlays.ts'), 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
  }).outputText;
  vm.runInNewContext(source, { exports,
    requestAnimationFrame: cb => { frames.push(cb); return frames.length; },
    require: () => ({ invoke: (_, payload) => {
      calls.push(JSON.parse(JSON.stringify(payload.rects)));
      return new Promise(resolve => { finish = resolve; });
    } }),
  });
  const rect = { x: 0, y: 40, w: 220, h: 600, r: 0 };
  exports.reportOverlay('sidebar', rect);
  frames.shift()();
  exports.reportOverlay('sidebar', { ...rect, w: 221 });
  frames.shift()();
  exports.reportOverlay('sidebar', null);
  frames.shift()();
  assert.equal(calls.length, 1);
  finish();
  await new Promise(resolve => setImmediate(resolve));
  frames.shift()();
  assert.deepEqual(calls, [[rect], []]);
  finish();
});

test('YouTube video transitions recover stale playback once, leaving healthy pauses and ads alone', () => {
  const code = readFileSync(resolve(root,'src-tauri/src/browser/youtube_navigation.js'),'utf8');
  const events = {}, timers = new Set();
  let reloads = 0, loaded = 'first', ad = false;
  const location = new URL('https://www.youtube.com/watch?v=first');
  location.reload = () => reloads++;
  const video = {readyState:4, paused:true, currentTime:0};
  const player = {getVideoData:()=>({video_id:loaded}),querySelector:()=>video,classList:{contains:()=>ad}};
  const addEventListener = (name,cb)=>events[name]=cb;
  const window = {navigation:{addEventListener}};
  vm.runInNewContext(code,{location,URL,window,top:window,addEventListener,navigator:{onLine:true},
    document:{getElementById:()=>player,querySelector:()=>null},
    setTimeout:cb=>{timers.add(cb);return cb},clearTimeout:cb=>timers.delete(cb)});
  const run = () => {for(const cb of timers) cb(); timers.clear()};
  const change = id => {location.search='?v='+id;events.currententrychange();events['yt-navigate-finish']()};
  change('first'); run(); assert.equal(reloads,0);
  change('next'); run(); assert.equal(reloads,1);
  change('next'); run(); assert.equal(reloads,1);
  change('third'); loaded='third'; run(); assert.equal(reloads,1);
  ad=true; change('fourth'); run(); assert.equal(reloads,1);
  ad=false; change('fifth'); loaded='fifth'; video.readyState=0; run(); assert.equal(reloads,2);
  change('sixth'); change('seventh'); events.pagehide(); run(); assert.equal(reloads,2);
});

test('Cloudflare verification uses native browser APIs only on the exact challenge host', () => {
  const source = readFileSync(resolve(root,'src-tauri/src/browser/shields.rs'),'utf8')
    .split('FARBLE_JS: &str = r#"')[1].split('"#;')[0];
  function run(hostname) {
    const navigator = {hardwareConcurrency:3};
    vm.runInNewContext(source,{window:{},location:{hostname},navigator});
    return navigator.hardwareConcurrency;
  }
  assert.equal(run('challenges.cloudflare.com'),3);
  assert.equal(run('challenges.cloudflare.com.example.org'),8);
});

test('extension review derives packages only from official store listing URLs', () => {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(readFileSync(resolve(root,'src/store/extensionListing.ts'),'utf8'),
    {compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText,{exports,URL});
  const parse = exports.extensionListing;
  const id = 'afenbjoagijnedghjbidpbkhdmbobaid';
  const nevos = 'https://chromewebstore.google.com/detail/nevos-trading-extension/'+id+'?pli=1';
  assert.equal(parse(nevos).id,id);
  assert.equal(parse(nevos).store,'chrome');
  assert.equal(parse('https://chrome.google.com/webstore/detail/'+id).store,'chrome');
  assert.equal(parse('https://microsoftedge.microsoft.com/addons/detail/ublock/'+id).store,'edge');
  assert.equal(parse('https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/').id,'ublock-origin');
  for (const bad of [nevos.replace('https:', 'http:'),nevos.replace('.com/', '.com.evil.test/'),
    nevos.replace(id,'z'.repeat(32)),nevos.replace('detail','search'),
    'https://addons.mozilla.org/firefox/addon/foo%2fbar/', 'https://addons.mozilla.org/firefox/addon/test/reviews/'])
    assert.equal(parse(bad),undefined);
});

test('store Add buttons forward only trusted clicks through the captured bridge',()=>{
  const source=readFileSync(resolve(root,'src-tauri/src/browser/store_buttons.js'),'utf8');
  for(const [hostname,pathname,label] of [
    ['chromewebstore.google.com','/detail/nevos/id','Add to Chrome'],
    ['addons.mozilla.org','/en-US/firefox/addon/example/','Add to Firefox'],
    ['microsoftedge.microsoft.com','/addons/detail/name/id','Get']]){
    const sent=[], handlers={};
    const window={chrome:{webview:{postMessage:m=>sent.push(JSON.parse(m))}}};
    class Event { composedPath() { return this.path; } }
    vm.runInNewContext(source.trim()+'("test-token")',{Event,window,top:window,location:{hostname,pathname},addEventListener:(k,v)=>handlers[k]=v});
    const button={matches:()=>true,innerText:label};
    const event={isTrusted:true,type:'click',button:0,path:[button],preventDefault(){},stopImmediatePropagation(){}};
    handlers.click({...event,isTrusted:false});
    handlers.click({...event,ctrlKey:true});
    assert.equal(sent.length,0);
    handlers.click(event);
    assert.deepEqual(sent,[{type:'zro-extension-review',token:'test-token'}]);
    button.disabled=true;
    handlers.pointerup({...event,type:'pointerup'});
    assert.equal(sent.length,2);
  }
});
