// Load one URL in headless Chrome with an empty HTTP cache and print
// navigation timing and memory as JSON.
// Usage: node chrome.mjs <chrome.exe> <url> [settleSeconds] [profileDir] [warm]
// With "warm" the HTTP cache is kept (a revisit after restarting Chrome).
// A profileDir that was used once already avoids counting Chrome's
// first-run work; the cache is cleared before every load either way.
import { spawn, execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const [chromePath, url, settle = '8', keep, warm] = process.argv.slice(2);
const profile = keep || mkdtempSync(join(tmpdir(), 'zro-bench-'));
const portFile = join(profile, 'DevToolsActivePort');
try { rmSync(portFile, { force: true }); } catch { }
const chrome = spawn(chromePath, [
  '--headless=new', `--user-data-dir=${profile}`, '--remote-debugging-port=0',
  '--no-first-run', '--no-default-browser-check', '--window-size=1260,800', 'about:blank',
], { stdio: 'ignore' });
const sleep = ms => new Promise(r => setTimeout(r, ms));
for (let i = 0; i < 100 && !existsSync(portFile); i++) await sleep(100);
await sleep(300);
const port = readFileSync(portFile, 'utf8').split('\n')[0];
const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const ws = new WebSocket(pages.find(p => p.type === 'page').webSocketDebuggerUrl);
await new Promise(r => ws.addEventListener('open', r, { once: true }));
let id = 0;
const waiting = new Map(), events = [];
ws.addEventListener('message', e => {
  const m = JSON.parse(e.data);
  if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m.result); waiting.delete(m.id); }
  else if (m.method) events.push(m.method);
});
const send = (method, params = {}) => new Promise(r => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
await send('Page.enable');
await send('Network.enable');
if (warm !== 'warm') await send('Network.clearBrowserCache');
const t0 = Date.now();
await send('Page.navigate', { url });
// Measure at the same moment as the Servo run: `settle` seconds after the
// navigation started, or at the load event if that comes later.
for (let i = 0; i < 600 && !events.includes('Page.loadEventFired'); i++) await sleep(100);
await sleep(Math.max(0, t0 + Number(settle) * 1000 - Date.now()));
const timing = await send('Runtime.evaluate', {
  returnByValue: true,
  expression: `(()=>{const n=performance.getEntriesByType('navigation')[0]||{};return {dcl:Math.round(n.domContentLoadedEventEnd||0),load:Math.round(n.loadEventEnd||0),ttfb:Math.round(n.responseStart||0),resources:performance.getEntriesByType('resource').length,title:document.title.slice(0,${Number(process.env.ZRO_TITLE_MAX)||40}),height:document.documentElement.scrollHeight}})()`,
});
// Memory of every process of this Chrome instance (browser, GPU, renderers).
const ps = `Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" | Where-Object { $_.CommandLine -like '*${profile.replace(/'/g, "''")}*' } | Measure-Object -Property WorkingSetSize,PrivatePageCount -Sum | ForEach-Object { [math]::Round($_.Sum/1MB) }`;
const mem = execFileSync('powershell', ['-NoProfile', '-Command', ps]).toString().trim().split(/\s+/).map(Number);
const procs = Number(execFileSync('powershell', ['-NoProfile', '-Command', `(Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" | Where-Object { $_.CommandLine -like '*${profile}*' }).Count`]).toString().trim());
await send('Browser.close').catch(() => {});
ws.close();
await sleep(1500);
try { chrome.kill(); } catch { }
if (!keep) try { rmSync(profile, { recursive: true, force: true }); } catch { }
console.log(JSON.stringify({ browser: 'chrome', url, ...timing.result.value, working_mb: mem[0], private_mb: mem[1], processes: procs }));
