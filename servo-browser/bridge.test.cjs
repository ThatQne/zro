const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

function shell() {
  const window = { addEventListener() {} };
  const document = { title: '' };
  vm.runInNewContext(readFileSync(__dirname + '/src/bridge.js', 'utf8'), { window, document });
  return { window, document, ...window.__TAURI_INTERNALS__ };
}

test('queued UI commands stay ordered even if title notifications coalesce', async () => {
  const { window, document, invoke } = shell();
  const tab = { id: 'abc', url: 'zro://newtab' };
  assert.equal(await invoke('switch_browser_tab', tab), false);
  await invoke('create_browser_tab', tab);
  const title = document.title;
  assert.equal(await invoke('switch_browser_tab', tab), true);
  await invoke('navigate_tab', { id: tab.id, url: 'https://example.org/' });
  assert.notEqual(document.title, title);
  assert.equal(window.__zroDrain().map(([name]) => name).join(), 'create_browser_tab,switch_browser_tab,navigate_tab');
  assert.equal(window.__zroDrain().length, 0);
  await invoke('hibernate_tab', tab);
  assert.equal(await invoke('switch_browser_tab', tab), false);
});

test('events reach only subscribed handlers; native services fail closed', async () => {
  const { window, invoke, transformCallback } = shell();
  const events = [];
  const handler = transformCallback(e => events.push(e.payload.title));
  const eventId = await invoke('plugin:event|listen', { event: 'page-title', handler });
  const tab = { id: 'x', url: 'https://example.org' };
  await invoke('create_browser_tab', tab);
  window.__zroEmit('page-title', { id: tab.id, title: 'First' });
  await invoke('plugin:event|unlisten', { eventId });
  window.__zroEmit('page-title', { id: tab.id, title: 'Second' });
  assert.deepEqual(events, ['First']);
  assert.equal((await invoke('get_page_meta', tab)).title, 'Second');
  await assert.rejects(invoke('export_backup'), /unavailable/);
});
