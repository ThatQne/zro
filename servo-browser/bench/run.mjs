// Compare page loads: Chrome (headless, warmed profile) and the Servo preview
// (release build), with and without extensions. Prints a table of medians
// and writes results.json (results-warm.json in warm mode).
//   cold: empty HTTP cache (Chrome's cleared, Servo --private).
//   warm: a revisit after restarting the browser. Each page is loaded once
//         to fill the cache, then every measured run is a new browser
//         process that keeps it: Chrome its whole profile, Servo a fresh
//         profile with only the primed HTTP cache and cookies copied in.
// Usage: node run.mjs [runs] [settleSeconds] [cold|warm]
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const runs = Number(process.argv[2] || 3);
const settle = Number(process.argv[3] || 20);
const warm = process.argv[4] === 'warm';
const CHROME = 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const SERVO = join(here, '..', 'target', 'release', 'zro-servo.exe');
const URLS = [
  'https://en.wikipedia.org/wiki/Rust_(programming_language)',
  'https://github.com/servo/servo',
  'https://www.w3schools.com/',
  'https://www.bbc.com/news',
  'https://www.youtube.com/',
  'https://www.roblox.com/games/920587237',
  'https://www.google.com/',
];
const PROBE = `JSON.stringify((()=>{const n=performance.getEntriesByType('navigation')[0]||{};return {dcl:Math.round(n.domContentLoadedEventEnd||0),load:Math.round(n.loadEventEnd||0),ttfb:Math.round(n.responseStart||0),resources:performance.getEntriesByType('resource').length,title:document.title.slice(0,40),height:document.documentElement.scrollHeight}})())`;

const chromeProfile = mkdtempSync(join(tmpdir(), 'zro-bench-chrome-'));
const chrome = url => JSON.parse(execFileSync('node', [join(here, 'chrome.mjs'), CHROME, url, String(settle), chromeProfile, warm ? 'warm' : 'cold'], { timeout: 180000 }).toString().trim().split('\n').pop());
// Warm Servo runs: one primed profile per page and extension setting.
const primed = new Map();
// Installed extensions' state comes along too, so a warm run is not their
// first start (no onInstalled work).
const CACHE_FILES = ['http-cache.sqlite3', 'http-cache.sqlite3-wal', 'http-cache.sqlite3-shm', 'cookie_jar.json',
  'extensions.json', 'extension-state.json', 'extension-storage'];
const servoProfile = (url, extensions) => {
  const key = url + extensions;
  if (!primed.has(key)) {
    const dir = mkdtempSync(join(tmpdir(), 'zro-bench-servo-'));
    primed.set(key, dir);
    servo(url, extensions, dir);
  }
  const run = mkdtempSync(join(tmpdir(), 'zro-bench-servo-'));
  for (const f of CACHE_FILES) if (existsSync(join(primed.get(key), f))) cpSync(join(primed.get(key), f), join(run, f), { recursive: true });
  return run;
};
const servo = (url, extensions, profile) => {
  const args = ['--capture', url];
  if (!profile) args.push('--private');
  if (!extensions) args.push('--no-extensions');
  let out = '';
  try {
    out = execFileSync(SERVO, args, {
      timeout: 240000,
      env: { ...process.env, ZRO_CAPTURE_WAIT: String(settle), ZRO_CAPTURE_JS: PROBE, ZRO_SERVO_CONSOLE: '', ...(profile ? { ZRO_SERVO_PROFILE: profile } : {}) },
      stdio: ['ignore', 'pipe', 'pipe'],
    }).toString();
  } catch (e) { out = String(e.stdout || ''); }
  const probe = out.match(/Probe: Ok\(String\("(.*)"\)\)/);
  const mem = out.match(/requests blocked (\d+), memory (\{.*\})/);
  const v = probe ? JSON.parse(JSON.parse(`"${probe[1]}"`)) : { error: 'no probe' };
  const m = mem ? JSON.parse(mem[2]) : {};
  return { browser: extensions ? 'servo+ext' : 'servo', url, ...v, blocked: mem ? Number(mem[1]) : null, working_mb: m.process_mb, private_mb: m.private_mb, processes: 1 };
  // (profile dirs are temporary and left for the OS to clean)
};

// Warm Chrome's profile once so first-run work isn't counted.
chrome('about:blank');
if (warm) for (const url of URLS) chrome(url);
const results = [];
for (const url of URLS) {
  for (let r = 0; r < runs; r++) {
    const s = ext => warm ? servo(url, ext, servoProfile(url, ext)) : servo(url, ext);
    for (const run of [() => chrome(url), () => s(false), () => s(true)]) {
      const v = run();
      results.push(v);
      console.error(JSON.stringify(v));
    }
  }
}
writeFileSync(join(here, warm ? 'results-warm.json' : 'results.json'), JSON.stringify(results, null, 1));
const median = a => { const s = a.filter(x => x > 0).sort((x, y) => x - y); return s.length ? s[Math.floor((s.length - 1) / 2)] : null; };
console.log('| page | browser | load ms | DOMContentLoaded ms | working set MB | private MB | blocked |');
console.log('|---|---|---|---|---|---|---|');
for (const url of URLS) {
  for (const b of ['chrome', 'servo', 'servo+ext']) {
    const rows = results.filter(x => x.url === url && x.browser === b);
    const host = new URL(url).hostname.replace(/^www\./, '');
    console.log(`| ${host} | ${b} | ${median(rows.map(x => x.load)) ?? 'not loaded'} | ${median(rows.map(x => x.dcl)) ?? '-'} | ${median(rows.map(x => x.working_mb)) ?? '-'} | ${median(rows.map(x => x.private_mb)) ?? '-'} | ${b === 'servo+ext' ? median(rows.map(x => x.blocked)) ?? 0 : '-'} |`);
  }
}
