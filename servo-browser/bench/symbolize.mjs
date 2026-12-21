// Names the addresses recorded by the opt-in sampler (src/sampler.rs) using
// the linker map written by a ZRO_LINK_MAP=1 build, and prints a flat
// self-time profile.
// Usage: node symbolize.mjs <samples.txt> <zro-servo.map> [top=40] [thread filter]
import { readFileSync } from 'node:fs';

const [samplesPath, mapPath, topArg, threadFilter] = process.argv.slice(2);
const top = Number(topArg || 40);

const map = readFileSync(mapPath, 'latin1').split(/\r?\n/);
let preferred = 0x140000000n;
const symbols = [];
for (const line of map) {
  const pref = line.match(/Preferred load address is ([0-9a-f]+)/i);
  if (pref) preferred = BigInt('0x' + pref[1]);
  const m = line.match(/^\s*[0-9a-f]{4}:[0-9a-f]{8}\s+(\S+)\s+([0-9a-f]{16})\s/i);
  if (m) {
    const addr = BigInt('0x' + m[2]);
    if (addr > preferred) symbols.push([Number(addr - preferred), m[1]]);
  }
}
symbols.sort((a, b) => a[0] - b[0]);

// Rust's legacy mangling: _ZN <len><ident>... 17h<hash> E
const demangle = name => {
  const s = name.replace(/^_?_ZN/, '');
  if (s === name) return name;
  const parts = [];
  let i = 0;
  while (i < s.length && s[i] !== 'E') {
    const len = s.slice(i).match(/^\d+/);
    if (!len) break;
    i += len[0].length;
    parts.push(s.slice(i, i + Number(len[0])));
    i += Number(len[0]);
  }
  if (parts.length && /^h[0-9a-f]{16}$/.test(parts.at(-1))) parts.pop();
  return parts.join('::')
    .replace(/\$LT\$/g, '<').replace(/\$GT\$/g, '>').replace(/\$RF\$/g, '&')
    .replace(/\$BP\$/g, '*').replace(/\$u20\$/g, ' ').replace(/\$u27\$/g, "'")
    .replace(/\$u5b\$/g, '[').replace(/\$u5d\$/g, ']').replace(/\$u7b\$/g, '{')
    .replace(/\$u7d\$/g, '}').replace(/\$C\$/g, ',').replace(/\.\./g, '::');
};

const lookup = rva => {
  let lo = 0, hi = symbols.length - 1, found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (symbols[mid][0] <= rva) { found = mid; lo = mid + 1; } else hi = mid - 1;
  }
  if (found < 0 || rva - symbols[found][0] > 1 << 20) return '[outside the executable: JIT code or system DLL]';
  return demangle(symbols[found][1]);
};

const lines = readFileSync(samplesPath, 'utf8').trim().split(/\r?\n/);
const base = BigInt(lines.shift().split('\t')[1]);
const byFunction = new Map();
let total = 0;
for (const line of lines) {
  const [count, thread, rip, module] = line.split('\t');
  if (threadFilter && !thread.includes(threadFilter)) continue;
  const n = Number(count);
  total += n;
  const name = module === '?' ? '[JIT code or other memory outside any module]'
    : module ? `[${module}]` : lookup(Number(BigInt(rip) - base));
  byFunction.set(name, (byFunction.get(name) || 0) + n);
}
console.log(`${total} samples`);
for (const [name, n] of [...byFunction].sort((a, b) => b[1] - a[1]).slice(0, top)) {
  console.log(`${(100 * n / total).toFixed(1).padStart(5)}%  ${name.slice(0, 150)}`);
}
